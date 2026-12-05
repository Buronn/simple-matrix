//! Simple Matrix: driver ASIO que envuelve la interfaz real y agrega
//! dispositivos de Windows (micrófonos, audio del sistema, cables virtuales).

mod driver;
mod log;
mod ring;
mod wasapi;

use common::CLSID;
use std::ffi::c_void;
use std::path::PathBuf;
use windows::core::GUID;

pub const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
const IID_ICLASSFACTORY: GUID = GUID::from_u128(0x00000001_0000_0000_c000_000000000046);

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_POINTER: i32 = 0x80004003u32 as i32;
const E_NOINTERFACE: i32 = 0x80004002u32 as i32;
const CLASS_E_NOAGGREGATION: i32 = 0x80040110u32 as i32;
const CLASS_E_CLASSNOTAVAILABLE: i32 = 0x80040111u32 as i32;

/// Carpeta donde está esta DLL (ahí también está SimpleMatrix.exe).
pub fn dll_dir() -> Option<PathBuf> {
    use windows::Win32::System::LibraryLoader::*;
    unsafe {
        let mut h = Default::default();
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            windows::core::PCWSTR(dll_dir as *const u16),
            &mut h,
        )
        .ok()?;
        let mut buf = [0u16; 1024];
        let n = GetModuleFileNameW(h, &mut buf) as usize;
        let p = PathBuf::from(String::from_utf16_lossy(&buf[..n]));
        p.parent().map(|d| d.to_path_buf())
    }
}

#[repr(C)]
struct ClassFactoryVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    create_instance:
        unsafe extern "system" fn(*mut c_void, *mut c_void, *const GUID, *mut *mut c_void) -> i32,
    lock_server: unsafe extern "system" fn(*mut c_void, i32) -> i32,
}

#[repr(C)]
struct ClassFactory {
    vtbl: &'static ClassFactoryVtbl,
}

static FACTORY_VTBL: ClassFactoryVtbl = ClassFactoryVtbl {
    query_interface: cf_query_interface,
    add_ref: cf_add_ref,
    release: cf_release,
    create_instance: cf_create_instance,
    lock_server: cf_lock_server,
};
static FACTORY: ClassFactory = ClassFactory { vtbl: &FACTORY_VTBL };

fn factory_ptr() -> *mut c_void {
    &FACTORY as *const ClassFactory as *mut c_void
}

unsafe extern "system" fn cf_query_interface(_: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    if *iid == IID_IUNKNOWN || *iid == IID_ICLASSFACTORY {
        *out = factory_ptr();
        S_OK
    } else {
        *out = std::ptr::null_mut();
        E_NOINTERFACE
    }
}
unsafe extern "system" fn cf_add_ref(_: *mut c_void) -> u32 {
    1
}
unsafe extern "system" fn cf_release(_: *mut c_void) -> u32 {
    1
}
unsafe extern "system" fn cf_create_instance(
    _: *mut c_void,
    outer: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    *out = std::ptr::null_mut();
    if !outer.is_null() {
        return CLASS_E_NOAGGREGATION;
    }
    let obj = driver::Driver::create();
    let vtbl = &**(obj as *mut *const common::asio::IAsioVtbl);
    let hr = (vtbl.query_interface)(obj, iid, out);
    (vtbl.release)(obj);
    hr
}
unsafe extern "system" fn cf_lock_server(_: *mut c_void, _: i32) -> i32 {
    S_OK
}

#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(clsid: *const GUID, iid: *const GUID, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    *out = std::ptr::null_mut();
    if *clsid != CLSID {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    cf_query_interface(factory_ptr(), iid, out)
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> i32 {
    // Mantener la DLL cargada: es más seguro con hilos de audio.
    S_FALSE
}
