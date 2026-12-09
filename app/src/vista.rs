//! Partes de la ventana: las filas de entradas y salidas, el control de volumen (con el medidor
//! de fondo) y los íconos de cada fila.

use crate::tema::{self, Paleta};
use crate::{nombre_app, nombre_canales, texto_ruta, Iconos, Listas, Medidor};
use common::config::{Fila, Tipo};
use common::devices::Dev;
use common::tr;
use eframe::egui::{self, pos2, vec2, Align, Color32, Layout, Margin, Pos2, Rect, RichText, Sense, Stroke};

const DB_MIN: f32 = -60.0;
const DB_MAX: f32 = 12.0;

/// Posición (0 a 1) de un valor en dB en la barra de volumen.
fn pos_db(db: f32) -> f32 {
    ((db - DB_MIN) / (DB_MAX - DB_MIN)).clamp(0.0, 1.0)
}

fn a_db(v: f32) -> f32 {
    20.0 * v.max(1e-6).log10()
}

// ---------------------------------------------------------------------------
// Íconos dibujados (la fuente no tiene íconos)

fn arco(c: Pos2, r: f32, desde: f32, hasta: f32) -> Vec<Pos2> {
    (0..=12).map(|i| {
        let a = desde + (hasta - desde) * i as f32 / 12.0;
        c + vec2(a.cos(), a.sin()) * r
    })
    .collect()
}

#[derive(Clone, Copy, PartialEq)]
pub enum Glifo {
    Interfaz,
    Mic,
    Pantalla,
    Parlante,
    Nota,
    Nada,
}

/// Dibuja un glifo de líneas dentro de `r`.
pub fn glifo(p: &egui::Painter, r: Rect, g: Glifo, col: Color32) {
    let s = Stroke::new(1.7_f32, col);
    let c = r.center();
    let u = r.width() / 16.0;
    let pt = |x: f32, y: f32| c + vec2(x * u, y * u);
    match g {
        Glifo::Interfaz => {
            p.rect_stroke(Rect::from_center_size(c, vec2(15.0 * u, 9.0 * u)), 2.0, s, egui::StrokeKind::Middle);
            p.circle_stroke(pt(-3.2, 0.0), 1.8 * u, s);
            p.circle_stroke(pt(3.2, 0.0), 1.8 * u, s);
        }
        Glifo::Mic => {
            p.rect_stroke(Rect::from_center_size(pt(0.0, -2.2), vec2(5.0 * u, 9.0 * u)), 2.5 * u, s, egui::StrokeKind::Middle);
            p.add(egui::Shape::line(arco(pt(0.0, -1.0), 5.0 * u, 0.0, std::f32::consts::PI), s));
            p.line_segment([pt(0.0, 4.0), pt(0.0, 6.5)], s);
        }
        Glifo::Pantalla => {
            p.rect_stroke(Rect::from_center_size(pt(0.0, -1.5), vec2(14.0 * u, 9.0 * u)), 1.5, s, egui::StrokeKind::Middle);
            p.line_segment([pt(-3.5, 6.0), pt(3.5, 6.0)], s);
            p.line_segment([pt(0.0, 3.0), pt(0.0, 6.0)], s);
        }
        Glifo::Parlante => {
            let cuerpo = vec![pt(-6.0, -2.5), pt(-3.0, -2.5), pt(1.0, -6.0), pt(1.0, 6.0), pt(-3.0, 2.5), pt(-6.0, 2.5), pt(-6.0, -2.5)];
            p.add(egui::Shape::line(cuerpo, s));
            p.add(egui::Shape::line(arco(pt(1.5, 0.0), 3.0 * u, -0.9, 0.9), s));
            p.add(egui::Shape::line(arco(pt(1.5, 0.0), 6.0 * u, -0.9, 0.9), s));
        }
        Glifo::Nota => {
            p.circle_stroke(pt(-3.0, 4.0), 2.2 * u, s);
            p.line_segment([pt(-0.8, 4.0), pt(-0.8, -6.0)], s);
            p.line_segment([pt(-0.8, -6.0), pt(5.0, -4.0)], s);
        }
        Glifo::Nada => {
            p.line_segment([pt(-4.0, 0.0), pt(4.0, 0.0)], s);
        }
    }
}

