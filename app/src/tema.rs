//! Aspecto de la ventana: colores (oscuro y claro), fuentes de Windows y fondo translúcido.

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Visuals};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
use winreg::RegKey;

/// El fondo de la ventana deja ver lo de atrás (desenfocado). Si Windows no lo permite, va sólido.
static TRANSLUCIDA: AtomicBool = AtomicBool::new(false);

/// Colores de un tema.
#[derive(Clone, Copy)]
pub struct Paleta {
    pub fondo: Color32,
    pub panel: Color32,
    pub fila: Color32,
    pub borde: Color32,
    pub texto: Color32,
    pub tenue: Color32,
    pub pista: Color32,
    pub perilla: Color32,
    pub acento: Color32,
    pub acento_suave: Color32,
    pub acento_texto: Color32,
    pub ok: Color32,
    pub ok_fondo: Color32,
    pub aviso: Color32,
    pub aviso_fondo: Color32,
    pub peligro: Color32,
    pub mute: Color32,
    pub verde: Color32,
    pub amarillo: Color32,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn alfa(c: Color32, a: u8) -> Color32 {
    if TRANSLUCIDA.load(Ordering::Relaxed) {
        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
    } else {
        c
    }
}

pub fn paleta(oscuro: bool) -> Paleta {
    if oscuro {
        Paleta {
            fondo: alfa(rgb(15, 17, 21), 218),
            panel: alfa(rgb(23, 26, 32), 238),
            fila: alfa(rgb(30, 34, 42), 248),
            borde: rgb(46, 52, 63),
            texto: rgb(233, 236, 241),
            tenue: rgb(155, 163, 176),
            pista: rgb(14, 16, 20),
            perilla: rgb(242, 244, 247),
            acento: rgb(59, 130, 246),
            acento_suave: rgb(30, 45, 74),
            acento_texto: rgb(138, 184, 255),
            ok: rgb(74, 222, 128),
            ok_fondo: rgb(21, 41, 29),
            aviso: rgb(240, 190, 70),
            aviso_fondo: rgb(58, 46, 16),
            peligro: rgb(248, 113, 113),
            mute: rgb(220, 38, 38),
            verde: rgb(34, 197, 94),
            amarillo: rgb(234, 179, 8),
        }
    } else {
        Paleta {
            fondo: alfa(rgb(241, 243, 246), 220),
            panel: alfa(rgb(255, 255, 255), 242),
            fila: alfa(rgb(247, 248, 250), 250),
            borde: rgb(222, 226, 233),
            texto: rgb(21, 24, 30),
            tenue: rgb(89, 97, 112),
            pista: rgb(226, 230, 237),
            perilla: rgb(21, 24, 30),
            acento: rgb(37, 99, 235),
            acento_suave: rgb(227, 236, 253),
            acento_texto: rgb(29, 78, 216),
            ok: rgb(21, 128, 61),
            ok_fondo: rgb(220, 243, 228),
            aviso: rgb(146, 96, 0),
            aviso_fondo: rgb(254, 243, 199),
            peligro: rgb(192, 38, 38),
            mute: rgb(220, 38, 38),
            verde: rgb(34, 165, 90),
            amarillo: rgb(234, 179, 8),
        }
    }
}

/// La paleta del tema que se está dibujando.
pub fn de(ui: &egui::Ui) -> Paleta {
    paleta(ui.visuals().dark_mode)
}

fn visuales(oscuro: bool) -> Visuals {
    let p = paleta(oscuro);
    let mut v = if oscuro { Visuals::dark() } else { Visuals::light() };
    let r = CornerRadius::same(8);
    v.panel_fill = p.fondo;
    v.window_fill = paleta_solida(oscuro).panel;
    v.window_stroke = Stroke::new(1.0_f32, p.borde);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    v.extreme_bg_color = p.pista;
    v.faint_bg_color = p.fila;
    v.override_text_color = Some(p.texto);
    v.hyperlink_color = p.acento_texto;
    v.selection.bg_fill = p.acento_suave;
    v.selection.stroke = Stroke::new(1.0_f32, p.acento_texto);
    for (w, fondo) in [
        (&mut v.widgets.noninteractive, Color32::TRANSPARENT),
        (&mut v.widgets.inactive, p.fila),
        (&mut v.widgets.hovered, if oscuro { rgb(40, 45, 55) } else { rgb(236, 239, 243) }),
        (&mut v.widgets.active, if oscuro { rgb(48, 54, 66) } else { rgb(226, 230, 237) }),
        (&mut v.widgets.open, p.fila),
    ] {
        w.corner_radius = r;
        w.bg_fill = fondo;
        w.weak_bg_fill = fondo;
        w.fg_stroke.color = p.texto;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.borde);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.borde);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, if oscuro { rgb(70, 78, 92) } else { rgb(196, 202, 212) });
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.acento);
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, p.acento);
    v.widgets.noninteractive.fg_stroke.color = p.texto;
    v
}

/// La paleta sin transparencia (para menús y ventanas flotantes, que van encima del contenido).
fn paleta_solida(oscuro: bool) -> Paleta {
    let antes = TRANSLUCIDA.swap(false, Ordering::Relaxed);
    let p = paleta(oscuro);
    TRANSLUCIDA.store(antes, Ordering::Relaxed);
    p
}

