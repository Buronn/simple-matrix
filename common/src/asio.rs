//! Tipos y vtable de la interfaz IASIO (ASIO SDK), definidos a mano.
//! En Windows x64 `long` es de 32 bits y todas las convenciones de llamada son la misma.

use std::ffi::c_void;
use windows::core::GUID;

pub const ASE_OK: i32 = 0;
pub const ASE_SUCCESS: i32 = 0x3f4847a0;
pub const ASE_NOT_PRESENT: i32 = -1000;
pub const ASE_HW_MALFUNCTION: i32 = -999;
pub const ASE_INVALID_PARAMETER: i32 = -998;
pub const ASE_INVALID_MODE: i32 = -997;

// Tipos de muestra
pub const ST_INT16_LSB: i32 = 16;
pub const ST_INT24_LSB: i32 = 17;
pub const ST_INT32_LSB: i32 = 18;
pub const ST_FLOAT32_LSB: i32 = 19;
pub const ST_FLOAT64_LSB: i32 = 20;
pub const ST_INT32_LSB16: i32 = 24;
pub const ST_INT32_LSB18: i32 = 25;
pub const ST_INT32_LSB20: i32 = 26;
pub const ST_INT32_LSB24: i32 = 27;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct AsioSamples {
    pub hi: u32,
    pub lo: u32,
}

#[repr(C)]
pub struct AsioClockSource {
    pub index: i32,
    pub associated_channel: i32,
    pub associated_group: i32,
    pub is_current_source: i32,
    pub name: [u8; 32],
}