/// Cuadrado de color con el glifo del origen de la fila (o el ícono de la aplicación).
fn icono_fila(ui: &mut egui::Ui, f: &Fila, entrada: bool, iconos: &Iconos) {
    let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
    if f.tipo == Tipo::App {
        if let Some(t) = iconos.get(&f.dispositivo).and_then(|t| t.as_ref()) {
            egui::Image::new(t).paint_at(ui, r.shrink(3.0));
            return;
        }
    }
    let (fondo, g) = match f.tipo {
        Tipo::Interfaz => (Color32::from_rgb(59, 111, 216), Glifo::Interfaz),
        Tipo::Dispositivo if entrada => (Color32::from_rgb(124, 92, 224), Glifo::Mic),
        Tipo::Dispositivo => (Color32::from_rgb(13, 148, 136), Glifo::Parlante),
        Tipo::Windows => (Color32::from_rgb(217, 119, 6), Glifo::Pantalla),
        Tipo::App => (Color32::from_rgb(29, 185, 84), Glifo::Nota),
        Tipo::Nada => (Color32::from_gray(110), Glifo::Nada),
    };
    ui.painter().rect_filled(r, 8.0, fondo);
    glifo(ui.painter(), r.shrink(8.0), g, Color32::WHITE);
}

// ---------------------------------------------------------------------------
// Volumen + medidor

/// Barra de volumen: el fondo de color es el nivel que suena, la rayita es el volumen.
/// Arrastrar o hacer clic cambia el volumen; doble clic vuelve a 0 dB.
fn fader(ui: &mut egui::Ui, vol: &mut f32, m: &[Medidor], ancho: f32, mute: bool, p: &Paleta) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ancho, 26.0), Sense::click_and_drag());
    let util = rect.shrink2(vec2(5.0, 0.0));
    if resp.double_clicked() {
        *vol = 0.0;
    } else if resp.dragged() || resp.clicked() {
        if let Some(pt) = resp.interact_pointer_pos() {
            let v = DB_MIN + ((pt.x - util.left()) / util.width()).clamp(0.0, 1.0) * (DB_MAX - DB_MIN);
            // Pasos de 0.5 dB, y 0 dB "pega" para encontrarlo fácil.
            let v = (v * 2.0).round() / 2.0;
            *vol = if v.abs() < 1.0 { 0.0 } else { v };
        }
    }
    let nivel = m.iter().map(|x| x.nivel).fold(0.0, f32::max);
    let pico = m.iter().map(|x| x.pico).fold(0.0, f32::max);
    let color = |v: f32| match a_db(v) {
        d if d > -1.0 => p.mute,
        d if d > -12.0 => p.amarillo,
        _ => p.verde,
    };
    let pi = ui.painter();
    pi.rect_filled(rect, 7.0, p.pista);
    if nivel > 1e-4 {
        let mut r = rect;
        r.set_right(util.left() + util.width() * pos_db(a_db(nivel)));
        let c = color(nivel);
        pi.rect_filled(r, 7.0, Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 120));
    }
    if pico > 1e-4 {
        let x = util.left() + util.width() * pos_db(a_db(pico));
        pi.line_segment([pos2(x, rect.top() + 3.0), pos2(x, rect.bottom() - 3.0)], Stroke::new(1.5_f32, color(pico)));
    }
    // Marca de 0 dB.
    let x0 = util.left() + util.width() * pos_db(0.0);
    pi.line_segment([pos2(x0, rect.bottom() - 5.0), pos2(x0, rect.bottom() - 2.0)], Stroke::new(1.0_f32, p.tenue));
    let x = util.left() + util.width() * pos_db(*vol);
    let perilla = Rect::from_center_size(pos2(x, rect.center().y), vec2(4.0, rect.height() - 8.0));
    pi.rect_filled(perilla.expand(2.0), 3.0, p.pista);
    pi.rect_filled(perilla, 2.0, if mute { p.tenue } else { p.perilla });
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    let v = *vol;
    resp.on_hover_text(tr!(
        fmt "Volume {v:+.1} dB. Drag to change it, double-click for 0 dB.\nThe colored background is the level playing now.",
        "Volumen {v:+.1} dB. Arrastra para cambiarlo, doble clic para 0 dB.\nEl fondo de color es el nivel que suena ahora."
    ));
}

