//! Versiones nuevas: avisar y actualizar desde la ventana.
//!
//! - Buscar: `github.com/<repo>/releases/latest` redirige a `.../releases/tag/vX.Y.Z`, así que basta
//!   con leer el encabezado `Location` (sin API ni JSON).
//! - Actualizar: la app descarga el instalador con WinHTTP a %TEMP% (sin navegador, así Windows no lo
//!   marca como "bajado de internet" y no aparece SmartScreen) y lo abre en modo silencioso con
//!   `/ACTUALIZAR`, que al terminar vuelve a abrir la app (ver installer/simplematrix.iss).

use common::tr;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

const REPO: &str = "Buronn/simple-matrix";
const INSTALADOR: &str = "SimpleMatrix-Setup.exe";
/// Prefijo de los instaladores descargados en %TEMP% (se borran al abrir la app).
const PREFIJO_TEMP: &str = "SimpleMatrix-Actualizar-";

/// Link fijo al instalador de la última versión (ver CLAUDE.md, "Versiones y releases").
pub fn link_descarga() -> String {
    format!("https://github.com/{REPO}/releases/latest/download/{INSTALADOR}")
}

/// Busca en segundo plano. Llega `Ok(Some("1.2.0"))` solo si hay una versión más nueva que esta,
/// `Ok(None)` si esta es la última, y `Err` si no se pudo consultar (por ejemplo, sin internet).
pub fn buscar() -> Receiver<Result<Option<String>, String>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let nueva = ultima_version().map(|v| Some(v).filter(|v| es_mas_nueva(v, env!("CARGO_PKG_VERSION"))));
        let _ = tx.send(nueva);
    });
    rx
}

/// "1.2.0" -> (1, 2, 0). Acepta "v1.2.0".
fn numeros(v: &str) -> Option<(u32, u32, u32)> {
    let mut p = v.trim().trim_start_matches('v').split('.').map(|n| n.parse::<u32>().ok());
    Some((p.next()??, p.next()??, p.next().flatten().unwrap_or(0)))
}

