//! Aplicaciones que están usando el audio de Windows (Chrome, Spotify, etc.).
//! Se identifican por el nombre del ejecutable ("chrome.exe").

use std::collections::HashMap;
use windows::core::{Interface, PWSTR};
use windows::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    /// Ejecutable en minúsculas, por ejemplo "chrome.exe".
    pub exe: String,
    /// Nombre para mostrar, por ejemplo "Google Chrome".
    pub nombre: String,
    /// Ruta completa del ejecutable (para el ícono).
    pub ruta: String,
    /// Está sonando ahora mismo.
    pub sonando: bool,
}

/// Ruta del ejecutable de un proceso.
pub fn ruta_proceso(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(String::from_utf16_lossy(&buf[..n as usize]))
    }
}

fn exe_de(ruta: &str) -> String {
    ruta.rsplit(['\\', '/']).next().unwrap_or(ruta).to_lowercase()
}

/// Nombre bonito: la descripción del ejecutable ("Google Chrome") o su nombre ("Chrome").
pub fn nombre_bonito(ruta: &str) -> String {
    if let Some(d) = descripcion(ruta) {
        return d;
    }
    let exe = exe_de(ruta);
    let base = exe.strip_suffix(".exe").unwrap_or(&exe);
    let mut c = base.chars();
    match c.next() {
        Some(p) => p.to_uppercase().collect::<String>() + c.as_str(),
        None => exe.clone(),
    }
}

fn descripcion(ruta: &str) -> Option<String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Storage::FileSystem::*;
    unsafe {
        let p = HSTRING::from(ruta);
        let size = GetFileVersionInfoSizeW(&p, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&p, 0, size, data.as_mut_ptr() as *mut _).ok()?;
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        let q: Vec<u16> = "\\VarFileInfo\\Translation\0".encode_utf16().collect();
        let mut idiomas = vec![];
        if VerQueryValueW(data.as_ptr() as *const _, PCWSTR(q.as_ptr()), &mut ptr, &mut len).as_bool() && len >= 4 {
            let t = std::slice::from_raw_parts(ptr as *const u16, len as usize / 2);
            for par in t.chunks(2) {
                idiomas.push(format!("{:04x}{:04x}", par[0], par[1]));
            }
        }
        idiomas.extend(["040904b0".to_string(), "040904e4".to_string()]);
        for l in idiomas {
            let q: Vec<u16> = format!("\\StringFileInfo\\{l}\\FileDescription\0").encode_utf16().collect();
            if VerQueryValueW(data.as_ptr() as *const _, PCWSTR(q.as_ptr()), &mut ptr, &mut len).as_bool() && len > 1 {
                // Algunos ejecutables (Spotify) informan un largo mayor: cortar en el primer \0.
                let t = std::slice::from_raw_parts(ptr as *const u16, len as usize);
                let fin = t.iter().position(|&c| c == 0).unwrap_or(t.len());
                let s = String::from_utf16_lossy(&t[..fin]);
                let s = s.trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    }
}

/// Procesos que tienen una sesión de audio en alguna salida de Windows: (pid, sonando).
pub fn sesiones() -> Vec<(u32, bool)> {
    let mut v = vec![];
    unsafe {
        let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else {
            return v;
        };
        let Ok(col) = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else { return v };
        for i in 0..col.GetCount().unwrap_or(0) {
            let Ok(d) = col.Item(i) else { continue };
            let Ok(mgr) = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
            let Ok(ses) = mgr.GetSessionEnumerator() else { continue };
            for k in 0..ses.GetCount().unwrap_or(0) {
                let Ok(s) = ses.GetSession(k) else { continue };
                let Ok(s2) = s.cast::<IAudioSessionControl2>() else { continue };
                if s2.IsSystemSoundsSession() == windows::Win32::Foundation::S_OK {
                    continue;
                }
                let Ok(pid) = s2.GetProcessId() else { continue };
                if pid == 0 {
                    continue;
                }
                let activa = s.GetState().map(|st| st == AudioSessionStateActive).unwrap_or(false);
                v.push((pid, activa));
            }
        }
    }
    v
}

/// Aplicaciones con sesiones de audio, ordenadas: primero las que están sonando.
pub fn lista() -> Vec<App> {
    let yo = std::process::id();
    let mut por_exe: HashMap<String, App> = HashMap::new();
    for (pid, sonando) in sesiones() {
        if pid == yo {
            continue;
        }
        let Some(ruta) = ruta_proceso(pid) else { continue };
        let exe = exe_de(&ruta);
        if exe == "simplematrix.exe" {
            continue;
        }
        por_exe
            .entry(exe.clone())
            .and_modify(|a| a.sonando |= sonando)
            .or_insert_with(|| App { nombre: nombre_bonito(&ruta), exe, ruta, sonando });
    }
    let mut v: Vec<App> = por_exe.into_values().collect();
    v.sort_by(|a, b| b.sonando.cmp(&a.sonando).then(a.nombre.to_lowercase().cmp(&b.nombre.to_lowercase())));
    v
}

/// Todos los procesos: pid -> (pid del padre, exe en minúsculas).
fn procesos() -> HashMap<u32, (u32, String)> {
    let mut m = HashMap::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return m };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                m.insert(e.th32ProcessID, (e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..n]).to_lowercase()));
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    m
}

/// El proceso "raíz" de una aplicación (Chrome abre muchos procesos; el audio sale de
/// uno hijo). Se elige la raíz cuyo árbol tiene una sesión de audio, si la hay.
pub fn pid_raiz(exe: &str) -> Option<u32> {
    let exe = exe.to_lowercase();
    let ps = procesos();
    let es = |pid: u32| ps.get(&pid).is_some_and(|p| p.1 == exe);
    let raiz_de = |mut pid: u32| {
        for _ in 0..64 {
            let Some(&(padre, _)) = ps.get(&pid) else { break };
            if padre == pid || !es(padre) {
                break;
            }
            pid = padre;
        }
        pid
    };
    // Raíz de un proceso de esa aplicación que tenga audio (sonando primero).
    let mut ses = sesiones();
    ses.sort_by_key(|s| !s.1);
    for (pid, _) in ses {
        if es(pid) {
            return Some(raiz_de(pid));
        }
    }
    let mut raices: Vec<u32> = ps.keys().copied().filter(|&p| es(p)).map(raiz_de).collect();
    raices.sort();
    raices.first().copied()
}

pub fn vivo(pid: u32) -> bool {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code).is_ok();
        let _ = CloseHandle(h);
        ok && code == STILL_ACTIVE.0 as u32
    }
}