/// "0.0 dB", o "MÁX" en rojo si llegó al máximo (clic para borrar la marca).
fn etiqueta_db(ui: &mut egui::Ui, vol: f32, m: &mut [Medidor], p: &Paleta) {
    let saturo = m.iter().any(|x| x.saturo);
    let (txt, col) = if saturo { (tr!("MAX", "MÁX").to_string(), p.mute) } else { (format!("{vol:.1} dB"), p.tenue) };
    let r = ui.add_sized(
        vec2(52.0, 26.0),
        egui::Label::new(RichText::new(txt).color(col).size(12.0)).sense(if saturo { Sense::click() } else { Sense::hover() }),
    );
    if saturo
        && r.on_hover_text(tr!(
            "It hit the maximum and may distort: lower the volume.\nClick to clear.",
            "Llegó al máximo y puede distorsionar: baja el volumen.\nHaz clic para borrar la marca."
        ))
        .clicked()
    {
        m.iter_mut().for_each(|x| x.saturo = false);
    }
}

fn boton_mute(ui: &mut egui::Ui, mute: &mut bool, p: &Paleta) {
    let mut b = egui::Button::new(RichText::new("M").font(tema::fuerte(13.5)).color(if *mute { Color32::WHITE } else { p.tenue }))
        .min_size(vec2(32.0, 30.0));
    if *mute {
        b = b.fill(p.mute).stroke(Stroke::new(1.0_f32, p.mute));
    }
    let t = if *mute { tr!("Muted: click to unmute", "Silenciado: clic para activar") } else { tr!("Mute", "Silenciar") };
    if ui.add(b).on_hover_text(t).clicked() {
        *mute = !*mute;
    }
}

/// Botón de tres puntos.
fn boton_mas(ui: &mut egui::Ui, abierto: bool, p: &Paleta) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(26.0, 30.0), Sense::click());
    if resp.hovered() || abierto {
        ui.painter().rect_filled(r, 6.0, if abierto { p.acento_suave } else { ui.visuals().widgets.hovered.bg_fill });
    }
    let col = if abierto { p.acento_texto } else { p.tenue };
    for dy in [-5.0, 0.0, 5.0] {
        ui.painter().circle_filled(r.center() + vec2(0.0, dy), 1.7, col);
    }
    resp.on_hover_text(tr!("More options", "Más opciones"))
}

/// Dos o tres botones pegados; devuelve el elegido si cambió.
fn segmentado(ui: &mut egui::Ui, opciones: &[&str], actual: usize, p: &Paleta) -> Option<usize> {
    let mut elegido = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (i, t) in opciones.iter().enumerate() {
            let sel = i == actual;
            let txt = RichText::new(*t).size(13.5).color(if sel { p.acento_texto } else { p.texto });
            let b = egui::Button::new(txt).fill(if sel { p.acento_suave } else { Color32::TRANSPARENT }).min_size(vec2(0.0, 28.0));
            if ui.add(b).clicked() && !sel {
                elegido = Some(i);
            }
        }
    });
    elegido
}

// ---------------------------------------------------------------------------
// Menú "de dónde viene / a dónde va"

/// Las aplicaciones que están usando el audio, para elegir una. Devuelve true si se eligió.
fn lista_apps(ui: &mut egui::Ui, f: &mut Fila, l: &Listas, iconos: &Iconos) -> bool {
    let mut listo = false;
    if l.apps.is_empty() {
        ui.label(RichText::new(tr!("No app is playing audio right now.", "Ninguna aplicación está sonando ahora.")).weak().small());
    }
    for a in &l.apps {
        ui.horizontal(|ui| {
            match iconos.get(&a.exe).and_then(|t| t.as_ref()) {
                Some(t) => {
                    ui.add(egui::Image::new(t).fit_to_exact_size(vec2(18.0, 18.0)));
                }
                None => {
                    ui.add_space(26.0);
                }
            }
            let sel = f.tipo == Tipo::App && f.dispositivo == a.exe;
            let txt = if a.sonando { format!("{}  ({})", a.nombre, tr!("playing", "sonando")) } else { a.nombre.clone() };
            if ui.selectable_label(sel, txt).clicked() {
                let generico = f.nombre.is_empty()
                    || ["Entrada", "Aplicación", "Input", "App"].iter().any(|g| f.nombre.starts_with(g))
                    || (f.tipo == Tipo::App && f.nombre == nombre_app(&f.dispositivo, l));
                f.tipo = Tipo::App;
                f.dispositivo = a.exe.clone();
                f.canal = 1;
                f.estereo = true;
                if generico {
                    f.nombre = a.nombre.clone();
                }
                listo = true;
            }
        });
    }
    listo
}

