//! El driver ASIO "Simple Matrix" que ve el DAW.
//!
//! Modo ASIO: envuelve el driver ASIO real de la interfaz. El callback de la interfaz
//! mueve las muestras directo al DAW y de vuelta, sin buffers extra en ese camino.
//!
//! Modo Windows: la interfaz se usa como dispositivo de Windows (para interfaces sin
//! driver ASIO). Un reloj interno marca el ritmo; agrega algo de latencia.

use crate::log::log;
use crate::ring::{Reader, Ring};
use crate::wasapi::{self, Mode, Worker};
use common::asio::*;
use common::config::{self, Canal, Config, Ruta, TipoInterfaz};
use common::shared::{self, Shared, MAX_CH};
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use windows::core::GUID;

const ASE_NO_CLOCK: i32 = -995;
const K_ASIO_SELECTOR_SUPPORTED: i32 = 1;
const K_ASIO_RESET_REQUEST: i32 = 3;

static INSTANCES: AtomicU32 = AtomicU32::new(0);
/// asioMessage del DAW, para pedirle que reinicie el audio.
static HOST_MSG: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

// ---------------------------------------------------------------------------
// Motor de audio

enum Src {
    None,
    Asio(usize),          // índice en foc_in
    Stream(usize, usize), // índice en caps, canal
}
enum Dst {
    None,
    Asio(usize),
    Stream(usize, usize),
}

struct InCh {
    buf: *mut f32,
    src: Src,
    gain: f32,
    idx: usize,
}
struct OutCh {
    buf: *mut f32,
    dst: Dst,
    gain: f32,
    idx: usize,
}
struct FocCh {
    ch: i32,
    ty: i32,
    bufs: [*mut c_void; 2],
}
struct CapStream {
    mode: Mode,
    name: String,
    ring: Arc<Ring>,
    reader: Reader,
    scratch: Vec<f32>,
}
struct RendStream {
    name: String,
    ring: Arc<Ring>,
    scratch: Vec<f32>,
}

type OutReady = (*mut c_void, unsafe extern "system" fn(*mut c_void) -> i32);

pub struct Engine {
    host: AsioCallbacks,
    size: usize,
    sr: u32,
    _mem: Vec<f32>,
    ins: Vec<InCh>,
    outs: Vec<OutCh>,
    foc_in: Vec<FocCh>,
    foc_out: Vec<FocCh>,
    foc_acc: Vec<Vec<f32>>,
    caps: Vec<CapStream>,
    rends: Vec<RendStream>,
    out_ready: Option<OutReady>,
    workers: Vec<Worker>,
    shm: Option<&'static Shared>,
    gain_gen: u32,
}

static ENGINE: AtomicPtr<Engine> = AtomicPtr::new(std::ptr::null_mut());

fn peak_of(s: &[f32]) -> f32 {
    s.iter().fold(0f32, |m, x| m.max(x.abs()))
}

impl Engine {
    unsafe fn before_host(&mut self, idx: usize) {
        let n = self.size;
        if let Some(s) = self.shm {
            s.heartbeat.fetch_add(1, Ordering::Relaxed);
            let g = s.gain_gen.load(Ordering::Relaxed);
            if g != self.gain_gen {
                self.gain_gen = g;
                for ch in &mut self.ins {
                    ch.gain = shared::load_f(&s.gain_in[ch.idx]);
                }
                for ch in &mut self.outs {
                    ch.gain = shared::load_f(&s.gain_out[ch.idx]);
                }
            }
        }
        for s in &mut self.caps {
            s.reader.read(&mut s.scratch);
        }
        for ch in &self.ins {
            let dst = std::slice::from_raw_parts_mut(ch.buf.add(idx * n), n);
            match ch.src {
                Src::None => dst.fill(0.0),
                Src::Asio(i) => {
                    let f = &self.foc_in[i];
                    read_samples(f.ty, f.bufs[idx], dst);
                }
                Src::Stream(si, c) => {
                    let s = &self.caps[si];
                    let rc = s.ring.ch;
                    for (k, d) in dst.iter_mut().enumerate() {
                        *d = s.scratch[k * rc + c];
                    }
                }
            }
            if ch.gain != 1.0 {
                dst.iter_mut().for_each(|x| *x *= ch.gain);
            }
            if let Some(s) = self.shm {
                shared::peak(&s.peak_in[ch.idx], peak_of(dst));
            }
        }
    }

