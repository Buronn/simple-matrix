//! Aviso de versión nueva: pregunta a GitHub cuál es el último release.
//!
//! Sin API ni JSON: `github.com/<repo>/releases/latest` redirige a `.../releases/tag/vX.Y.Z`,
//! así que basta con leer el encabezado `Location` (sin seguir la redirección).

use std::sync::mpsc::{channel, Receiver};

const REPO: &str = "Buronn/simple-matrix";

/// Link fijo al instalador de la última versión (ver CLAUDE.md, "Versiones y releases").
pub fn link_descarga() -> String {
    format!("https://github.com/{REPO}/releases/latest/download/SimpleMatrix-Setup.exe")
}

/// Busca en segundo plano. Llega `Some("1.2.0")` solo si hay una versión más nueva que esta.
pub fn buscar() -> Receiver<Option<String>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let nueva = ultima_version().ok().filter(|v| es_mas_nueva(v, env!("CARGO_PKG_VERSION")));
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

/// Versión del último release publicado, por ejemplo "1.2.0".
pub fn ultima_version() -> Result<String, String> {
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
    let ok = |h: *mut core::ffi::c_void, que: &str| if h.is_null() { Err(format!("{que}: {}", windows::core::Error::from_win32())) } else { Ok(Handle(h)) };

    unsafe {
        let sesion = ok(WinHttpOpen(w!("SimpleMatrix"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0), "WinHttpOpen")?;
        WinHttpSetTimeouts(sesion.0, 5000, 5000, 5000, 5000).map_err(|e| e.to_string())?;
        let conexion = ok(WinHttpConnect(sesion.0, w!("github.com"), INTERNET_DEFAULT_HTTPS_PORT, 0), "WinHttpConnect")?;
        let ruta = HSTRING::from(format!("/{REPO}/releases/latest"));
        let pedido = ok(
            WinHttpOpenRequest(conexion.0, w!("HEAD"), &ruta, PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE),
            "WinHttpOpenRequest",
        )?;
        let nunca = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_le_bytes();
        WinHttpSetOption(Some(pedido.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&nunca)).map_err(|e| e.to_string())?;
        WinHttpSendRequest(pedido.0, None, None, 0, 0, 0).map_err(|e| e.to_string())?;
        WinHttpReceiveResponse(pedido.0, std::ptr::null_mut()).map_err(|e| e.to_string())?;

        let mut buf = vec![0u16; 1024];
        let mut len = (buf.len() * 2) as u32;
        WinHttpQueryHeaders(pedido.0, WINHTTP_QUERY_LOCATION, PCWSTR::null(), Some(buf.as_mut_ptr() as *mut _), &mut len, std::ptr::null_mut())
            .map_err(|e| format!("sin redirección: {e}"))?;
        let location = String::from_utf16_lossy(&buf[..len as usize / 2]);
        version_de_location(&location).ok_or(format!("respuesta inesperada: {location}"))
    }
}

/// ".../releases/tag/v1.2.0" -> "1.2.0".
fn version_de_location(location: &str) -> Option<String> {
    let tag = location.trim().rsplit_once("/tag/")?.1;
    numeros(tag)?;
    Some(tag.trim_start_matches('v').to_string())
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
}