/// Devuelve true si se eligió algo (para cerrar el menú).
fn menu_ruta(ui: &mut egui::Ui, f: &mut Fila, entrada: bool, n_iface: usize, l: &Listas, iconos: &Iconos) -> bool {
    if entrada && f.tipo == Tipo::App {
        // Fila de "Compartir una aplicación": solo las aplicaciones.
        ui.label(RichText::new(tr!("Choose the app to share", "Elige la aplicación que quieres compartir")).small().weak());
        return lista_apps(ui, f, l, iconos);
    }
    let mut listo = false;
    let titulo = |ui: &mut egui::Ui, t: &str| {
        ui.add_space(2.0);
        ui.label(RichText::new(t).small().weak());
    };
    titulo(ui, tr!("Audio interface", "Interfaz de audio"));
    let canales: Vec<usize> = if f.estereo { (1..n_iface).step_by(2).collect() } else { (1..=n_iface).collect() };
    for c in canales {
        let sel = f.tipo == Tipo::Interfaz && f.canal == c;
        if ui.selectable_label(sel, nombre_canales(entrada, f.estereo, c)).clicked() {
            f.tipo = Tipo::Interfaz;
            f.canal = c;
            listo = true;
        }
    }
    let mut opcion = |ui: &mut egui::Ui, tipo: Tipo, d: &Dev| {
        let sel = f.tipo == tipo && f.dispositivo == d.name;
        if ui.selectable_label(sel, &d.name).clicked() {
            f.tipo = tipo;
            f.dispositivo = d.name.clone();
            f.canal = 1;
            listo = true;
        }
    };
    ui.separator();
    if entrada {
        titulo(ui, tr!("Windows microphones", "Micrófonos de Windows"));
        for d in &l.caps {
            opcion(ui, Tipo::Dispositivo, d);
        }
        ui.separator();
        titulo(ui, tr!("PC audio (what plays on...)", "Sonido de la PC (lo que suena en...)"));
        for d in &l.rends {
            opcion(ui, Tipo::Windows, d);
        }
        ui.separator();
        titulo(ui, tr!("One app (only its sound)", "Una aplicación (solo su sonido)"));
        listo |= lista_apps(ui, f, l, iconos);
    } else {
        titulo(ui, tr!("Windows outputs", "Salidas de Windows"));
        for d in &l.rends {
            opcion(ui, Tipo::Dispositivo, d);
        }
    }
    ui.separator();
    if ui.selectable_label(f.tipo == Tipo::Nada, tr!("None", "Nada")).clicked() {
        f.tipo = Tipo::Nada;
        listo = true;
    }
    listo
}

// ---------------------------------------------------------------------------
// Una sección (Entrada al DAW / Salida del DAW)

pub struct Seccion<'a> {
    pub id: &'a str,
    pub titulo: &'a str,
    pub sub: &'a str,
    pub entrada: bool,
    pub n_iface: usize,
    /// Columna angosta: sin etiqueta de dB ni etiqueta mono/estéreo.
    pub angosta: bool,
}

/// Lo que pidió el usuario en la sección.
#[derive(Default)]
pub struct Pedidos {
    /// Usar este dispositivo como salida de Windows.
    pub usar_salida: Option<String>,
    /// Fila quitada (posición y nombre).
    pub quitada: Option<(usize, String)>,
}