    unsafe fn after_host(&mut self, idx: usize) {
        let n = self.size;
        for a in &mut self.foc_acc {
            a.fill(0.0);
        }
        for r in &mut self.rends {
            r.scratch.fill(0.0);
        }
        for ch in &self.outs {
            let src = std::slice::from_raw_parts(ch.buf.add(idx * n), n);
            let g = ch.gain;
            if let Some(s) = self.shm {
                shared::peak(&s.peak_out[ch.idx], peak_of(src) * g);
            }
            match ch.dst {
                Dst::None => {}
                Dst::Asio(i) => {
                    for (a, &x) in self.foc_acc[i].iter_mut().zip(src) {
                        *a += x * g;
                    }
                }
                Dst::Stream(si, c) => {
                    let r = &mut self.rends[si];
                    let rc = r.ring.ch;
                    for (k, &x) in src.iter().enumerate() {
                        r.scratch[k * rc + c] += x * g;
                    }
                }
            }
        }
        for (f, acc) in self.foc_out.iter().zip(&self.foc_acc) {
            write_samples(f.ty, acc, f.bufs[idx]);
        }
        for r in &self.rends {
            r.ring.push(&r.scratch);
        }
        if let Some((this, f)) = self.out_ready {
            f(this);
        }
    }

    fn start_workers(&mut self) {
        for s in &mut self.caps {
            s.ring.clear();
            s.reader.reset();
            self.workers.push(wasapi::spawn(s.mode, s.name.clone(), s.ring.clone(), self.sr));
        }
        for r in &self.rends {
            r.ring.clear();
            // Cables virtuales (micrófono de Discord): modo exclusivo, para que no se te escuche
            // dos veces al transmitir la pantalla completa.
            let mode = if wasapi::es_cable_virtual(&r.name) { Mode::RenderExclusivo } else { Mode::Render };
            self.workers.push(wasapi::spawn(mode, r.name.clone(), r.ring.clone(), self.sr));
        }
    }

    fn stop_workers(&mut self) {
        for w in self.workers.drain(..) {
            w.stop();
        }
    }
}

unsafe fn process(idx: i32, call_host: impl FnOnce(&AsioCallbacks) -> *mut c_void) -> *mut c_void {
    let e = ENGINE.load(Ordering::Acquire);
    if e.is_null() {
        return std::ptr::null_mut();
    }
    let e = &mut *e;
    let i = (idx & 1) as usize;
    e.before_host(i);
    let r = call_host(&e.host);
    e.after_host(i);
    r
}

// Callbacks que recibe la interfaz. Reenvían todo al DAW.
unsafe extern "C" fn cb_buffer_switch(idx: i32, direct: i32) {
    process(idx, |h| {
        if let Some(f) = h.buffer_switch {
            f(idx, direct);
        }
        std::ptr::null_mut()
    });
}

unsafe extern "C" fn cb_buffer_switch_time_info(p: *mut c_void, idx: i32, direct: i32) -> *mut c_void {
    process(idx, |h| match (h.buffer_switch_time_info, h.buffer_switch) {
        (Some(f), _) => f(p, idx, direct),
        (None, Some(f)) => {
            f(idx, direct);
            std::ptr::null_mut()
        }
        _ => std::ptr::null_mut(),
    })
}

unsafe extern "C" fn cb_sample_rate(sr: f64) {
    let e = ENGINE.load(Ordering::Acquire);
    if !e.is_null() {
        if let Some(f) = (*e).host.sample_rate_did_change {
            f(sr);
        }
    }
}

unsafe extern "C" fn cb_message(sel: i32, val: i32, msg: *mut c_void, opt: *mut f64) -> i32 {
    let e = ENGINE.load(Ordering::Acquire);
    if e.is_null() {
        return 0;
    }
    match (*e).host.asio_message {
        Some(f) => f(sel, val, msg, opt),
        None => 0,
    }
}

static OUR_CALLBACKS: AsioCallbacks = AsioCallbacks {
    buffer_switch: Some(cb_buffer_switch),
    sample_rate_did_change: Some(cb_sample_rate),
    asio_message: Some(cb_message),
    buffer_switch_time_info: Some(cb_buffer_switch_time_info),
};

// ---------------------------------------------------------------------------
// Modo Windows: reloj interno

static WIN_POS: AtomicU64 = AtomicU64::new(0);
static WIN_STAMP_NS: AtomicU64 = AtomicU64::new(0);

