//! Dispositivos de audio de Windows: listar, buscar y cambiar la salida predeterminada.

use std::ffi::c_void;
use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Dev {
    pub id: String,
    pub name: String,
    pub channels: usize,
}

unsafe fn enumerator() -> Result<IMMDeviceEnumerator, String> {
    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| e.to_string())
}

unsafe fn dev_name(dev: &IMMDevice) -> Option<String> {
    let store = dev.OpenPropertyStore(STGM_READ).ok()?;
    let pv = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
    Some(pv.to_string())
}

unsafe fn dev_id(dev: &IMMDevice) -> Option<String> {
    let p = dev.GetId().ok()?;
    let s = p.to_string().ok();
    CoTaskMemFree(Some(p.0 as *const c_void));
    s
}

unsafe fn dev_channels(dev: &IMMDevice) -> usize {
    let Ok(client) = dev.Activate::<IAudioClient>(CLSCTX_ALL, None) else { return 2 };
    let Ok(mix) = client.GetMixFormat() else { return 2 };
    let n = (*mix).nChannels as usize;
    CoTaskMemFree(Some(mix as *const c_void));
    n
}

/// Lista los dispositivos activos. `render` = salidas; si no, entradas (micrófonos).
pub fn list(render: bool) -> Vec<Dev> {
    unsafe {
        let Ok(en) = enumerator() else { return vec![] };
        let flow = if render { eRender } else { eCapture };
        let Ok(col) = en.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) else { return vec![] };
        let mut v = vec![];
        for i in 0..col.GetCount().unwrap_or(0) {
            let Ok(d) = col.Item(i) else { continue };
            let (Some(id), Some(name)) = (dev_id(&d), dev_name(&d)) else { continue };
            v.push(Dev { id, name, channels: dev_channels(&d) });
        }
        v.sort_by_key(|d| d.name.to_lowercase());
        v
    }
}

/// Busca por nombre exacto o, si no, por nombre parcial (sin importar mayúsculas).
pub fn find(render: bool, needle: &str) -> Result<IMMDevice, String> {
    unsafe {
        let en = enumerator()?;
        let flow = if render { eRender } else { eCapture };
        let col = en.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE).map_err(|e| e.to_string())?;
        let want = needle.to_lowercase();
        let mut partial = None;
        for i in 0..col.GetCount().unwrap_or(0) {
            let Ok(d) = col.Item(i) else { continue };
            let Some(name) = dev_name(&d) else { continue };
            let name = name.to_lowercase();
            if name == want {
                return Ok(d);
            }
            if partial.is_none() && name.contains(&want) {
                partial = Some(d);
            }
        }
        partial.ok_or_else(|| "dispositivo no encontrado (¿desconectado?)".to_string())
    }
}

pub fn channels_of(render: bool, name: &str) -> Option<usize> {
    find(render, name).ok().map(|d| unsafe { dev_channels(&d) })
}

/// Nombre de la salida predeterminada de Windows.
pub fn default_render() -> Option<Dev> {
    unsafe {
        let en = enumerator().ok()?;
        let d = en.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        Some(Dev { id: dev_id(&d)?, name: dev_name(&d)?, channels: 0 })
    }
}

#[link(name = "ole32")]
extern "system" {
    #[link_name = "CoCreateInstance"]
    fn RawCoCreateInstance(
        clsid: *const GUID,
        outer: *mut c_void,
        ctx: u32,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> i32;
}

/// Cambia la salida predeterminada de Windows (todos los roles).
/// Usa IPolicyConfig, la misma interfaz que usan herramientas como EarTrumpet o SoundSwitch.
pub fn set_default_render(id: &str) -> Result<(), String> {
    const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    const IID_IPOLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
    unsafe {
        let mut p: *mut c_void = std::ptr::null_mut();
        let hr = RawCoCreateInstance(&CLSID_POLICY_CONFIG, std::ptr::null_mut(), 0x17, &IID_IPOLICY_CONFIG, &mut p);
        if hr < 0 || p.is_null() {
            return Err(crate::tr!(fmt "Couldn't change the Windows output ({hr:#x})", "No pude cambiar la salida de Windows ({hr:#x})"));
        }
        let vtbl = *(p as *const *const usize);
        let set: unsafe extern "system" fn(*mut c_void, PCWSTR, i32) -> i32 =
            std::mem::transmute(*vtbl.add(13));
        let release: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtbl.add(2));
        let wid: Vec<u16> = id.encode_utf16().chain([0]).collect();
        let mut res = Ok(());
        for role in 0..3 {
            let hr = set(p, PCWSTR(wid.as_ptr()), role);
            if hr < 0 {
                res = Err(crate::tr!(fmt "Couldn't change the Windows output ({hr:#x})", "No pude cambiar la salida de Windows ({hr:#x})"));
            }
        }
        release(p);
        res
    }
}