pub fn seccion(
    ui: &mut egui::Ui,
    s: &Seccion,
    filas: &mut Vec<Fila>,
    l: &Listas,
    met: &mut [Medidor],
    iconos: &Iconos,
    abierta: &mut Option<usize>,
) -> Pedidos {
    let p = tema::de(ui);
    let mut pedidos = Pedidos::default();
    egui::Frame::new()
        .fill(p.panel)
        .stroke(Stroke::new(1.0_f32, p.borde))
        .corner_radius(12)
        .inner_margin(14)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(s.titulo).font(tema::fuerte(17.0)));
                ui.label(RichText::new(s.sub).size(12.0).weak());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| agregar(ui, s, filas, &p));
            });
            ui.add_space(4.0);
            if filas.is_empty() {
                ui.label(RichText::new(tr!("Nothing here yet: press \"+ Add\".", "Todavía no hay nada: presiona \"+ Agregar\".")).weak());
            }
            let mut ch = 0usize;
            let mut quitar = None;
            ui.spacing_mut().item_spacing.y = 6.0;
            for (i, f) in filas.iter_mut().enumerate() {
                let w = f.ancho();
                let n = met.len();
                let m = &mut met[ch.min(n)..(ch + w).min(n)];
                let num = if w == 2 { format!("{}-{}", ch + 1, ch + 2) } else { format!("{}", ch + 1) };
                let r = fila(ui, s, i, f, &num, l, m, iconos, abierta, &p);
                if r.quitar {
                    quitar = Some(i);
                }
                if r.usar_salida.is_some() {
                    pedidos.usar_salida = r.usar_salida;
                }
                ch += w;
            }
            if let Some(i) = quitar {
                pedidos.quitada = Some((i, filas.remove(i).nombre));
                *abierta = None;
            }
        });
    pedidos
}

/// Botón "+ Agregar" con su menú.
fn agregar(ui: &mut egui::Ui, s: &Seccion, filas: &mut Vec<Fila>, p: &Paleta) {
    let b = egui::Button::new(RichText::new(tr!("+ Add", "+ Agregar")).color(p.acento_texto).font(tema::fuerte(13.5)))
        .fill(p.acento_suave)
        .stroke(Stroke::NONE);
    let r = ui.add(b);
    let id = ui.make_persistent_id((s.id, "agregar"));
    if r.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
    }
    let mut nueva = None;
    egui::popup_below_widget(ui, id, &r, egui::PopupCloseBehavior::CloseOnClick, |ui| {
        ui.set_min_width(220.0);
        let n = filas.len() + 1;
        let base = if s.entrada { tr!("Input", "Entrada") } else { tr!("Output", "Salida") };
        if ui.button(tr!("Mono channel", "Canal mono")).clicked() {
            nueva = Some(Fila { nombre: format!("{base} {n}"), tipo: Tipo::Nada, ..Default::default() });
        }
        if ui.button(tr!("Stereo channel", "Canal estéreo")).clicked() {
            nueva = Some(Fila { nombre: format!("{base} {n}"), estereo: true, tipo: Tipo::Nada, ..Default::default() });
        }
        if s.entrada
            && ui
                .button(tr!("Share an app", "Compartir una aplicación"))
                .on_hover_text(tr!("Music, YouTube, a game...: only that app's sound.", "Música, YouTube, un juego...: solo el sonido de esa aplicación."))
                .clicked()
        {
            nueva = Some(Fila { nombre: tr!("App", "Aplicación").into(), estereo: true, tipo: Tipo::App, ..Default::default() });
        }
    });
    if let Some(f) = nueva {
        filas.push(f);
    }
}

struct RespFila {
    quitar: bool,
    usar_salida: Option<String>,
}

#[allow(clippy::too_many_arguments)]
fn fila(
    ui: &mut egui::Ui,
    s: &Seccion,
    i: usize,
    f: &mut Fila,
    num: &str,
    l: &Listas,
    m: &mut [Medidor],
    iconos: &Iconos,
    abierta: &mut Option<usize>,
    p: &Paleta,
) -> RespFila {
    let mut r = RespFila { quitar: false, usar_salida: None };
    let open = *abierta == Some(i);
    egui::Frame::new()
        .fill(p.fila)
        .stroke(Stroke::new(1.0_f32, if open { p.acento } else { p.borde }))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.add_sized(vec2(34.0, 32.0), egui::Label::new(RichText::new(num).font(tema::fuerte(15.0))));
                icono_fila(ui, f, s.entrada, iconos);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if boton_mas(ui, open, p).clicked() {
                        *abierta = if open { None } else { Some(i) };
                    }
                    boton_mute(ui, &mut f.mute, p);
                    if !s.angosta {
                        etiqueta_db(ui, f.volumen_db, m, p);
                    }
                    fader(ui, &mut f.volumen_db, m, if s.angosta { 110.0 } else { 170.0 }, f.mute, p);
                    if !s.angosta {
                        let t = if f.estereo { tr!("STEREO", "ESTÉREO") } else { "MONO" };
                        egui::Frame::new().stroke(Stroke::new(1.0_f32, p.borde)).corner_radius(6).inner_margin(Margin::symmetric(6, 2)).show(ui, |ui| {
                            ui.label(RichText::new(t).size(12.0).color(p.tenue));
                        });
                    }
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let ancho = ui.available_width();
                        ui.add(
                            egui::TextEdit::singleline(&mut f.nombre)
                                .frame(false)
                                .font(tema::fuerte(13.5))
                                .margin(Margin::ZERO)
                                .desired_width(ancho),
                        )
                        .on_hover_text(tr!("Click to rename", "Clic para cambiar el nombre"));
                        ruta(ui, s, i, f, l, iconos, p);
                    });
                });
            });
            if open {
                ui.add_space(4.0);
                ui.separator();
                detalles(ui, s, f, l, p, &mut r);
            }
        });
    r
}