struct Clock {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Clock {
    fn start(size: usize, sr: u32) -> Clock {
        let stop = Arc::new(AtomicBool::new(false));
        let st = stop.clone();
        let handle = std::thread::Builder::new()
            .name("simple-matrix clock".into())
            .spawn(move || unsafe {
                use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod, timeGetTime};
                timeBeginPeriod(1);
                wasapi::pro_audio_priority();
                let period = Duration::from_secs_f64(size as f64 / sr as f64);
                let mut t0 = Instant::now();
                let mut k: u32 = 0;
                let mut idx = 0;
                WIN_POS.store(0, Ordering::Relaxed);
                while !st.load(Ordering::Acquire) {
                    k = k.wrapping_add(1);
                    let deadline = t0 + period * k;
                    let now = Instant::now();
                    if deadline > now {
                        std::thread::sleep(deadline - now);
                    } else if now - deadline > period * 4 {
                        // Nos atrasamos mucho (sistema ocupado): volver a sincronizar.
                        t0 = now;
                        k = 0;
                    }
                    cb_buffer_switch(idx, 1);
                    idx ^= 1;
                    WIN_POS.fetch_add(size as u64, Ordering::Relaxed);
                    WIN_STAMP_NS.store(timeGetTime() as u64 * 1_000_000, Ordering::Relaxed);
                }
                timeEndPeriod(1);
            })
            .ok();
        Clock { stop, handle }
    }

    fn stop(mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

struct WinDev {
    in_dev: String,
    out_dev: String,
    n_in: usize,
    n_out: usize,
    sr: f64,
    clock: Option<Clock>,
}

const WIN_RATES: [f64; 4] = [44100.0, 48000.0, 88200.0, 96000.0];

enum Backend {
    Asio(AsioDriver),
    Win(WinDev),
}

// ---------------------------------------------------------------------------
// Objeto COM IASIO

#[repr(C)]
pub struct Driver {
    vtbl: *const IAsioVtbl,
    refs: AtomicU32,
    st: UnsafeCell<State>,
}

struct State {
    sys: *mut c_void,
    backend: Option<Backend>,
    backend_key: String,
    cfg: Option<Config>,
    chans_in: Vec<Canal>,
    chans_out: Vec<Canal>,
    err: String,
    engine: *mut Engine,
    running: bool,
    active_in: Vec<bool>,
    active_out: Vec<bool>,
}

impl Driver {
    pub fn create() -> *mut c_void {
        INSTANCES.fetch_add(1, Ordering::AcqRel);
        start_service_thread();
        let d = Box::new(Driver {
            vtbl: &VTBL,
            refs: AtomicU32::new(1),
            st: UnsafeCell::new(State {
                sys: std::ptr::null_mut(),
                backend: None,
                backend_key: String::new(),
                cfg: None,
                chans_in: vec![],
                chans_out: vec![],
                err: String::new(),
                engine: std::ptr::null_mut(),
                running: false,
                active_in: vec![],
                active_out: vec![],
            }),
        });
        Box::into_raw(d) as *mut c_void
    }
}

/// Hilo de servicio: avisa a la app que el driver está cargado y atiende
/// el pedido de "Aplicar en el DAW".
fn start_service_thread() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new().name("simple-matrix service".into()).spawn(|| loop {
            std::thread::sleep(Duration::from_millis(150));
            let Some(s) = shared::get() else { continue };
            if INSTANCES.load(Ordering::Acquire) == 0 {
                continue;
            }
            s.alive.fetch_add(1, Ordering::Relaxed);
            if s.reset_request.swap(0, Ordering::AcqRel) != 0 {
                let f = HOST_MSG.load(Ordering::Acquire);
                if !f.is_null() {
                    let f: unsafe extern "C" fn(i32, i32, *mut c_void, *mut f64) -> i32 =
                        unsafe { std::mem::transmute(f) };
                    unsafe {
                        if f(K_ASIO_SELECTOR_SUPPORTED, K_ASIO_RESET_REQUEST, std::ptr::null_mut(), std::ptr::null_mut()) != 0 {
                            f(K_ASIO_RESET_REQUEST, 0, std::ptr::null_mut(), std::ptr::null_mut());
                            log("Reinicio pedido desde la app");
                        } else {
                            s.set_error(common::tr!(
                                "Your DAW doesn't accept automatic restarts: restart its audio manually.",
                                "Tu DAW no acepta el reinicio automático: reinicia el audio a mano."
                            ));
                        }
                    }
                }
            }
        });
    });
}

unsafe fn st<'a>(this: *mut c_void) -> &'a mut State {
    &mut *(*(this as *mut Driver)).st.get()
}

fn set_err(s: &mut State, msg: String) {
    if !msg.is_empty() {
        log(&msg);
    }
    if let Some(sh) = shared::get() {
        sh.set_error(&msg);
    }
    s.err = msg;
}