/// Colores, espacios y fuentes. Se vuelve a llamar si cambia la transparencia.
pub fn aplicar(ctx: &egui::Context) {
    ctx.set_visuals_of(egui::Theme::Dark, visuales(true));
    ctx.set_visuals_of(egui::Theme::Light, visuales(false));
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.menu_margin = egui::Margin::same(8);
        // Pocos tamaños de letra: cada tamaño ocupa su propio espacio en memoria.
        use egui::{FontId, TextStyle};
        s.text_styles = [
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Body, FontId::proportional(13.5)),
            (TextStyle::Button, FontId::proportional(13.5)),
            (TextStyle::Heading, FontId::proportional(17.0)),
            (TextStyle::Monospace, FontId::monospace(12.0)),
        ]
        .into();
    });
    ctx.set_theme(preferencia());
}

pub fn fuentes(ctx: &egui::Context) {
    let mut f = FontDefinitions::default();
    let leer = |n: &str| std::fs::read(std::path::Path::new(r"C:\Windows\Fonts").join(n)).ok();
    let mut prop = vec![];
    // Segoe UI: la letra de Windows. Segoe UI Symbol: flechas, círculos, etc. (con la fuente de
    // egui se veían como cuadrados).
    for (nombre, archivo) in [("segoe", "segoeui.ttf"), ("simbolos", "seguisym.ttf")] {
        if let Some(b) = leer(archivo) {
            f.font_data.insert(nombre.into(), Arc::new(FontData::from_owned(b)));
            prop.push(nombre.to_string());
        }
    }
    let lista = f.families.entry(FontFamily::Proportional).or_default();
    for (i, n) in prop.iter().enumerate() {
        lista.insert(i, n.clone());
    }
    let mut fuerte = vec![];
    if let Some(b) = leer("seguisb.ttf") {
        f.font_data.insert("segoe-semibold".into(), Arc::new(FontData::from_owned(b)));
        fuerte.push("segoe-semibold".to_string());
    }
    fuerte.extend(f.families[&FontFamily::Proportional].iter().cloned());
    f.families.insert(FontFamily::Name("fuerte".into()), fuerte);
    ctx.set_fonts(f);
}

/// Texto en semibold (títulos, nombres).
pub fn fuerte(size: f32) -> egui::FontId {
    egui::FontId::new(size, FontFamily::Name("fuerte".into()))
}

// ---- Tema elegido (en el registro, como las otras opciones de este PC)

const CLAVE: &str = r"Software\Simple Matrix";

/// None = el de Windows, Some(true) = oscuro, Some(false) = claro.
pub fn elegido() -> Option<bool> {
    let v: String = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(CLAVE, KEY_READ).ok()?.get_value("Tema").ok()?;
    match v.as_str() {
        "oscuro" => Some(true),
        "claro" => Some(false),
        _ => None,
    }
}

pub fn elegir(ctx: &egui::Context, t: Option<bool>) {
    if let Ok((k, _)) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(CLAVE) {
        let _ = match t {
            Some(true) => k.set_value("Tema", &"oscuro"),
            Some(false) => k.set_value("Tema", &"claro"),
            None => k.delete_value("Tema"),
        };
    }
    ctx.set_theme(preferencia());
}

fn preferencia() -> egui::ThemePreference {
    match elegido() {
        Some(true) => egui::ThemePreference::Dark,
        Some(false) => egui::ThemePreference::Light,
        None => egui::ThemePreference::System,
    }
}

// ---- Fondo translúcido

fn build_windows() -> u32 {
    RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .and_then(|k| k.get_value::<String, _>("CurrentBuild"))
        .ok()
        .and_then(|b| b.parse().ok())
        .unwrap_or(0)
}

/// Pide a Windows el fondo desenfocado detrás de la ventana: acrílico en Windows 11 (22H2+),
/// desenfoque simple en Windows 10. Devuelve false si no se pudo (queda sólido).
pub fn fondo_translucido(h: windows::Win32::Foundation::HWND) -> bool {
    use windows::Win32::Graphics::Dwm::*;
    let ok = unsafe {
        if build_windows() >= 22621 {
            let tipo = DWMSBT_TRANSIENTWINDOW;
            DwmSetWindowAttribute(h, DWMWA_SYSTEMBACKDROP_TYPE, &tipo as *const _ as _, std::mem::size_of_val(&tipo) as u32).is_ok()
        } else {
            desenfoque_win10(h)
        }
    };
    TRANSLUCIDA.store(ok, Ordering::Relaxed);
    ok
}

/// `SetWindowCompositionAttribute` con `ACCENT_ENABLE_BLURBEHIND` (Windows 10: no está en los
/// encabezados del SDK, se busca en user32.dll).
unsafe fn desenfoque_win10(h: windows::Win32::Foundation::HWND) -> bool {
    use windows::core::s;
    use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    #[repr(C)]
    struct Accent {
        estado: u32,
        flags: u32,
        color: u32,
        animacion: u32,
    }
    #[repr(C)]
    struct Datos {
        atributo: u32,
        datos: *mut Accent,
        tamano: usize,
    }
    let Ok(user32) = GetModuleHandleA(s!("user32.dll")) else { return false };
    let Some(f) = GetProcAddress(user32, s!("SetWindowCompositionAttribute")) else { return false };
    let f: unsafe extern "system" fn(windows::Win32::Foundation::HWND, *mut Datos) -> i32 = std::mem::transmute(f);
    // 3 = ACCENT_ENABLE_BLURBEHIND, 19 = WCA_ACCENT_POLICY.
    let mut a = Accent { estado: 3, flags: 0, color: 0, animacion: 0 };
    let mut d = Datos { atributo: 19, datos: &mut a, tamano: std::mem::size_of::<Accent>() };
    f(h, &mut d) != 0
}
