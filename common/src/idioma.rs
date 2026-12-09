//! Idioma de los textos: inglés (principal) o español.
//!
//! Se usa el idioma de Windows, salvo que el usuario elija otro en la ventana (se guarda en
//! `HKCU\Software\Simple Matrix`, valor `Idioma`: "en" o "es"). El driver lee lo mismo.

use std::sync::atomic::{AtomicU8, Ordering};
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
use winreg::RegKey;

const CLAVE: &str = r"Software\Simple Matrix";
const VALOR: &str = "Idioma";

/// 0 = sin leer, 1 = inglés, 2 = español.
static ACTUAL: AtomicU8 = AtomicU8::new(0);

/// ¿Windows está en español?
pub fn windows_es() -> bool {
    // LANG_SPANISH = 0x0A (el idioma principal son los 10 bits de abajo).
    unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() & 0x3ff == 0x0a }
}

/// Lo que eligió el usuario: Some(true) = español, Some(false) = inglés, None = el de Windows.
pub fn elegido() -> Option<bool> {
    let v: String = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(CLAVE, KEY_READ)
        .ok()?
        .get_value(VALOR)
        .ok()?;
    match v.as_str() {
        "es" => Some(true),
        "en" => Some(false),
        _ => None,
    }
}

/// ¿Mostrar los textos en español?
pub fn es() -> bool {
    match ACTUAL.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => {
            let es = elegido().unwrap_or_else(windows_es);
            ACTUAL.store(if es { 2 } else { 1 }, Ordering::Relaxed);
            es
        }
    }
}

/// Cambia el idioma (None = el de Windows) y lo guarda.
pub fn elegir(es: Option<bool>) {
    if let Ok((k, _)) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(CLAVE) {
        let _ = match es {
            Some(true) => k.set_value(VALOR, &"es"),
            Some(false) => k.set_value(VALOR, &"en"),
            None => k.delete_value(VALOR),
        };
    }
    ACTUAL.store(0, Ordering::Relaxed);
}

/// `tr!("Hello", "Hola")`: el texto en el idioma actual.
/// Con `{variables}` (como en `format!`) devuelve un `String`.
#[macro_export]
macro_rules! tr {
    ($en:literal, $es:literal) => {
        if $crate::idioma::es() { $es } else { $en }
    };
    (fmt $en:literal, $es:literal) => {
        if $crate::idioma::es() { format!($es) } else { format!($en) }
    };
}