/// Lee la configuración y (si cambió la interfaz) abre la interfaz. Solo sin buffers creados.
unsafe fn load_state(s: &mut State) -> Result<(), String> {
    if !s.engine.is_null() {
        return Ok(());
    }
    let cfg = config::load();
    let i = &cfg.interfaz;
    let key = format!("{:?}|{}|{}|{}", i.tipo, i.asio, i.entrada_windows, i.salida_windows);
    if s.backend.is_none() || s.backend_key != key {
        s.backend = None;
        s.backend_key.clear();
        let b = match i.tipo {
            TipoInterfaz::Asio => {
                if i.asio.is_empty() {
                    return Err(common::tr!("Open the Simple Matrix app and choose your audio interface", "Abre la app Simple Matrix y elige tu interfaz de audio").into());
                }
                let d = AsioDriver::load(&i.asio)?;
                if !d.init(s.sys) {
                    let m = d.error_message();
                    return Err(format!("{}: {}", i.asio, if m.is_empty() { common::tr!("not responding (in use?)", "no responde (¿ocupada?)") } else { &m }));
                }
                Backend::Asio(d)
            }
            TipoInterfaz::Windows => {
                if i.entrada_windows.is_empty() && i.salida_windows.is_empty() {
                    return Err(common::tr!("Open the Simple Matrix app and choose your audio interface", "Abre la app Simple Matrix y elige tu interfaz de audio").into());
                }
                let ch = |render, name: &str| {
                    if name.is_empty() {
                        0
                    } else {
                        common::devices::channels_of(render, name).unwrap_or(2)
                    }
                };
                Backend::Win(WinDev {
                    in_dev: i.entrada_windows.clone(),
                    out_dev: i.salida_windows.clone(),
                    n_in: ch(false, &i.entrada_windows),
                    n_out: ch(true, &i.salida_windows),
                    sr: 48000.0,
                    clock: None,
                })
            }
        };
        s.backend = Some(b);
        s.backend_key = key;
    }
    let (n_in, n_out) = match s.backend.as_ref().unwrap() {
        Backend::Asio(d) => {
            let (a, b) = d.channels();
            (a.max(0) as usize, b.max(0) as usize)
        }
        Backend::Win(w) => (w.n_in, w.n_out),
    };

    let mut warn = String::new();
    let mut fix = |v: &mut Vec<Canal>, n: usize, que: &str| {
        v.truncate(MAX_CH);
        for c in v.iter_mut() {
            if let Ruta::Interfaz(k) = c.ruta {
                if k >= n {
                    c.ruta = Ruta::Nada;
                    let nombre = &c.nombre;
                    warn = common::tr!(fmt "\"{nombre}\": the interface only has {n} {que}", "\"{nombre}\": la interfaz tiene {n} {que}");
                }
            }
        }
    };
    let mut chans_in = config::expandir(&cfg.entrada, true);
    let mut chans_out = config::expandir(&cfg.salida, false);
    fix(&mut chans_in, n_in, common::tr!("inputs", "entradas"));
    fix(&mut chans_out, n_out, common::tr!("outputs", "salidas"));

    if let Some(sh) = shared::get() {
        sh.iface_in.store(n_in as u32, Ordering::Relaxed);
        sh.iface_out.store(n_out as u32, Ordering::Relaxed);
        Shared::set_str(&sh.iface_name, &s.backend_key);
        sh.n_in.store(chans_in.len() as u32, Ordering::Relaxed);
        sh.n_out.store(chans_out.len() as u32, Ordering::Relaxed);
    }
    s.active_in = vec![false; chans_in.len()];
    s.active_out = vec![false; chans_out.len()];
    s.chans_in = chans_in;
    s.chans_out = chans_out;
    s.cfg = Some(cfg);
    set_err(s, warn);
    Ok(())
}

unsafe fn teardown(s: &mut State) {
    stop_running(s);
    if !s.engine.is_null() {
        (*s.engine).stop_workers();
        if let Some(Backend::Asio(f)) = &s.backend {
            f.dispose_buffers();
        }
        ENGINE.store(std::ptr::null_mut(), Ordering::Release);
        HOST_MSG.store(std::ptr::null_mut(), Ordering::Release);
        drop(Box::from_raw(s.engine));
        s.engine = std::ptr::null_mut();
    }
    s.active_in.iter_mut().for_each(|x| *x = false);
    s.active_out.iter_mut().for_each(|x| *x = false);
}

unsafe fn stop_running(s: &mut State) {
    if s.running {
        match &mut s.backend {
            Some(Backend::Asio(f)) => {
                f.stop();
            }
            Some(Backend::Win(w)) => {
                if let Some(c) = w.clock.take() {
                    c.stop();
                }
            }
            None => {}
        }
        s.running = false;
    }
    if !s.engine.is_null() {
        (*s.engine).stop_workers();
    }
}

