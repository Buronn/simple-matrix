//! Memoria compartida entre el driver (dentro del DAW) y la app:
//! estado, medidores de nivel, volumen en vivo y pedido de reinicio.

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::OnceLock;
use windows::core::w;
use windows::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, FILE_MAP_ALL_ACCESS, PAGE_READWRITE,
};

pub const MAX_CH: usize = 64;
const MAGIC: u32 = 0x534D_5831; // "SMX1"

#[repr(C)]
pub struct Shared {
    pub magic: AtomicU32,
    /// Lo incrementa el driver mientras está cargado en un DAW (~cada 150 ms).
    pub alive: AtomicU32,
    /// Lo incrementa el driver en cada bloque de audio.
    pub heartbeat: AtomicU32,
    pub sample_rate: AtomicU32,
    pub buffer_size: AtomicU32,
    pub iface_in: AtomicU32,
    pub iface_out: AtomicU32,
    /// La app pone 1 para pedirle al DAW que reinicie el audio.
    pub reset_request: AtomicU32,
    /// La app lo incrementa cuando cambia volumen/mute.
    pub gain_gen: AtomicU32,
    pub n_in: AtomicU32,
    pub n_out: AtomicU32,
    /// Huella de la configuración que tiene cargada el driver.
    pub routing_hash: AtomicU64,
    pub peak_in: [AtomicU32; MAX_CH],
    pub peak_out: [AtomicU32; MAX_CH],
    pub gain_in: [AtomicU32; MAX_CH],
    pub gain_out: [AtomicU32; MAX_CH],
    pub error: [AtomicU8; 256],
    pub iface_name: [AtomicU8; 64],
}

static SHARED: OnceLock<Option<&'static Shared>> = OnceLock::new();

/// Abre (o crea) la memoria compartida de esta sesión de Windows.
pub fn get() -> Option<&'static Shared> {
    *SHARED.get_or_init(|| unsafe {
        let size = std::mem::size_of::<Shared>() as u32;
        let h = CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            None,
            PAGE_READWRITE,
            0,
            size,
            w!("Local\\SimpleMatrix_v1"),
        )
        .ok()?;
        let view = MapViewOfFile(h, FILE_MAP_ALL_ACCESS, 0, 0, size as usize);
        if view.Value.is_null() {
            return None;
        }
        // El handle queda abierto mientras viva el proceso.
        let s = &*(view.Value as *const Shared);
        if s.magic.load(Ordering::Acquire) != MAGIC {
            for g in s.gain_in.iter().chain(s.gain_out.iter()) {
                g.store(1f32.to_bits(), Ordering::Relaxed);
            }
            s.magic.store(MAGIC, Ordering::Release);
        }
        Some(s)
    })
}

impl Shared {
    pub fn set_str(field: &[AtomicU8], s: &str) {
        let b = s.as_bytes();
        let n = b.len().min(field.len() - 1);
        for (i, a) in field.iter().enumerate() {
            a.store(if i < n { b[i] } else { 0 }, Ordering::Relaxed);
        }
    }
    pub fn get_str(field: &[AtomicU8]) -> String {
        let v: Vec<u8> = field
            .iter()
            .map(|a| a.load(Ordering::Relaxed))
            .take_while(|&c| c != 0)
            .collect();
        String::from_utf8_lossy(&v).into_owned()
    }
    pub fn set_error(&self, s: &str) {
        Self::set_str(&self.error, s);
    }
    pub fn error(&self) -> String {
        Self::get_str(&self.error)
    }
}

#[inline]
pub fn load_f(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}
#[inline]
pub fn store_f(a: &AtomicU32, v: f32) {
    a.store(v.to_bits(), Ordering::Relaxed);
}
/// Guarda el máximo (para floats positivos el orden de bits coincide con el numérico).
#[inline]
pub fn peak(a: &AtomicU32, v: f32) {
    a.fetch_max(v.abs().to_bits(), Ordering::Relaxed);
}
#[inline]
pub fn take_peak(a: &AtomicU32) -> f32 {
    f32::from_bits(a.swap(0, Ordering::Relaxed))
}
