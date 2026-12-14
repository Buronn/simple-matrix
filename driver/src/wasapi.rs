//! Dispositivos de Windows (WASAPI compartido): micrófonos, loopback y salidas.
//! Cada dispositivo corre en su propio hilo y se comunica con el hilo ASIO por un `Ring`.
//! Si el dispositivo no está o se desconecta, se reintenta cada segundo.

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

unsafe fn cliente_de_proceso(pid: u32) -> Result<IAudioClient, String> {
    let e = |e: windows::core::Error| e.to_string();
    let params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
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
    let client = cliente_de_proceso(pid)?;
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
}