unsafe extern "system" fn query_interface(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return 0x80004003u32 as i32;
    }
    let iid = &*iid;
    if *iid == common::CLSID || *iid == crate::IID_IUNKNOWN {
        add_ref(this);
        *out = this;
        0
    } else {
        *out = std::ptr::null_mut();
        0x80004002u32 as i32
    }
}

unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    (*(this as *mut Driver)).refs.fetch_add(1, Ordering::AcqRel) + 1
}

unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    let n = (*(this as *mut Driver)).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if n == 0 {
        teardown(st(this));
        drop(Box::from_raw(this as *mut Driver));
        INSTANCES.fetch_sub(1, Ordering::AcqRel);
    }
    n
}

unsafe extern "system" fn init(this: *mut c_void, sys: *mut c_void) -> i32 {
    let s = st(this);
    s.sys = sys;
    match load_state(s) {
        Ok(()) => {
            log(&format!(
                "init: {} -> {} entradas, {} salidas",
                s.backend_key,
                s.chans_in.len(),
                s.chans_out.len()
            ));
            1
        }
        Err(e) => {
            set_err(s, e);
            0
        }
    }
}

/// Convierte a la página de códigos de Windows (latin-1) para los nombres de canal.
unsafe fn copy_ansi(dst: *mut u8, s: &str, max: usize) {
    let mut n = 0;
    for ch in s.chars() {
        if n + 1 >= max {
            break;
        }
        *dst.add(n) = if (ch as u32) < 256 { ch as u32 as u8 } else { b'?' };
        n += 1;
    }
    *dst.add(n) = 0;
}

unsafe extern "system" fn get_driver_name(_: *mut c_void, name: *mut u8) {
    copy_ansi(name, common::DRIVER_NAME, 32);
}
unsafe extern "system" fn get_driver_version(_: *mut c_void) -> i32 {
    1
}
unsafe extern "system" fn get_error_message(this: *mut c_void, out: *mut u8) {
    copy_ansi(out, &st(this).err, 124);
}

unsafe extern "system" fn start(this: *mut c_void) -> i32 {
    let s = st(this);
    if s.engine.is_null() || s.backend.is_none() {
        return ASE_INVALID_MODE;
    }
    if s.running {
        return ASE_OK;
    }
    let eng = &mut *s.engine;
    eng.start_workers();
    let r = match s.backend.as_mut().unwrap() {
        Backend::Asio(f) => f.start(),
        Backend::Win(w) => {
            w.clock = Some(Clock::start(eng.size, eng.sr));
            ASE_OK
        }
    };
    if r == ASE_OK {
        s.running = true;
    } else {
        eng.stop_workers();
    }
    r
}

unsafe extern "system" fn stop(this: *mut c_void) -> i32 {
    stop_running(st(this));
    ASE_OK
}

unsafe extern "system" fn get_channels(this: *mut c_void, i: *mut i32, o: *mut i32) -> i32 {
    let s = st(this);
    if s.engine.is_null() {
        if let Err(e) = load_state(s) {
            set_err(s, e);
        }
    }
    if s.cfg.is_none() {
        return ASE_NOT_PRESENT;
    }
    if !i.is_null() {
        *i = s.chans_in.len() as i32;
    }
    if !o.is_null() {
        *o = s.chans_out.len() as i32;
    }
    ASE_OK
}

fn win_size(s: &State) -> i32 {
    if s.engine.is_null() {
        256
    } else {
        unsafe { (*s.engine).size as i32 }
    }
}

unsafe extern "system" fn get_latencies(this: *mut c_void, i: *mut i32, o: *mut i32) -> i32 {
    let s = st(this);
    match &s.backend {
        Some(Backend::Asio(f)) => f.latencies(i, o),
        Some(Backend::Win(w)) => {
            let b = win_size(s);
            *i = b + (w.sr * 0.012) as i32;
            *o = b + (w.sr * 0.020) as i32;
            ASE_OK
        }
        None => ASE_NOT_PRESENT,
    }
}

unsafe extern "system" fn get_buffer_size(this: *mut c_void, a: *mut i32, b: *mut i32, c: *mut i32, d: *mut i32) -> i32 {
    match &st(this).backend {
        Some(Backend::Asio(f)) => f.buffer_size(a, b, c, d),
        Some(Backend::Win(_)) => {
            *a = 64;
            *b = 2048;
            *c = 256;
            *d = -1;
            ASE_OK
        }
        None => ASE_NOT_PRESENT,
    }
}

unsafe extern "system" fn can_sample_rate(this: *mut c_void, sr: f64) -> i32 {
    match &st(this).backend {
        Some(Backend::Asio(f)) => f.can_sample_rate(sr),
        Some(Backend::Win(_)) if WIN_RATES.contains(&sr) => ASE_OK,
        Some(Backend::Win(_)) => ASE_NO_CLOCK,
        None => ASE_NOT_PRESENT,
    }
}