/// El origen (o destino) de la fila como texto chico; al hacer clic abre el menú para cambiarlo.
fn ruta(ui: &mut egui::Ui, s: &Seccion, i: usize, f: &mut Fila, l: &Listas, iconos: &Iconos, p: &Paleta) {
    let falta = f.tipo == Tipo::Nada || (f.tipo != Tipo::Interfaz && f.dispositivo.is_empty());
    let col = if falta { p.acento_texto } else { p.tenue };
    let txt = format!("{}  ▾", texto_ruta(f, s.entrada, l));
    let r = ui
        .add(egui::Label::new(RichText::new(txt).size(12.0).color(col)).truncate().sense(Sense::click()))
        .on_hover_text(if s.entrada { tr!("Where it comes from", "De dónde viene") } else { tr!("Where it goes", "A dónde va") });
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let id = ui.make_persistent_id((s.id, i, "ruta"));
    if r.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
    }
    let mut cerrar = false;
    egui::popup_below_widget(ui, id, &r, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
        ui.set_min_width(300.0);
        egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            cerrar = menu_ruta(ui, f, s.entrada, s.n_iface, l, iconos);
        });
    });
    if cerrar {
        ui.memory_mut(|m| m.close_popup());
    }
}

/// Lo que se ve al abrir una fila con los tres puntos.
fn detalles(ui: &mut egui::Ui, s: &Seccion, f: &mut Fila, l: &Listas, p: &Paleta, r: &mut RespFila) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        if let Some(e) = segmentado(ui, &["Mono", tr!("Stereo", "Estéreo")], f.estereo as usize, p) {
            f.estereo = e == 1;
            if f.estereo && f.tipo == Tipo::Interfaz && f.canal % 2 == 0 {
                f.canal -= 1; // los pares estéreo empiezan en impar
            }
        }
        let es_disp = matches!(f.tipo, Tipo::Dispositivo | Tipo::Windows | Tipo::App) && !f.dispositivo.is_empty();
        if es_disp && !f.estereo {
            if let Some(c) = segmentado(ui, &[tr!("Left", "Izquierdo"), tr!("Right", "Derecho")], (f.canal == 2) as usize, p) {
                f.canal = c + 1;
            }
        }
        if s.entrada && f.tipo == Tipo::Windows && !f.dispositivo.is_empty() {
            let es_def = l.default_out.as_ref().is_some_and(|d| d.name == f.dispositivo);
            if es_def {
                ui.label(RichText::new(tr!("It's the Windows output", "Es la salida de Windows")).color(p.ok).size(13.5));
            } else if ui
                .button(RichText::new(tr!("Use as Windows output", "Usar como salida de Windows")).size(13.5))
                .on_hover_text(tr!("All PC sound will go into the DAW here.", "Todo el sonido de la PC entrará al DAW por aquí."))
                .clicked()
            {
                r.usar_salida = l.rends.iter().find(|d| d.name == f.dispositivo).map(|d| d.id.clone());
            }
        }
        if f.tipo == Tipo::App {
            ui.label(
                RichText::new(tr!("You still hear it normally. Mute it to stop sharing.", "Tú la sigues escuchando. Usa M para dejar de compartirla."))
                    .size(12.0)
                    .weak(),
            );
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let b = egui::Button::new(RichText::new(tr!("Remove", "Quitar")).color(p.peligro).size(13.5)).fill(Color32::TRANSPARENT).stroke(Stroke::NONE);
            if ui.add(b).clicked() {
                r.quitar = true;
            }
        });
    });
}
