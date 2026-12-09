//! Diálogos de Windows para guardar y abrir archivos de configuración.

use std::path::PathBuf;
use windows::core::{w, PWSTR};
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

fn dialogo(guardar: bool, nombre: &str) -> Option<PathBuf> {
    let filtro: Vec<u16> = common::tr!(
        "Simple Matrix settings (*.toml)\0*.toml\0All files\0*.*\0\0",
        "Configuración de Simple Matrix (*.toml)\0*.toml\0Todos los archivos\0*.*\0\0"
    )
    .encode_utf16()
    .collect();
    let mut buf = vec![0u16; 1024];
    for (i, c) in nombre.encode_utf16().take(buf.len() - 1).enumerate() {
        buf[i] = c;
    }
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: unsafe { GetForegroundWindow() },
        lpstrFilter: windows::core::PCWSTR(filtro.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrDefExt: w!("toml"),
        Flags: OFN_EXPLORER
            | OFN_NOCHANGEDIR
            | OFN_PATHMUSTEXIST
            | if guardar { OFN_OVERWRITEPROMPT } else { OFN_FILEMUSTEXIST },
        ..Default::default()
    };
    let ok = unsafe { if guardar { GetSaveFileNameW(&mut ofn) } else { GetOpenFileNameW(&mut ofn) } };
    if !ok.as_bool() {
        return None;
    }
    let fin = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..fin])))
}

pub fn elegir_destino(nombre: &str) -> Option<PathBuf> {
    dialogo(true, nombre)
}

pub fn elegir_origen() -> Option<PathBuf> {
    dialogo(false, "")
}