unsafe extern "system" fn get_sample_rate(this: *mut c_void, sr: *mut f64) -> i32 {
    match &st(this).backend {
        Some(Backend::Asio(f)) => f.get_sample_rate(sr),
        Some(Backend::Win(w)) => {
            *sr = w.sr;
            ASE_OK
        }
        None => ASE_NOT_PRESENT,
    }
}

unsafe extern "system" fn set_sample_rate(this: *mut c_void, sr: f64) -> i32 {
    match &mut st(this).backend {
        Some(Backend::Asio(f)) => f.set_sample_rate(sr),
        Some(Backend::Win(w)) if WIN_RATES.contains(&sr) => {
            w.sr = sr;
            ASE_OK
        }
        Some(Backend::Win(_)) => ASE_NO_CLOCK,
        None => ASE_NOT_PRESENT,
    }
}

unsafe extern "system" fn get_clock_sources(this: *mut c_void, c: *mut AsioClockSource, n: *mut i32) -> i32 {
    match &st(this).backend {
        Some(Backend::Asio(f)) => f.clock_sources(c, n),
        Some(Backend::Win(_)) => {
            if !c.is_null() && *n >= 1 {
                let c = &mut *c;
                c.index = 0;
                c.associated_channel = -1;
                c.associated_group = -1;
                c.is_current_source = 1;
                copy_ansi(c.name.as_mut_ptr(), "Reloj interno", 32);
            }
            *n = 1;
            ASE_OK
        }
        None => ASE_NOT_PRESENT,
    }
}

unsafe extern "system" fn set_clock_source(this: *mut c_void, r: i32) -> i32 {
    match &st(this).backend {
        Some(Backend::Asio(f)) => f.set_clock_source(r),
        Some(Backend::Win(_)) if r == 0 => ASE_OK,
        _ => ASE_NOT_PRESENT,
    }
}

unsafe extern "system" fn get_sample_position(this: *mut c_void, p: *mut AsioSamples, t: *mut AsioSamples) -> i32 {
    match &st(this).backend {
        Some(Backend::Asio(f)) => f.sample_position(p, t),
        Some(Backend::Win(_)) => {
            let pos = WIN_POS.load(Ordering::Relaxed);
            let ns = WIN_STAMP_NS.load(Ordering::Relaxed);
            *p = AsioSamples { hi: (pos >> 32) as u32, lo: pos as u32 };
            *t = AsioSamples { hi: (ns >> 32) as u32, lo: ns as u32 };
            ASE_OK
        }
        None => ASE_NOT_PRESENT,
    }
}

unsafe extern "system" fn get_channel_info(this: *mut c_void, info: *mut AsioChannelInfo) -> i32 {
    let s = st(this);
    let info = &mut *info;
    let (list, active) = if info.is_input != 0 {
        (&s.chans_in, &s.active_in)
    } else {
        (&s.chans_out, &s.active_out)
    };
    let Some(c) = usize::try_from(info.channel).ok().and_then(|i| list.get(i)) else {
        return ASE_INVALID_PARAMETER;
    };
    info.is_active = active[info.channel as usize] as i32;
    info.channel_group = 0;
    info.sample_type = ST_FLOAT32_LSB;
    copy_ansi(info.name.as_mut_ptr(), &c.nombre, 32);
    ASE_OK
}

