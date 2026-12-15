//! Dispositivos de Windows (WASAPI): micrófonos, loopback y salidas.
//! Cada dispositivo corre en su propio hilo y se comunica con el hilo ASIO por un `Ring`.
//! Si el dispositivo no está o se desconecta, se reintenta cada segundo.
//!
//! Los cables virtuales (el micrófono virtual de Discord) se abren en modo exclusivo: así el
//! sonido no pasa por el mezclador de Windows y Discord no lo vuelve a captar al transmitir la
//! pantalla completa (si no, tus amigos te escuchan dos veces). Si no se puede, modo normal.

use crate::log::log;
use crate::ring::{Reader, Ring};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use windows::core::{GUID, PCWSTR};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::AvSetMmThreadCharacteristicsW;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Capture,
    Loopback,
    /// Sonido de una aplicación (por ejecutable), con captura por proceso.
    App,
    Render,
    /// Salida en modo exclusivo (cables virtuales): no aparece en la captura de pantalla.
    /// Si el dispositivo no lo permite, funciona como `Render`.
    RenderExclusivo,
}

pub struct Worker {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Worker {
    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

pub fn spawn(mode: Mode, name: String, ring: Arc<Ring>, sr: u32) -> Worker {
    let stop = Arc::new(AtomicBool::new(false));
    let st = stop.clone();
    let handle = std::thread::Builder::new()
        .name(format!("simple-matrix {name}"))
        .spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            timeBeginPeriod(1);
            pro_audio_priority();

            let mut last_err = String::new();
            while !st.load(Ordering::Acquire) {
                match run(mode, &name, &ring, sr, &st) {
                    Ok(()) => break,
                    Err(e) => {
                        if e != last_err {
                            log(&format!("{mode:?} \"{name}\": {e}"));
                            last_err = e;
                        }
                        for _ in 0..20 {
                            if st.load(Ordering::Acquire) {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(50));
                        }
                    }
                }
            }
            timeEndPeriod(1);
            CoUninitialize();
        })
        .ok();
    Worker { stop, handle }
}

/// Prioridad de audio profesional (MMCSS) para el hilo actual.
pub fn pro_audio_priority() {
    let task: Vec<u16> = "Pro Audio\0".encode_utf16().collect();
    let mut idx = 0u32;
    unsafe {
        let _ = AvSetMmThreadCharacteristicsW(PCWSTR(task.as_ptr()), &mut idx);
    }
}

const FLOAT_SUBTYPE: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