pub fn es_mas_nueva(remota: &str, actual: &str) -> bool {
    match (numeros(remota), numeros(actual)) {
        (Some(r), Some(a)) => r > a,
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// WinHTTP

mod http {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Networking::WinHttp::*;

    struct Handle(*mut core::ffi::c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }
    // Los handles de WinHTTP se pueden usar desde cualquier hilo.
    unsafe impl Send for Handle {}

    fn ok(h: *mut core::ffi::c_void, que: &str) -> Result<Handle, String> {
        if h.is_null() {
            Err(format!("{que}: {}", windows::core::Error::from_win32()))
        } else {
            Ok(Handle(h))
        }
    }
    fn e(err: windows::core::Error) -> String {
        err.message()
    }

    /// Un pedido HTTPS ya respondido. El orden de los campos cierra primero el pedido.
    pub struct Respuesta {
        pedido: Handle,
        _conexion: Handle,
        _sesion: Handle,
    }

    /// `seguir`: seguir redirecciones (solo HTTPS -> HTTPS).
    pub fn pedir(verbo: &str, host: &str, ruta: &str, seguir: bool) -> Result<Respuesta, String> {
        unsafe {
            let sesion = ok(WinHttpOpen(w!("SimpleMatrix"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0), "WinHttpOpen")?;
            WinHttpSetTimeouts(sesion.0, 10_000, 10_000, 10_000, 30_000).map_err(e)?;
            let conexion = ok(WinHttpConnect(sesion.0, &HSTRING::from(host), INTERNET_DEFAULT_HTTPS_PORT, 0), "WinHttpConnect")?;
            let pedido = ok(
                WinHttpOpenRequest(conexion.0, &HSTRING::from(verbo), &HSTRING::from(ruta), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE),
                "WinHttpOpenRequest",
            )?;
            let politica = if seguir { WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP } else { WINHTTP_OPTION_REDIRECT_POLICY_NEVER };
            WinHttpSetOption(Some(pedido.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&politica.to_le_bytes())).map_err(e)?;
            WinHttpSendRequest(pedido.0, None, None, 0, 0, 0).map_err(e)?;
            WinHttpReceiveResponse(pedido.0, std::ptr::null_mut()).map_err(e)?;
            Ok(Respuesta { pedido, _conexion: conexion, _sesion: sesion })
        }
    }

    impl Respuesta {
        pub fn encabezado(&self, cual: u32) -> Option<String> {
            let mut buf = vec![0u16; 2048];
            let mut len = (buf.len() * 2) as u32;
            unsafe {
                WinHttpQueryHeaders(self.pedido.0, cual, PCWSTR::null(), Some(buf.as_mut_ptr() as *mut _), &mut len, std::ptr::null_mut()).ok()?;
            }
            Some(String::from_utf16_lossy(&buf[..len as usize / 2]))
        }
        pub fn estado(&self) -> u32 {
            self.encabezado(WINHTTP_QUERY_STATUS_CODE).and_then(|s| s.trim().parse().ok()).unwrap_or(0)
        }
        pub fn largo(&self) -> Option<u64> {
            self.encabezado(WINHTTP_QUERY_CONTENT_LENGTH).and_then(|s| s.trim().parse().ok())
        }
        pub fn location(&self) -> Option<String> {
            self.encabezado(WINHTTP_QUERY_LOCATION)
        }
        /// Lee el siguiente pedazo del cuerpo. Vacío = terminó.
        pub fn leer(&self, buf: &mut [u8]) -> Result<usize, String> {
            let mut n = 0u32;
            unsafe { WinHttpReadData(self.pedido.0, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut n).map_err(e)? };
            Ok(n as usize)
        }
    }
}

/// Versión del último release publicado, por ejemplo "1.2.0".
pub fn ultima_version() -> Result<String, String> {
    let r = http::pedir("HEAD", "github.com", &format!("/{REPO}/releases/latest"), false)?;
    let location = r.location().ok_or("sin redirección")?;
    version_de_location(&location).ok_or(format!("respuesta inesperada: {location}"))
}

/// ".../releases/tag/v1.2.0" -> "1.2.0".
fn version_de_location(location: &str) -> Option<String> {
    let tag = location.trim().rsplit_once("/tag/")?.1;
    numeros(tag)?;
    Some(tag.trim_start_matches('v').to_string())
}

// ---------------------------------------------------------------------------
// Actualizar

#[derive(Clone, PartialEq, Debug)]
pub enum Estado {
    Descargando { hecho: u64, total: Option<u64> },
    /// Esperando el permiso de Windows (UAC) para abrir el instalador.
    Abriendo,
    /// El instalador está corriendo: la app tiene que cerrarse para que la reemplace.
    Instalando,
    Error(String),
}

/// Descarga el instalador de `version` y lo abre. Corre en segundo plano.
pub fn actualizar(version: String) -> Arc<Mutex<Estado>> {
    let estado = Arc::new(Mutex::new(Estado::Descargando { hecho: 0, total: None }));
    let e = estado.clone();
    std::thread::spawn(move || {
        let poner = |s: Estado| *e.lock().unwrap() = s;
        let r = descargar(&version, |hecho, total| poner(Estado::Descargando { hecho, total })).and_then(|ruta| {
            poner(Estado::Abriendo);
            abrir_instalador(&ruta)
        });
        poner(match r {
            Ok(()) => Estado::Instalando,
            Err(m) => Estado::Error(m),
        });
    });
    estado
}

/// Descarga el instalador a %TEMP%. Devuelve la ruta.
pub fn descargar(version: &str, mut progreso: impl FnMut(u64, Option<u64>)) -> Result<PathBuf, String> {
    use std::io::Write;
    let ruta = format!("/{REPO}/releases/download/v{version}/{INSTALADOR}");
    let r = http::pedir("GET", "github.com", &ruta, true)
        .map_err(|e| tr!(fmt "Couldn't connect to GitHub ({e})", "No pude conectarme a GitHub ({e})"))?;
    match r.estado() {
        200 => {}
        404 => return Err(tr!(fmt "Installer for version {version} not found.", "No encontré el instalador de la versión {version}.")),
        n => return Err(tr!(fmt "GitHub replied {n}.", "GitHub respondió {n}.")),
    }
    let total = r.largo();
    let destino = std::env::temp_dir().join(format!("{PREFIJO_TEMP}{version}.exe"));
    let parcial = destino.with_extension("part");
    let no_guarde = |e: std::io::Error| tr!(fmt "Couldn't save the download: {e}", "No pude guardar la descarga: {e}");
    let mut f = std::fs::File::create(&parcial).map_err(no_guarde)?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut hecho = 0u64;
    let mut inicio = [0u8; 2];
    loop {
        let n = r.leer(&mut buf).map_err(|e| tr!(fmt "The download was interrupted ({e})", "Se cortó la descarga ({e})"))?;
        if n == 0 {
            break;
        }
        if hecho < 2 {
            for (i, b) in buf[..n].iter().take(2 - hecho as usize).enumerate() {
                inicio[hecho as usize + i] = *b;
            }
        }
        f.write_all(&buf[..n]).map_err(no_guarde)?;
        hecho += n as u64;
        progreso(hecho, total);
    }
    drop(f);
    // Comprobar que llegó completo y que es un programa de Windows ("MZ").
    if total.is_some_and(|t| t != hecho) || &inicio != b"MZ" || hecho < 100_000 {
        let _ = std::fs::remove_file(&parcial);
        return Err(tr!("The download is incomplete. Try again.", "La descarga llegó incompleta. Prueba de nuevo.").into());
    }
    let _ = std::fs::remove_file(&destino);
    std::fs::rename(&parcial, &destino).map_err(no_guarde)?;
    Ok(destino)
}

/// Abre el instalador (Windows pide permiso de administrador) en modo silencioso.
fn abrir_instalador(ruta: &std::path::Path) -> Result<(), String> {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let args = HSTRING::from("/SILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /ACTUALIZAR");
    let r = unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        ShellExecuteW(None, w!("open"), &HSTRING::from(ruta.as_os_str()), &args, PCWSTR::null(), SW_SHOWNORMAL)
    };
    if r.0 as usize > 32 {
        Ok(())
    } else {
        Err(tr!(
            "The installer didn't open. If Windows asked for permission, answer \"Yes\".",
            "No se abrió el instalador. Si Windows te pidió permiso, tienes que responder \"Sí\"."
        )
        .into())
    }
}

/// Borra instaladores descargados en actualizaciones anteriores.
pub fn limpiar_descargas() {
    let Ok(dir) = std::fs::read_dir(std::env::temp_dir()) else { return };
    for e in dir.flatten() {
        if e.file_name().to_string_lossy().starts_with(PREFIJO_TEMP) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compara_versiones() {
        assert!(es_mas_nueva("1.2.0", "1.1.0"));
        assert!(es_mas_nueva("v1.1.1", "1.1.0"));
        assert!(es_mas_nueva("2.0.0", "1.9.9"));
        assert!(es_mas_nueva("1.10.0", "1.9.0"));
        assert!(!es_mas_nueva("1.1.0", "1.1.0"));
        assert!(!es_mas_nueva("1.0.9", "1.1.0"));
        assert!(!es_mas_nueva("basura", "1.1.0"));
    }

    #[test]
    fn lee_la_version_de_la_redireccion() {
        let l = "https://github.com/Buronn/simple-matrix/releases/tag/v1.2.0";
        assert_eq!(version_de_location(l).as_deref(), Some("1.2.0"));
        assert_eq!(version_de_location("https://github.com/Buronn/simple-matrix/releases"), None);
    }

    /// Necesita internet: `cargo test --release -p simple-matrix-app -- --ignored`
    #[test]
    #[ignore]
    fn consulta_github() {
        let v = ultima_version().unwrap();
        println!("último release: {v}");
        assert!(numeros(&v).is_some());
    }

    /// Necesita internet. Descarga el instalador 1.2.0 (no lo abre).
    #[test]
    #[ignore]
    fn descarga_el_instalador() {
        let mut pasos = 0;
        let ruta = descargar("1.2.0", |_, total| {
            pasos += 1;
            assert!(total.is_some(), "GitHub informa el tamaño");
        })
        .unwrap();
        let largo = std::fs::metadata(&ruta).unwrap().len();
        println!("{} ({largo} bytes, {pasos} pedazos)", ruta.display());
        assert!(largo > 1_000_000);
        std::fs::remove_file(ruta).unwrap();
        assert!(descargar("0.0.1", |_, _| {}).is_err(), "una versión que no existe da error");
    }
}