unsafe extern "system" fn create_buffers(
    this: *mut c_void,
    infos: *mut AsioBufferInfo,
    n: i32,
    size: i32,
    cbs: *const AsioCallbacks,
) -> i32 {
    let s = st(this);
    teardown(s);
    // Tomar la configuración más reciente (por ejemplo, después de "Aplicar en el DAW").
    if let Err(e) = load_state(s) {
        set_err(s, e);
    }
    if s.cfg.is_none() || s.backend.is_none() {
        return ASE_NOT_PRESENT;
    }
    if infos.is_null() || cbs.is_null() || n < 0 || size <= 0 {
        return ASE_INVALID_PARAMETER;
    }
    let infos = std::slice::from_raw_parts_mut(infos, n as usize);
    let size = size as usize;

    // Datos de la interfaz, independientes de `s` para poder modificar el estado abajo.
    let (asio, win): (Option<&AsioDriver>, Option<(String, String, f64)>) = match s.backend.as_ref().unwrap() {
        Backend::Asio(d) => (Some(&*(d as *const AsioDriver)), None),
        Backend::Win(w) => (None, Some((w.in_dev.clone(), w.out_dev.clone(), w.sr))),
    };
    let sr = match (asio, &win) {
        (Some(d), _) => {
            let mut r = 48000.0;
            d.get_sample_rate(&mut r);
            r
        }
        (None, Some(w)) => w.2,
        _ => 48000.0,
    }
    .round() as u32;

    let mut eng = Box::new(Engine {
        host: *cbs,
        size,
        sr,
        _mem: vec![0.0; infos.len() * size * 2],
        ins: vec![],
        outs: vec![],
        foc_in: vec![],
        foc_out: vec![],
        foc_acc: vec![],
        caps: vec![],
        rends: vec![],
        out_ready: asio.map(|d| d.output_ready_fn()),
        workers: vec![],
        shm: shared::get(),
        gain_gen: shared::get().map(|x| x.gain_gen.load(Ordering::Relaxed)).unwrap_or(0),
    });

    let mut cap_plan: Vec<(Mode, String, usize)> = vec![];
    let mut rend_plan: Vec<(String, usize)> = vec![];
    let mut cap_idx = |mode: Mode, name: &str, ch: usize| -> usize {
        let i = match cap_plan.iter().position(|p| p.0 == mode && p.1 == name) {
            Some(i) => i,
            None => {
                cap_plan.push((mode, name.to_string(), 0));
                cap_plan.len() - 1
            }
        };
        cap_plan[i].2 = cap_plan[i].2.max(ch + 1);
        i
    };
    let mut rend_idx = |name: &str, ch: usize| -> usize {
        let i = match rend_plan.iter().position(|p| p.0 == name) {
            Some(i) => i,
            None => {
                rend_plan.push((name.to_string(), 0));
                rend_plan.len() - 1
            }
        };
        rend_plan[i].1 = rend_plan[i].1.max(ch + 1);
        i
    };
    fn foc_idx(list: &mut Vec<FocCh>, ch: usize) -> usize {
        match list.iter().position(|f| f.ch == ch as i32) {
            Some(i) => i,
            None => {
                list.push(FocCh { ch: ch as i32, ty: 0, bufs: [std::ptr::null_mut(); 2] });
                list.len() - 1
            }
        }
    }

    let base = eng._mem.as_mut_ptr();
    for (k, info) in infos.iter_mut().enumerate() {
        let buf = base.add(k * size * 2);
        info.buffers = [buf as *mut c_void, buf.add(size) as *mut c_void];
        let is_in = info.is_input != 0;
        let list = if is_in { &s.chans_in } else { &s.chans_out };
        let Some(idx) = usize::try_from(info.channel_num).ok().filter(|&i| i < list.len()) else {
            return ASE_INVALID_PARAMETER;
        };
        let c = &list[idx];
        if is_in {
            s.active_in[idx] = true;
            let src = match (&c.ruta, &win) {
                (Ruta::Interfaz(ch), None) => Src::Asio(foc_idx(&mut eng.foc_in, *ch)),
                (Ruta::Interfaz(ch), Some(w)) if !w.0.is_empty() => Src::Stream(cap_idx(Mode::Capture, &w.0, *ch), *ch),
                (Ruta::Captura(d, ch), _) => Src::Stream(cap_idx(Mode::Capture, d, *ch), *ch),
                (Ruta::Loopback(d, ch), _) => Src::Stream(cap_idx(Mode::Loopback, d, *ch), *ch),
                (Ruta::App(d, ch), _) => Src::Stream(cap_idx(Mode::App, d, *ch), *ch),
                _ => Src::None,
            };
            eng.ins.push(InCh { buf, src, gain: c.gain, idx });
        } else {
            s.active_out[idx] = true;
            let dst = match (&c.ruta, &win) {
                (Ruta::Interfaz(ch), None) => Dst::Asio(foc_idx(&mut eng.foc_out, *ch)),
                (Ruta::Interfaz(ch), Some(w)) if !w.1.is_empty() => Dst::Stream(rend_idx(&w.1, *ch), *ch),
                (Ruta::Salida(d, ch), _) => Dst::Stream(rend_idx(d, *ch), *ch),
                _ => Dst::None,
            };
            eng.outs.push(OutCh { buf, dst, gain: c.gain, idx });
        }
    }

    let ring_frames = (sr as usize).max(size * 8);
    for (mode, name, ch) in cap_plan {
        let ring = Ring::new(ring_frames, ch);
        eng.caps.push(CapStream { mode, name, reader: Reader::new(ring.clone(), sr), ring, scratch: vec![0.0; size * ch] });
    }
    for (name, ch) in rend_plan {
        eng.rends.push(RendStream { name, ring: Ring::new(ring_frames, ch), scratch: vec![0.0; size * ch] });
    }
    eng.foc_acc = vec![vec![0.0; size]; eng.foc_out.len()];

    // Volumen inicial y datos para la app.
    if let Some(sh) = eng.shm {
        for (i, c) in s.chans_in.iter().enumerate() {
            shared::store_f(&sh.gain_in[i], c.gain);
        }
        for (i, c) in s.chans_out.iter().enumerate() {
            shared::store_f(&sh.gain_out[i], c.gain);
        }
        sh.sample_rate.store(sr, Ordering::Relaxed);
        sh.buffer_size.store(size as u32, Ordering::Relaxed);
        sh.routing_hash.store(s.cfg.as_ref().unwrap().routing_hash(), Ordering::Relaxed);
    }

    let ptr = Box::into_raw(eng);
    ENGINE.store(ptr, Ordering::Release);

    if let Some(foc) = asio {
        let eng = &mut *ptr;
        let mut finfos: Vec<AsioBufferInfo> = eng
            .foc_in
            .iter()
            .map(|f| AsioBufferInfo { is_input: 1, channel_num: f.ch, buffers: [std::ptr::null_mut(); 2] })
            .chain(eng.foc_out.iter().map(|f| AsioBufferInfo { is_input: 0, channel_num: f.ch, buffers: [std::ptr::null_mut(); 2] }))
            .collect();
        if finfos.is_empty() {
            // La interfaz necesita al menos un canal para darnos el reloj.
            finfos.push(AsioBufferInfo { is_input: 1, channel_num: 0, buffers: [std::ptr::null_mut(); 2] });
        }
        let r = foc.create_buffers(&mut finfos, size as i32, &OUR_CALLBACKS);
        if r != ASE_OK {
            ENGINE.store(std::ptr::null_mut(), Ordering::Release);
            drop(Box::from_raw(ptr));
            let m = foc.error_message();
            set_err(s, common::tr!(fmt "The interface rejected a buffer of {size} ({r}): {m}", "La interfaz no aceptó el buffer de {size} ({r}): {m}"));
            return r;
        }
        let nin = eng.foc_in.len();
        for (k, fi) in finfos.iter().enumerate() {
            let f = if fi.is_input != 0 {
                match eng.foc_in.get_mut(k) {
                    Some(f) => f,
                    None => continue,
                }
            } else {
                &mut eng.foc_out[k - nin]
            };
            f.bufs = fi.buffers;
            let mut ci = AsioChannelInfo { channel: f.ch, is_input: fi.is_input, is_active: 0, channel_group: 0, sample_type: 0, name: [0; 32] };
            foc.channel_info(&mut ci);
            f.ty = ci.sample_type;
        }
    }

    HOST_MSG.store(
        (*cbs).asio_message.map(|f| f as *mut c_void).unwrap_or(std::ptr::null_mut()),
        Ordering::Release,
    );
    s.engine = ptr;
    let e = &*ptr;
    log(&format!(
        "createBuffers: {n} canales, buffer {size}, {sr} Hz, {} disp. de entrada, {} de salida",
        e.caps.len(),
        e.rends.len()
    ));
    ASE_OK
}