unsafe fn run(
    mode: Mode,
    name: &str,
    ring: &Arc<Ring>,
    sr: u32,
    stop: &AtomicBool,
) -> Result<(), String> {
    let e = |e: windows::core::Error| e.to_string();
    if mode == Mode::App {
        return run_app(name, ring, sr, stop);
    }
    let dev = common::devices::find(mode != Mode::Capture, name)?;
    if mode == Mode::RenderExclusivo {
        match abrir_exclusivo(&dev, sr, &FORMATOS) {
            Ok(x) => return run_exclusivo(name, x, ring, sr, stop),
            Err(err) => log(&format!(
                "Render \"{name}\": no se pudo abrir en modo exclusivo ({err}); se usa el modo normal \
                 (al transmitir la pantalla completa en Discord se te puede escuchar dos veces)"
            )),
        }
    }
    let mode = if mode == Mode::RenderExclusivo { Mode::Render } else { mode };
    let client: IAudioClient = dev.Activate(CLSCTX_ALL, None).map_err(e)?;

    // Formato: el del mezclador de Windows, pero en float32 y a la frecuencia de la Focusrite.
    let mix = client.GetMixFormat().map_err(e)?;
    let mut fmt: WAVEFORMATEXTENSIBLE = std::mem::zeroed();
    let tag = (*mix).wFormatTag;
    let extensible = tag == 0xFFFE && (*mix).cbSize >= 22;
    if extensible {
        fmt = *(mix as *const WAVEFORMATEXTENSIBLE);
    } else {
        fmt.Format = *mix;
    }
    CoTaskMemFree(Some(mix as *const _));
    let dch = fmt.Format.nChannels as usize;
    if extensible {
        fmt.SubFormat = FLOAT_SUBTYPE;
        fmt.Samples.wValidBitsPerSample = 32;
    } else {
        fmt.Format.wFormatTag = 3; // WAVE_FORMAT_IEEE_FLOAT
        fmt.Format.cbSize = 0;
    }
    fmt.Format.wBitsPerSample = 32;
    fmt.Format.nBlockAlign = (4 * dch) as u16;
    fmt.Format.nSamplesPerSec = sr;
    fmt.Format.nAvgBytesPerSec = sr * 4 * dch as u32;

    let mut flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    if mode == Mode::Loopback {
        flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
    }
    // Salidas: 50 ms de capacidad para poder mantener 3 periodos llenos (ver `target`).
    let duracion = if mode == Mode::Render { 500_000 } else { 200_000 };
    client
        .Initialize(AUDCLNT_SHAREMODE_SHARED, flags, duracion, 0, &fmt.Format, None)
        .map_err(e)?;
    log(&format!("{mode:?} \"{name}\": abierto ({dch} canales, {sr} Hz)"));

    let rc = ring.ch;
    if mode == Mode::Render {
        let rend: IAudioRenderClient = client.GetService().map_err(e)?;
        let bufsz = client.GetBufferSize().map_err(e)?;
        let mut defp = 0i64;
        client.GetDevicePeriod(Some(&mut defp), None).map_err(e)?;
        let period = (defp as u64 * sr as u64 / 10_000_000) as u32;
        // 3 periodos: los dispositivos virtuales (VB-Cable) a veces leen dos periodos seguidos;
        // con solo 1,5 faltaban 5 ms y Windows los rellenaba con silencio (cortes de ~5 ms).
        let target = (period * 3).clamp(64, bufsz);
        let mut reader = Reader::new(ring.clone(), sr);
        let mut tmp = vec![0f32; bufsz as usize * rc];
        client.Start().map_err(e)?;
        while !stop.load(Ordering::Acquire) {
            let pad = client.GetCurrentPadding().map_err(e)?;
            if pad < target {
                let n = (target - pad) as usize;
                let p = rend.GetBuffer(n as u32).map_err(e)? as *mut f32;
                reader.read(&mut tmp[..n * rc]);
                let dst = std::slice::from_raw_parts_mut(p, n * dch);
                dst.fill(0.0);
                for f in 0..n {
                    for c in 0..rc.min(dch) {
                        dst[f * dch + c] = tmp[f * rc + c];
                    }
                }
                rend.ReleaseBuffer(n as u32, 0).map_err(e)?;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let _ = client.Stop();
    } else {
        let cap: IAudioCaptureClient = client.GetService().map_err(e)?;
        let mut tmp: Vec<f32> = Vec::with_capacity(sr as usize * rc);
        client.Start().map_err(e)?;
        while !stop.load(Ordering::Acquire) {
            while cap.GetNextPacketSize().map_err(e)? > 0 {
                let mut data = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut fl = 0u32;
                cap.GetBuffer(&mut data, &mut frames, &mut fl, None, None).map_err(e)?;
                let n = frames as usize;
                tmp.clear();
                tmp.resize(n * rc, 0.0);
                if fl & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) == 0 && !data.is_null() {
                    let src = std::slice::from_raw_parts(data as *const f32, n * dch);
                    for f in 0..n {
                        for c in 0..rc.min(dch) {
                            tmp[f * rc + c] = src[f * dch + c];
                        }
                    }
                }
                cap.ReleaseBuffer(frames).map_err(e)?;
                ring.push(&tmp);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let _ = client.Stop();
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Salida en modo exclusivo (cables virtuales).

/// Cables virtuales (VB-Cable "CABLE Input", "CABLE-A Input", Hi-Fi Cable...): se usan como
/// micrófono de Discord y nadie más necesita sonar por ellos.
pub fn es_cable_virtual(nombre: &str) -> bool {
    nombre.to_lowercase().contains("cable")
}

const PCM_SUBTYPE: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);

/// Cómo se escriben las muestras en el buffer del dispositivo.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Muestra {
    F32,
    I32,
    I24,
    I16,
}

impl Muestra {
    fn bytes(self) -> usize {
        match self {
            Muestra::F32 | Muestra::I32 => 4,
            Muestra::I24 => 3,
            Muestra::I16 => 2,
        }
    }

    /// Escribe una muestra (-1..1) en `dst`, que mide `self.bytes()`.
    fn escribir(self, v: f32, dst: &mut [u8]) {
        let v = v.clamp(-1.0, 1.0);
        match self {
            Muestra::F32 => dst.copy_from_slice(&v.to_le_bytes()),
            Muestra::I32 => dst.copy_from_slice(&((v as f64 * 2147483647.0) as i32).to_le_bytes()),
            Muestra::I24 => dst.copy_from_slice(&((v * 8388607.0) as i32).to_le_bytes()[..3]),
            Muestra::I16 => dst.copy_from_slice(&((v * 32767.0) as i16).to_le_bytes()),
        }
    }
}

/// Formatos que se prueban, en orden: (muestra, bits válidos).
/// VB-Cable acepta 24 y 16 bits en modo exclusivo.
const FORMATOS: [(Muestra, u16); 5] = [
    (Muestra::F32, 32),
    (Muestra::I32, 32),
    (Muestra::I32, 24),
    (Muestra::I24, 24),
    (Muestra::I16, 16),
];

struct Exclusivo {
    client: IAudioClient,
    muestra: Muestra,
    dch: usize,
    /// Periodo del dispositivo, en frames.
    period: u32,
}

/// Abre la salida en modo exclusivo, con el primer formato de `formatos` que acepte.
unsafe fn abrir_exclusivo(dev: &IMMDevice, sr: u32, formatos: &[(Muestra, u16)]) -> Result<Exclusivo, String> {
    let e = |e: windows::core::Error| e.to_string();
    let client: IAudioClient = dev.Activate(CLSCTX_ALL, None).map_err(e)?;
    let mix = client.GetMixFormat().map_err(e)?;
    let dch = (*mix).nChannels as usize;
    let sr_windows = (*mix).nSamplesPerSec;
    let mascara = if (*mix).wFormatTag == 0xFFFE && (*mix).cbSize >= 22 {
        (*(mix as *const WAVEFORMATEXTENSIBLE)).dwChannelMask
    } else if dch == 2 {
        3
    } else {
        0
    };
    CoTaskMemFree(Some(mix as *const _));
    // Un cable virtual pasa el audio tal cual al otro lado: con otra frecuencia que la que
    // tiene configurada en Windows, la voz podría sonar más aguda o más grave.
    if sr_windows != sr {
        return Err(format!("Windows lo tiene a {sr_windows} Hz y el DAW está a {sr} Hz"));
    }

    let formato = |m: Muestra, validos: u16| {
        let mut f: WAVEFORMATEXTENSIBLE = std::mem::zeroed();
        let b = m.bytes() as u16;
        f.Format.wFormatTag = 0xFFFE; // WAVE_FORMAT_EXTENSIBLE
        f.Format.nChannels = dch as u16;
        f.Format.nSamplesPerSec = sr;
        f.Format.wBitsPerSample = b * 8;
        f.Format.nBlockAlign = b * dch as u16;
        f.Format.nAvgBytesPerSec = sr * (b as u32) * dch as u32;
        f.Format.cbSize = 22;
        f.Samples.wValidBitsPerSample = validos;
        f.dwChannelMask = mascara;
        f.SubFormat = if m == Muestra::F32 { FLOAT_SUBTYPE } else { PCM_SUBTYPE };
        f
    };
    let (muestra, fmt) = formatos
        .iter()
        .map(|&(m, v)| (m, formato(m, v)))
        .find(|(_, f)| client.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, &f.Format, None) == windows::core::HRESULT(0))
        .ok_or("no acepta el modo exclusivo")?;

    let mut defp = 0i64;
    client.GetDevicePeriod(Some(&mut defp), None).map_err(e)?;
    // Buffer de ~100 ms; se mantienen llenos 3 periodos, igual que en modo normal.
    let dur = (defp * 10).max(1_000_000);
    let client = match client.Initialize(AUDCLNT_SHAREMODE_EXCLUSIVE, 0, dur, defp, &fmt.Format, None) {
        Ok(()) => client,
        Err(err) if err.code() == AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED => {
            // Repetir con el tamaño que propone el dispositivo.
            let frames = client.GetBufferSize().map_err(e)? as i64;
            let dur = (10_000_000 * frames + sr as i64 / 2) / sr as i64;
            let c: IAudioClient = dev.Activate(CLSCTX_ALL, None).map_err(e)?;
            c.Initialize(AUDCLNT_SHAREMODE_EXCLUSIVE, 0, dur, defp, &fmt.Format, None).map_err(e)?;
            c
        }
        Err(err) => return Err(e(err)),
    };
    let period = ((defp as u64 * sr as u64 / 10_000_000) as u32).max(1);
    Ok(Exclusivo { client, muestra, dch, period })
}

unsafe fn run_exclusivo(name: &str, x: Exclusivo, ring: &Arc<Ring>, sr: u32, stop: &AtomicBool) -> Result<(), String> {
    let e = |e: windows::core::Error| e.to_string();
    let Exclusivo { client, muestra, dch, period } = x;
    log(&format!("Render \"{name}\": abierto en modo exclusivo ({dch} canales, {sr} Hz, {muestra:?})"));
    let rc = ring.ch;
    let rend: IAudioRenderClient = client.GetService().map_err(e)?;
    let bufsz = client.GetBufferSize().map_err(e)?;
    let target = (period * 3).clamp(64, bufsz);
    let mut reader = Reader::new(ring.clone(), sr);
    let mut tmp = vec![0f32; bufsz as usize * rc];
    let mb = muestra.bytes();
    // El buffer empieza en silencio, así el dispositivo arranca sin basura.
    let p = rend.GetBuffer(target).map_err(e)?;
    std::ptr::write_bytes(p, 0, target as usize * dch * mb);
    rend.ReleaseBuffer(target, 0).map_err(e)?;
    client.Start().map_err(e)?;
    while !stop.load(Ordering::Acquire) {
        let pad = client.GetCurrentPadding().map_err(e)?;
        if pad < target {
            let n = (target - pad) as usize;
            let p = rend.GetBuffer(n as u32).map_err(e)?;
            reader.read(&mut tmp[..n * rc]);
            let dst = std::slice::from_raw_parts_mut(p, n * dch * mb);
            dst.fill(0);
            for f in 0..n {
                for c in 0..rc.min(dch) {
                    let o = (f * dch + c) * mb;
                    muestra.escribir(tmp[f * rc + c], &mut dst[o..o + mb]);
                }
            }
            rend.ReleaseBuffer(n as u32, 0).map_err(e)?;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let _ = client.Stop();
    Ok(())
}

// ---------------------------------------------------------------------------
// Captura por aplicación (Windows 10 2004 o más nuevo).

use windows::core::{implement, Interface, IUnknown, HRESULT};
use windows::core::PROPVARIANT;

#[implement(IActivateAudioInterfaceCompletionHandler, IAgileObject)]
struct Listo(std::sync::mpsc::Sender<()>);

impl IAgileObject_Impl for Listo_Impl {}

impl IActivateAudioInterfaceCompletionHandler_Impl for Listo_Impl {
    fn ActivateCompleted(&self, _op: Option<&IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

/// PROPVARIANT con un BLOB (la estructura de windows-rs no trae constructor para esto).
#[repr(C)]
struct PropBlob {
    vt: u16,
    r: [u16; 3],
    cb: u32,
    _pad: u32,
    p: *const u8,
}

/// `modo`: incluir la aplicación (lo normal) o excluirla (todo menos ella, como hace Discord
/// al transmitir la pantalla completa; solo se usa en las pruebas).
unsafe fn cliente_de_proceso(pid: u32, modo: PROCESS_LOOPBACK_MODE) -> Result<IAudioClient, String> {
    let e = |e: windows::core::Error| e.to_string();
    let params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: modo,
            },
        },
    };
    let pv = PropBlob {
        vt: 65, // VT_BLOB
        r: [0; 3],
        cb: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
        _pad: 0,
        p: &params as *const _ as *const u8,
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Listo(tx).into();
    let op = ActivateAudioInterfaceAsync(
        VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
        &IAudioClient::IID,
        Some(&pv as *const PropBlob as *const PROPVARIANT),
        &handler,
    )
    .map_err(|e| format!("tu Windows no permite capturar aplicaciones ({e})"))?;
    rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "Windows no respondió".to_string())?;
    let mut hr = HRESULT(0);
    let mut unk: Option<IUnknown> = None;
    op.GetActivateResult(&mut hr, &mut unk).map_err(e)?;
    hr.ok().map_err(e)?;
    unk.ok_or("sin cliente de audio")?.cast().map_err(e)
}

unsafe fn run_app(exe: &str, ring: &Arc<Ring>, sr: u32, stop: &AtomicBool) -> Result<(), String> {
    let e = |e: windows::core::Error| e.to_string();
    let pid = common::apps::pid_raiz(exe).ok_or("la aplicación no está abierta")?;
    let client = cliente_de_proceso(pid, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE)?;
    let dch = 2usize;
    let fmt = WAVEFORMATEX {
        wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
        nChannels: dch as u16,
        nSamplesPerSec: sr,
        nAvgBytesPerSec: sr * 4 * dch as u32,
        nBlockAlign: (4 * dch) as u16,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    let flags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 200_000, 0, &fmt, None).map_err(e)?;
    log(&format!("App \"{exe}\": abierta (proceso {pid}, {sr} Hz)"));

    let rc = ring.ch;
    let cap: IAudioCaptureClient = client.GetService().map_err(e)?;
    let mut tmp: Vec<f32> = Vec::with_capacity(sr as usize * rc);
    // Bloque de silencio para cuando la aplicación no manda nada (el DAW sigue recibiendo).
    let mut ultimo = std::time::Instant::now();
    let mut revisar = std::time::Instant::now();
    client.Start().map_err(e)?;
    while !stop.load(Ordering::Acquire) {
        let mut hubo = false;
        while cap.GetNextPacketSize().map_err(e)? > 0 {
            let mut data = std::ptr::null_mut();
            let mut frames = 0u32;
            let mut fl = 0u32;
            cap.GetBuffer(&mut data, &mut frames, &mut fl, None, None).map_err(e)?;
            let n = frames as usize;
            tmp.clear();
            tmp.resize(n * rc, 0.0);
            if fl & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) == 0 && !data.is_null() {
                let src = std::slice::from_raw_parts(data as *const f32, n * dch);
                for f in 0..n {
                    for c in 0..rc.min(dch) {
                        tmp[f * rc + c] = src[f * dch + c];
                    }
                }
            }
            cap.ReleaseBuffer(frames).map_err(e)?;
            ring.push(&tmp);
            hubo = true;
        }
        if hubo {
            ultimo = std::time::Instant::now();
        } else if ultimo.elapsed() >= Duration::from_millis(40) {
            // La captura por aplicación no entrega nada mientras la aplicación calla:
            // rellenar con silencio para que el ritmo no se corte.
            let n = (sr as u128 * ultimo.elapsed().as_micros() / 1_000_000) as usize;
            tmp.clear();
            tmp.resize(n * rc, 0.0);
            ring.push(&tmp);
            ultimo = std::time::Instant::now();
        }
        if revisar.elapsed() > Duration::from_secs(2) {
            revisar = std::time::Instant::now();
            if !common::apps::vivo(pid) {
                let _ = client.Stop();
                return Err("la aplicación se cerró".into());
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let _ = client.Stop();
    Ok(())
}

#[cfg(test)]
mod tests {
    /// Captura 3 s de una aplicación: SM_APP=chrome.exe cargo test -p simple_matrix captura_app -- --ignored --nocapture
    #[test]
    #[ignore]
    fn captura_app() {
        use super::*;
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let exe = std::env::var("SM_APP").unwrap_or("chrome.exe".into());
        println!("raíz de {exe}: {:?}", common::apps::pid_raiz(&exe));
        for a in common::apps::lista() {
            println!("  {} ({}) sonando={}", a.nombre, a.exe, a.sonando);
        }
        let ring = Ring::new(48000, 2);
        let w = spawn(Mode::App, exe, ring.clone(), 48000);
        let mut reader = Reader::new(ring.clone(), 48000);
        let mut buf = vec![0f32; 480 * 2];
        let mut pico = 0f32;
        let t = std::time::Instant::now();
        while t.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(10));
            reader.read(&mut buf);
            pico = buf.iter().fold(pico, |m, v| m.max(v.abs()));
        }
        w.stop();
        println!("pico: {:.1} dB", 20.0 * pico.max(1e-9).log10());
    }

    /// Discord, al transmitir la pantalla completa, capta el sonido de todo menos de sí mismo.
    /// Toca un tono de 997 Hz en modo normal y en modo exclusivo y mide cuánto llega a esa captura.
    /// Nunca usar `CABLE Input` (llega al micrófono de Discord):
    /// SM_SALIDA="Steam Streaming Speakers" cargo test --release -p simple_matrix exclusivo_no_se_capta -- --ignored --nocapture
    #[test]
    #[ignore]
    fn exclusivo_no_se_capta() {
        use super::*;
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let salida = std::env::var("SM_SALIDA").unwrap_or("Steam Streaming Speakers".into());
        assert!(!salida.to_lowercase().contains("cable"), "no mandar audio de prueba al cable");
        let excluir = common::apps::pid_raiz("Discord.exe")
            .or_else(|| common::apps::pid_raiz("explorer.exe"))
            .expect("sin proceso para excluir");
        let sr = 48000u32;
        let casos: [(&str, Option<&[(Muestra, u16)]>); 4] = [
            ("normal", None),
            ("exclusivo", Some(&FORMATOS)),
            ("exclusivo 24 bits", Some(&[(Muestra::I24, 24)])),
            ("exclusivo 16 bits", Some(&[(Muestra::I16, 16)])),
        ];
        let base = unsafe { medir_tono(excluir, &Ring::new(sr as usize, 2), sr) };
        println!("sin nada sonando: {base:.1} dB");
        let mut normal = 0f32;
        for (nombre, formatos) in casos {
            let ring = Ring::new(sr as usize, 2);
            let stop = Arc::new(AtomicBool::new(false));
            let (r, st, sal) = (ring.clone(), stop.clone(), salida.clone());
            let lista = formatos.map(|f| f.to_vec());
            let h = std::thread::spawn(move || unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                match lista {
                    None => run(Mode::Render, &sal, &r, sr, &st),
                    Some(f) => {
                        let dev = common::devices::find(true, &sal)?;
                        let x = abrir_exclusivo(&dev, sr, &f)?;
                        run_exclusivo(&sal, x, &r, sr, &st)
                    }
                }
            });
            std::thread::sleep(Duration::from_millis(500));
            let db = unsafe { medir_tono(excluir, &ring, sr) };
            stop.store(true, Ordering::Release);
            let res = h.join().unwrap();
            println!("{nombre}: tono captado {db:.1} dB ({res:?})");
            assert!(res.is_ok());
            if formatos.is_none() {
                assert!(db > -20.0, "en modo normal la captura tendría que oír el tono");
                normal = db;
            } else {
                // El tono sale a -12 dB; lo que queda es el resto del sonido de la PC ('base').
                assert!(db < normal - 30.0, "en modo exclusivo la captura no tendría que oír el tono");
            }
        }
    }

    /// Las muestras quedan en el formato del dispositivo (little endian, con signo).
    #[test]
    fn escribir_muestras() {
        use super::Muestra;
        let mut b = [0u8; 4];
        Muestra::I24.escribir(1.0, &mut b[..3]);
        assert_eq!(&b[..3], &[0xFF, 0xFF, 0x7F]);
        Muestra::I24.escribir(-1.0, &mut b[..3]);
        assert_eq!(&b[..3], &[0x01, 0x00, 0x80]);
        Muestra::I24.escribir(2.0, &mut b[..3]);
        assert_eq!(&b[..3], &[0xFF, 0xFF, 0x7F], "satura en vez de dar la vuelta");
        Muestra::I16.escribir(-0.5, &mut b[..2]);
        assert_eq!(i16::from_le_bytes([b[0], b[1]]), -16383);
        Muestra::I32.escribir(1.0, &mut b);
        assert_eq!(i32::from_le_bytes(b), i32::MAX);
        Muestra::F32.escribir(0.25, &mut b);
        assert_eq!(f32::from_le_bytes(b), 0.25);
    }

    /// Captura todo menos `excluir` durante 2 s mientras manda un tono al `ring`.
    /// Devuelve la amplitud del tono en la captura (Goertzel, ignora el resto del sonido).
    unsafe fn medir_tono(excluir: u32, ring: &super::Arc<super::Ring>, sr: u32) -> f32 {
        use super::*;
        let client = cliente_de_proceso(excluir, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE).unwrap();
        let fmt = WAVEFORMATEX {
            wFormatTag: 3,
            nChannels: 2,
            nSamplesPerSec: sr,
            nAvgBytesPerSec: sr * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        let flags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM;
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 200_000, 0, &fmt, None).unwrap();
        let cap: IAudioCaptureClient = client.GetService().unwrap();
        client.Start().unwrap();
        let w = 2.0 * std::f32::consts::PI * 997.0 / sr as f32;
        let (mut fase, mut mono) = (0u64, Vec::new());
        let t = std::time::Instant::now();
        let mut enviados = 0u64;
        while t.elapsed() < Duration::from_secs(2) {
            let debe = t.elapsed().as_micros() as u64 * sr as u64 / 1_000_000 + 2400;
            let mut bloque = vec![];
            while enviados < debe {
                let v = 0.25 * (w * fase as f32).sin();
                bloque.extend([v, v]);
                fase += 1;
                enviados += 1;
            }
            ring.push(&bloque);
            while cap.GetNextPacketSize().unwrap() > 0 {
                let (mut data, mut n, mut fl) = (std::ptr::null_mut(), 0u32, 0u32);
                cap.GetBuffer(&mut data, &mut n, &mut fl, None, None).unwrap();
                let silencio = fl & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null();
                for f in 0..n as usize {
                    mono.push(if silencio { 0.0 } else { *(data as *const f32).add(f * 2) });
                }
                cap.ReleaseBuffer(n).unwrap();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = client.Stop();
        // Goertzel por bloques de 0,1 s; el mayor.
        let mut max = 0f32;
        for b in mono.chunks(4800).filter(|b| b.len() == 4800) {
            let (mut s1, mut s2) = (0f32, 0f32);
            let k = 2.0 * w.cos();
            for &x in b {
                let s0 = x + k * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let pot = s1 * s1 + s2 * s2 - k * s1 * s2;
            max = max.max(2.0 * pot.sqrt() / b.len() as f32);
        }
        20.0 * max.max(1e-9).log10()
    }
}