#[repr(C)]
pub struct AsioChannelInfo {
    pub channel: i32,
    pub is_input: i32,
    pub is_active: i32,
    pub channel_group: i32,
    pub sample_type: i32,
    pub name: [u8; 32],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AsioBufferInfo {
    pub is_input: i32,
    pub channel_num: i32,
    pub buffers: [*mut c_void; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AsioCallbacks {
    pub buffer_switch: Option<unsafe extern "C" fn(i32, i32)>,
    pub sample_rate_did_change: Option<unsafe extern "C" fn(f64)>,
    pub asio_message: Option<unsafe extern "C" fn(i32, i32, *mut c_void, *mut f64) -> i32>,
    pub buffer_switch_time_info:
        Option<unsafe extern "C" fn(*mut c_void, i32, i32) -> *mut c_void>,
}

type This = *mut c_void;

#[repr(C)]
pub struct IAsioVtbl {
    pub query_interface: unsafe extern "system" fn(This, *const GUID, *mut *mut c_void) -> i32,
    pub add_ref: unsafe extern "system" fn(This) -> u32,
    pub release: unsafe extern "system" fn(This) -> u32,
    pub init: unsafe extern "system" fn(This, *mut c_void) -> i32,
    pub get_driver_name: unsafe extern "system" fn(This, *mut u8),
    pub get_driver_version: unsafe extern "system" fn(This) -> i32,
    pub get_error_message: unsafe extern "system" fn(This, *mut u8),
    pub start: unsafe extern "system" fn(This) -> i32,
    pub stop: unsafe extern "system" fn(This) -> i32,
    pub get_channels: unsafe extern "system" fn(This, *mut i32, *mut i32) -> i32,
    pub get_latencies: unsafe extern "system" fn(This, *mut i32, *mut i32) -> i32,
    pub get_buffer_size:
        unsafe extern "system" fn(This, *mut i32, *mut i32, *mut i32, *mut i32) -> i32,
    pub can_sample_rate: unsafe extern "system" fn(This, f64) -> i32,
    pub get_sample_rate: unsafe extern "system" fn(This, *mut f64) -> i32,
    pub set_sample_rate: unsafe extern "system" fn(This, f64) -> i32,
    pub get_clock_sources: unsafe extern "system" fn(This, *mut AsioClockSource, *mut i32) -> i32,
    pub set_clock_source: unsafe extern "system" fn(This, i32) -> i32,
    pub get_sample_position:
        unsafe extern "system" fn(This, *mut AsioSamples, *mut AsioSamples) -> i32,
    pub get_channel_info: unsafe extern "system" fn(This, *mut AsioChannelInfo) -> i32,
    pub create_buffers: unsafe extern "system" fn(
        This,
        *mut AsioBufferInfo,
        i32,
        i32,
        *const AsioCallbacks,
    ) -> i32,
    pub dispose_buffers: unsafe extern "system" fn(This) -> i32,
    pub control_panel: unsafe extern "system" fn(This) -> i32,
    pub future: unsafe extern "system" fn(This, i32, *mut c_void) -> i32,
    pub output_ready: unsafe extern "system" fn(This) -> i32,
}

#[link(name = "ole32")]
extern "system" {
    fn CoCreateInstance(
        clsid: *const GUID,
        outer: *mut c_void,
        ctx: u32,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> i32;
}

/// Driver ASIO real (por ejemplo, la Focusrite) cargado por COM.
pub struct AsioDriver {
    p: *mut *const IAsioVtbl,
}

unsafe impl Send for AsioDriver {}
unsafe impl Sync for AsioDriver {}

fn parse_guid(s: &str) -> Option<GUID> {
    let hex: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 32 {
        return None;
    }
    u128::from_str_radix(&hex, 16).ok().map(GUID::from_u128)
}

/// Drivers ASIO instalados (sin contar Simple Matrix).
pub fn list_drivers() -> Vec<String> {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    let Ok(root) = winreg::RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey("SOFTWARE\\ASIO") else {
        return vec![];
    };
    let mut v: Vec<String> = root
        .enum_keys()
        .filter_map(|k| k.ok())
        .filter(|k| k != crate::DRIVER_NAME)
        .collect();
    v.sort_by_key(|k| k.to_lowercase());
    v
}

/// ¿Está registrado el driver Simple Matrix?
pub fn driver_installed() -> bool {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    winreg::RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(format!("SOFTWARE\\ASIO\\{}", crate::DRIVER_NAME))
        .is_ok()
}

/// Abre un driver un momento para saber cuántos canales tiene.
pub fn probe_channels(name: &str) -> Result<(usize, usize), String> {
    let d = AsioDriver::load(name)?;
    if !d.init(std::ptr::null_mut()) {
        let m = d.error_message();
        return Err(if m.is_empty() { "la interfaz está ocupada o desconectada".into() } else { m });
    }
    let (i, o) = d.channels();
    Ok((i.max(0) as usize, o.max(0) as usize))
}

impl AsioDriver {
    /// Busca el driver por nombre en HKLM\SOFTWARE\ASIO y lo crea.
    pub fn load(name: &str) -> Result<AsioDriver, String> {
        use winreg::enums::HKEY_LOCAL_MACHINE;
        let root = winreg::RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey("SOFTWARE\\ASIO")
            .map_err(|_| crate::tr!("No ASIO drivers installed", "No hay drivers ASIO instalados").to_string())?;
        let want = name.to_lowercase();
        let keys: Vec<String> = root.enum_keys().filter_map(|k| k.ok()).collect();
        let key = keys
            .iter()
            .find(|k| k.to_lowercase() == want)
            .or_else(|| keys.iter().find(|k| k.to_lowercase().contains(&want)))
            .ok_or_else(|| crate::tr!(fmt "ASIO driver \"{name}\" not found", "No encontré el driver ASIO \"{name}\""))?;
        if key.to_lowercase().contains("simple matrix") {
            return Err("interfaz_asio no puede ser el propio Simple Matrix".into());
        }
        let clsid: String = root
            .open_subkey(key)
            .and_then(|k| k.get_value("CLSID"))
            .map_err(|_| format!("El driver \"{key}\" no tiene CLSID"))?;
        let guid = parse_guid(&clsid).ok_or("CLSID inválido")?;
        let mut out: *mut c_void = std::ptr::null_mut();
        // Por convención ASIO, el CLSID también se usa como IID.
        let hr = unsafe { CoCreateInstance(&guid, std::ptr::null_mut(), 1, &guid, &mut out) };
        if hr < 0 || out.is_null() {
            return Err(crate::tr!(fmt "Couldn't open \"{key}\" (HRESULT {hr:#x})", "No pude abrir \"{key}\" (HRESULT {hr:#x})"));
        }
        Ok(AsioDriver { p: out as *mut *const IAsioVtbl })
    }

    #[inline]
    fn v(&self) -> &IAsioVtbl {
        unsafe { &**self.p }
    }
    #[inline]
    pub fn this(&self) -> This {
        self.p as This
    }

    pub fn init(&self, sys: *mut c_void) -> bool {
        unsafe { (self.v().init)(self.this(), sys) != 0 }
    }
    pub fn error_message(&self) -> String {
        let mut b = [0u8; 128];
        unsafe { (self.v().get_error_message)(self.this(), b.as_mut_ptr()) };
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        String::from_utf8_lossy(&b[..end]).into_owned()
    }
    pub fn start(&self) -> i32 {
        unsafe { (self.v().start)(self.this()) }
    }
    pub fn stop(&self) -> i32 {
        unsafe { (self.v().stop)(self.this()) }
    }
    pub fn channels(&self) -> (i32, i32) {
        let (mut i, mut o) = (0, 0);
        unsafe { (self.v().get_channels)(self.this(), &mut i, &mut o) };
        (i, o)
    }
    pub fn latencies(&self, i: *mut i32, o: *mut i32) -> i32 {
        unsafe { (self.v().get_latencies)(self.this(), i, o) }
    }
    pub fn buffer_size(&self, a: *mut i32, b: *mut i32, c: *mut i32, d: *mut i32) -> i32 {
        unsafe { (self.v().get_buffer_size)(self.this(), a, b, c, d) }
    }
    pub fn can_sample_rate(&self, sr: f64) -> i32 {
        unsafe { (self.v().can_sample_rate)(self.this(), sr) }
    }
    pub fn get_sample_rate(&self, sr: *mut f64) -> i32 {
        unsafe { (self.v().get_sample_rate)(self.this(), sr) }
    }
    pub fn set_sample_rate(&self, sr: f64) -> i32 {
        unsafe { (self.v().set_sample_rate)(self.this(), sr) }
    }
    pub fn clock_sources(&self, c: *mut AsioClockSource, n: *mut i32) -> i32 {
        unsafe { (self.v().get_clock_sources)(self.this(), c, n) }
    }
    pub fn set_clock_source(&self, r: i32) -> i32 {
        unsafe { (self.v().set_clock_source)(self.this(), r) }
    }
    pub fn sample_position(&self, s: *mut AsioSamples, t: *mut AsioSamples) -> i32 {
        unsafe { (self.v().get_sample_position)(self.this(), s, t) }
    }
    pub fn channel_info(&self, info: *mut AsioChannelInfo) -> i32 {
        unsafe { (self.v().get_channel_info)(self.this(), info) }
    }
    pub fn create_buffers(
        &self,
        infos: &mut [AsioBufferInfo],
        size: i32,
        cbs: *const AsioCallbacks,
    ) -> i32 {
        unsafe {
            (self.v().create_buffers)(self.this(), infos.as_mut_ptr(), infos.len() as i32, size, cbs)
        }
    }
    pub fn dispose_buffers(&self) -> i32 {
        unsafe { (self.v().dispose_buffers)(self.this()) }
    }
    pub fn future(&self, sel: i32, opt: *mut c_void) -> i32 {
        unsafe { (self.v().future)(self.this(), sel, opt) }
    }
    /// Puntero crudo para llamar outputReady desde el callback de audio.
    pub fn output_ready_fn(&self) -> (This, unsafe extern "system" fn(This) -> i32) {
        (self.this(), self.v().output_ready)
    }
}

impl Drop for AsioDriver {
    fn drop(&mut self) {
        unsafe { (self.v().release)(self.this()) };
    }
}

// ---------------------------------------------------------------------------
// Conversión de formatos de muestra <-> f32

pub unsafe fn read_samples(ty: i32, src: *const c_void, dst: &mut [f32]) {
    let n = dst.len();
    match ty {
        ST_FLOAT32_LSB => dst.copy_from_slice(std::slice::from_raw_parts(src as *const f32, n)),
        ST_FLOAT64_LSB => {
            let s = std::slice::from_raw_parts(src as *const f64, n);
            for (d, &x) in dst.iter_mut().zip(s) {
                *d = x as f32;
            }
        }
        ST_INT16_LSB => {
            let s = std::slice::from_raw_parts(src as *const i16, n);
            for (d, &x) in dst.iter_mut().zip(s) {
                *d = x as f32 / 32768.0;
            }
        }
        ST_INT24_LSB => {
            let s = std::slice::from_raw_parts(src as *const u8, n * 3);
            for (i, d) in dst.iter_mut().enumerate() {
                let b = &s[i * 3..i * 3 + 3];
                let v = ((b[0] as i32) << 8 | (b[1] as i32) << 16 | (b[2] as i32) << 24) >> 8;
                *d = v as f32 / 8_388_608.0;
            }
        }
        ST_INT32_LSB | ST_INT32_LSB16 | ST_INT32_LSB18 | ST_INT32_LSB20 | ST_INT32_LSB24 => {
            let scale = 1.0 / int32_full_scale(ty);
            let s = std::slice::from_raw_parts(src as *const i32, n);
            for (d, &x) in dst.iter_mut().zip(s) {
                *d = (x as f64 * scale) as f32;
            }
        }
        _ => dst.fill(0.0),
    }
}

pub unsafe fn write_samples(ty: i32, src: &[f32], dst: *mut c_void) {
    let n = src.len();
    match ty {
        ST_FLOAT32_LSB => std::slice::from_raw_parts_mut(dst as *mut f32, n).copy_from_slice(src),
        ST_FLOAT64_LSB => {
            let d = std::slice::from_raw_parts_mut(dst as *mut f64, n);
            for (o, &x) in d.iter_mut().zip(src) {
                *o = x as f64;
            }
        }
        ST_INT16_LSB => {
            let d = std::slice::from_raw_parts_mut(dst as *mut i16, n);
            for (o, &x) in d.iter_mut().zip(src) {
                *o = (x.clamp(-1.0, 1.0) * 32767.0) as i16;
            }
        }
        ST_INT24_LSB => {
            let d = std::slice::from_raw_parts_mut(dst as *mut u8, n * 3);
            for (i, &x) in src.iter().enumerate() {
                let v = (x.clamp(-1.0, 1.0) * 8_388_607.0) as i32;
                d[i * 3] = v as u8;
                d[i * 3 + 1] = (v >> 8) as u8;
                d[i * 3 + 2] = (v >> 16) as u8;
            }
        }
        ST_INT32_LSB | ST_INT32_LSB16 | ST_INT32_LSB18 | ST_INT32_LSB20 | ST_INT32_LSB24 => {
            let full = int32_full_scale(ty);
            let d = std::slice::from_raw_parts_mut(dst as *mut i32, n);
            for (o, &x) in d.iter_mut().zip(src) {
                *o = (x.clamp(-1.0, 1.0) as f64 * (full - 1.0)) as i32;
            }
        }
        _ => {}
    }
}

fn int32_full_scale(ty: i32) -> f64 {
    match ty {
        ST_INT32_LSB16 => 32768.0,
        ST_INT32_LSB18 => 131_072.0,
        ST_INT32_LSB20 => 524_288.0,
        ST_INT32_LSB24 => 8_388_608.0,
        _ => 2_147_483_648.0,
    }
}