unsafe extern "system" fn dispose_buffers(this: *mut c_void) -> i32 {
    teardown(st(this));
    ASE_OK
}

unsafe extern "system" fn control_panel(_: *mut c_void) -> i32 {
    // Abre la app Simple Matrix (está junto a esta DLL).
    if let Some(dir) = crate::dll_dir() {
        let _ = std::process::Command::new(dir.join("SimpleMatrix.exe")).spawn();
    }
    ASE_OK
}

unsafe extern "system" fn future(this: *mut c_void, sel: i32, opt: *mut c_void) -> i32 {
    match (&st(this).backend, sel) {
        // kAsioCanTimeInfo, kAsioCanTimeCode
        (Some(Backend::Asio(f)), 8 | 9) => f.future(sel, opt),
        _ => ASE_INVALID_PARAMETER,
    }
}

unsafe extern "system" fn output_ready(_: *mut c_void) -> i32 {
    // Nosotros llamamos outputReady de la interfaz después de copiar las salidas.
    ASE_NOT_PRESENT
}

static VTBL: IAsioVtbl = IAsioVtbl {
    query_interface,
    add_ref,
    release,
    init,
    get_driver_name,
    get_driver_version,
    get_error_message,
    start,
    stop,
    get_channels,
    get_latencies,
    get_buffer_size,
    can_sample_rate,
    get_sample_rate,
    set_sample_rate,
    get_clock_sources,
    set_clock_source,
    get_sample_position,
    get_channel_info,
    create_buffers,
    dispose_buffers,
    control_panel,
    future,
    output_ready,
};
