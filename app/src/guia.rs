//! Ventana "Guía para tu DAW": un dibujo de pistas y salidas que se arma
//! según las filas de Simple Matrix, más los pasos escritos para el DAW elegido.

use common::config::{Config, Fila, Tipo};
use common::tr;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};

const AMARILLO: Color32 = Color32::from_rgb(235, 190, 60);
const COLORES: [Color32; 5] = [
    Color32::from_rgb(80, 200, 120),
    Color32::from_rgb(90, 160, 240),
    Color32::from_rgb(190, 120, 230),
    Color32::from_rgb(240, 150, 70),
    Color32::from_rgb(80, 200, 200),
];

fn color(j: usize) -> Color32 {
    COLORES[j % COLORES.len()]
}

fn daws() -> [(&'static str, &'static str); 3] {
    [("reaper", "REAPER"), ("studio one", "Studio One"), ("otro", tr!("Other DAW", "Otro DAW"))]
}

/// Adivina el DAW instalado (solo para elegir las instrucciones la primera vez).
pub fn adivinar_daw() -> String {
    let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".into());
    let hay = |p: &str| std::path::Path::new(&pf).join(p).exists();
    let studio = std::fs::read_dir(std::path::Path::new(&pf).join("PreSonus"))
        .map(|d| d.flatten().any(|e| e.file_name().to_string_lossy().to_lowercase().contains("studio one")))
        .unwrap_or(false);
    if studio {
        "studio one".into()
    } else if hay("REAPER (x64)") || hay("REAPER") {
        "reaper".into()
    } else {
        "otro".into()
    }
}

fn rango(a: usize, w: usize, sep: &str) -> String {
    if w == 2 {
        format!("{a}{sep}{}", a + 1)
    } else {
        format!("{a}")
    }
}

/// Primer canal del DAW de cada fila (empieza en 1).
fn inicios(filas: &[Fila]) -> Vec<usize> {
    let mut v = vec![];
    let mut c = 1;
    for f in filas {
        v.push(c);
        c += f.ancho();
    }
    v
}

/// Es una salida que se transmite (micrófono virtual, OBS...), no lo que tú escuchas.
fn es_transmision(f: &Fila) -> bool {
    f.tipo == Tipo::Dispositivo
}

/// A qué salidas conviene mandar cada entrada, si el usuario no eligió otra cosa.
pub fn envios_de(f: &Fila, salidas: &[Fila]) -> Vec<usize> {
    if let Some(v) = &f.envios {
        return v.iter().copied().filter(|&j| j < salidas.len()).collect();
    }
    if salidas.is_empty() {
        return vec![];
    }
    let trans: Vec<usize> = (1..salidas.len()).filter(|&j| es_transmision(&salidas[j])).collect();
    match f.tipo {
        Tipo::Nada => vec![],
        // Instrumentos: lo escuchas y se transmite.
        Tipo::Interfaz => std::iter::once(0).chain(trans).collect(),
        // Micrófono: solo se transmite (no hace falta escucharte).
        Tipo::Dispositivo if !trans.is_empty() => trans,
        Tipo::Dispositivo => vec![0],
        // Todo el sonido de la PC: solo lo escuchas (así Discord no hace eco).
        Tipo::Windows => vec![0],
        // Una aplicación: ya la escuchas directo, así que solo se transmite.
        Tipo::App => trans,
    }
}

fn origen(f: &Fila, nombre_app: &dyn Fn(&str) -> String) -> String {
    let (a, b) = (f.canal, f.canal + 1);
    match f.tipo {
        Tipo::Interfaz if f.estereo => tr!(fmt "Interface, inputs {a}-{b}", "Interfaz, entradas {a}-{b}"),
        Tipo::Interfaz => tr!(fmt "Interface, input {a}", "Interfaz, entrada {a}"),
        Tipo::Dispositivo => f.dispositivo.clone(),
        Tipo::Windows => tr!("All PC audio", "Todo el sonido de la PC").into(),
        Tipo::App if f.dispositivo.is_empty() => tr!("Choose an app", "Elige una aplicación").into(),
        Tipo::App => nombre_app(&f.dispositivo),
        Tipo::Nada => String::new(),
    }
}

fn destino(f: &Fila) -> String {
    let (a, b) = (f.canal, f.canal + 1);
    match f.tipo {
        Tipo::Interfaz if f.estereo => tr!(fmt "Interface, outputs {a}-{b}", "Interfaz, salidas {a}-{b}"),
        Tipo::Interfaz => tr!(fmt "Interface, output {a}", "Interfaz, salida {a}"),
        Tipo::Dispositivo if f.dispositivo.is_empty() => tr!("Not chosen", "Sin elegir").into(),
        Tipo::Dispositivo => f.dispositivo.clone(),
        _ => tr!("None", "Nada").into(),
    }
}

fn recortar(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        s.chars().take(n - 1).collect::<String>() + "…"
    }
}

/// Dibuja la sección. Devuelve true si cambió algo de la configuración.
pub fn mostrar(ui: &mut egui::Ui, cfg: &mut Config, nombre_app: &dyn Fn(&str) -> String) {
    ui.horizontal(|ui| {
        ui.label(tr!("Your DAW:", "Tu DAW:"));
        for (k, t) in daws() {
            if ui.selectable_label(cfg.daw == k, t).clicked() {
                cfg.daw = k.to_string();
            }
        }
    });
    ui.label(
        RichText::new(tr!(
            "Click the buttons on each track to choose where it goes.",
            "Haz clic en los botones de cada pista para elegir a dónde va."
        ))
        .weak(),
    );
    ui.add_space(6.0);

    let pistas: Vec<usize> = (0..cfg.entrada.len()).filter(|&i| cfg.entrada[i].tipo != Tipo::Nada).collect();
    let n_out = cfg.salida.len();
    let ini_in = inicios(&cfg.entrada);
    let ini_out = inicios(&cfg.salida);
    if pistas.is_empty() || n_out == 0 {
        ui.label(
            RichText::new(tr!(
                "Add at least one input and one output to see the diagram.",
                "Agrega al menos una entrada y una salida para ver el dibujo."
            ))
            .weak(),
        );
        return;
    }

    // ---- Dibujo
    let fila_h = 66.0;
    let alto = (pistas.len().max(n_out) as f32) * fila_h;
    let ancho = ui.available_width().max(600.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ancho, alto), Sense::hover());
    let caja_in = 250.0;
    let caja_out = 250.0;
    let chips_x = rect.left() + caja_in + 12.0;
    let chip_w = ((rect.right() - caja_out - 70.0 - chips_x) / n_out as f32).clamp(70.0, 140.0);
    let out_x = rect.right() - caja_out;
    let fin_chips = chips_x + n_out as f32 * (chip_w + 6.0) + 4.0;
    let off_out = (alto - n_out as f32 * fila_h) / 2.0;
    let off_in = (alto - pistas.len() as f32 * fila_h) / 2.0;
    let out_rect = |j: usize| {
        Rect::from_min_size(Pos2::new(out_x, rect.top() + off_out + j as f32 * fila_h + 5.0), Vec2::new(caja_out, fila_h - 10.0))
    };

    let fondo = ui.visuals().faint_bg_color;
    let borde = ui.visuals().widgets.noninteractive.bg_stroke;
    let texto = ui.visuals().text_color();
    let debil = ui.visuals().weak_text_color();
    let caja = |p: &egui::Painter, r: Rect, l1: &str, l2: &str, l3: &str, col: Color32| {
        p.rect(r, 6.0, fondo, Stroke::new(1.5_f32, col), egui::StrokeKind::Inside);
        p.text(r.left_top() + Vec2::new(10.0, 6.0), Align2::LEFT_TOP, l1, FontId::proportional(15.0), texto);
        p.text(r.left_top() + Vec2::new(10.0, 25.0), Align2::LEFT_TOP, l2, FontId::proportional(12.5), texto);
        p.text(r.left_top() + Vec2::new(10.0, 40.0), Align2::LEFT_TOP, l3, FontId::proportional(11.5), debil);
    };

    let mut lineas = vec![];
    let mut cambios: Vec<(usize, Vec<usize>)> = vec![];
    for (k, &i) in pistas.iter().enumerate() {
        let f = &cfg.entrada[i];
        let y = rect.top() + off_in + k as f32 * fila_h;
        let r = Rect::from_min_size(Pos2::new(rect.left(), y + 5.0), Vec2::new(caja_in, fila_h - 10.0));
        let canales = if f.estereo {
            let r = rango(ini_in[i], 2, "-");
            tr!(fmt "Inputs {r} (stereo)", "Entradas {r} (estéreo)")
        } else {
            let n = ini_in[i];
            tr!(fmt "Input {n} (mono)", "Entrada {n} (mono)")
        };
        let pista = recortar(&f.nombre, 22);
        caja(
            ui.painter(),
            r,
            &tr!(fmt "Track: {pista}", "Pista: {pista}"),
            &canales,
            &recortar(&origen(f, nombre_app), 36),
            borde.color,
        );
        let env = envios_de(f, &cfg.salida);
        for j in 0..n_out {
            let c = Rect::from_min_size(
                Pos2::new(chips_x + j as f32 * (chip_w + 6.0), y + fila_h / 2.0 - 12.0),
                Vec2::new(chip_w, 24.0),
            );
            let on = env.contains(&j);
            let resp = ui
                .interact(c, ui.id().with(("chip", i, j)), Sense::click())
                .on_hover_text(if on {
                    tr!("Click to stop sending it here", "Clic para no mandarla aquí")
                } else {
                    tr!("Click to send it here", "Clic para mandarla aquí")
                });
            let col = color(j);
            let p = ui.painter();
            if on {
                p.rect_filled(c, 12.0, col.linear_multiply(if resp.hovered() { 0.55 } else { 0.4 }));
                p.rect_stroke(c, 12.0, Stroke::new(1.5_f32, col), egui::StrokeKind::Inside);
                lineas.push((Pos2::new(fin_chips, y + fila_h / 2.0 + (j as f32 - (n_out as f32 - 1.0) / 2.0) * 5.0), j, c.right()));
            } else {
                p.rect_stroke(c, 12.0, Stroke::new(1.0_f32, if resp.hovered() { col } else { borde.color }), egui::StrokeKind::Inside);
            }
            let t = format!("{} {}", if on { "✔" } else { "+" }, recortar(&cfg.salida[j].nombre, 12));
            p.text(c.center(), Align2::CENTER_CENTER, t, FontId::proportional(12.0), if on { texto } else { debil });
            if resp.clicked() {
                let mut v = env.clone();
                if on {
                    v.retain(|&x| x != j);
                } else {
                    v.push(j);
                    v.sort();
                }
                cambios.push((i, v));
            }
        }
    }
    for (j, s) in cfg.salida.iter().enumerate() {
        let r = rango(ini_out[j], s.ancho(), "-");
        let canales = if s.estereo { tr!(fmt "Outputs {r}", "Salidas {r}") } else { tr!(fmt "Output {r}", "Salida {r}") };
        let canales = if j == 0 { format!("{canales} (Master)") } else { canales };
        caja(ui.painter(), out_rect(j), &recortar(&s.nombre, 24), &canales, &recortar(&destino(s), 36), color(j));
    }
    for (a, j, desde) in lineas {
        let _ = desde;
        ui.painter().circle_filled(a, 3.5, color(j));
        let b = out_rect(j).left_center();
        let dx = (b.x - a.x) * 0.5;
        let curva = egui::epaint::CubicBezierShape::from_points_stroke(
            [a, Pos2::new(a.x + dx, a.y), Pos2::new(b.x - dx, b.y), b],
            false,
            Color32::TRANSPARENT,
            Stroke::new(2.0_f32, color(j)),
        );
        ui.painter().add(curva);
    }
    for (i, v) in cambios {
        cfg.entrada[i].envios = Some(v);
    }
    if pistas.iter().any(|&i| cfg.entrada[i].envios.is_some()) {
        ui.horizontal(|ui| {
            if ui.small_button(tr!("Back to recommended", "Volver a lo recomendado")).clicked() {
                for f in cfg.entrada.iter_mut() {
                    f.envios = None;
                }
            }
        });
    }

    // ---- Avisos
    ui.add_space(6.0);
    for &i in &pistas {
        let f = &cfg.entrada[i];
        let env = envios_de(f, &cfg.salida);
        let trans = env.iter().any(|&j| es_transmision(&cfg.salida[j]));
        let (n, s0) = (&f.nombre, &cfg.salida[0].nombre);
        if f.tipo == Tipo::App && env.contains(&0) {
            ui.label(
                RichText::new(tr!(
                    fmt "\"{n}\": you already hear this app on your speakers; sending it to \"{s0}\" too makes it sound twice.",
                    "\"{n}\": ya escuchas esta aplicación en tus parlantes; si también la mandas a \"{s0}\" sonará doble."
                ))
                .color(AMARILLO),
            );
        }
        if f.tipo == Tipo::Windows && trans {
            ui.label(
                RichText::new(tr!(
                    fmt "\"{n}\": includes all PC audio. If Discord plays there, your friends will hear themselves. \
                     To share only music, use \"+ Share an app\".",
                    "\"{n}\": incluye todo el sonido de la PC. Si Discord suena ahí, tus amigos se escucharán a sí mismos. \
                     Para compartir solo la música, usa \"+ Compartir una aplicación\"."
                ))
                .color(AMARILLO),
            );
        }
    }

    // ---- Pasos
    ui.add_space(6.0);
    egui::Frame::new().fill(ui.visuals().extreme_bg_color).inner_margin(10.0).corner_radius(6.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(tr!("Steps", "Pasos")).strong());
        for (n, p) in pasos(cfg, &pistas, &ini_in, &ini_out).iter().enumerate() {
            ui.label(format!("{}. {p}", n + 1));
        }
    });
}

fn pasos(cfg: &Config, pistas: &[usize], ini_in: &[usize], ini_out: &[usize]) -> Vec<String> {
    let mut v = vec![];
    let n_in: usize = cfg.entrada.iter().map(|f| f.ancho()).sum();
    let n_out: usize = cfg.salida.iter().map(|f| f.ancho()).sum();
    let s0 = &cfg.salida[0].nombre;
    match cfg.daw.as_str() {
        "reaper" => {
            v.push(tr!(
                fmt "Options > Preferences > Audio > Device: Audio system \"ASIO\", ASIO driver \"Simple Matrix\". \
                 Inputs 1 to {n_in}, Outputs 1 to {n_out}. Leave \"Ignore ASIO reset messages\" unchecked.",
                "Options > Preferences > Audio > Device: Audio system \"ASIO\", ASIO driver \"Simple Matrix\". \
                 Inputs del 1 al {n_in}, Outputs del 1 al {n_out}. Deja desmarcado \"Ignore ASIO reset messages\"."
            ));
            v.push(tr!(
                fmt "The Master already goes to outputs 1-2 (\"{s0}\"). Nothing to change.",
                "El Master ya sale por las salidas 1-2 (\"{s0}\"). No hay que tocarlo."
            ));
            for &i in pistas {
                let f = &cfg.entrada[i];
                let n = &f.nombre;
                let env = envios_de(f, &cfg.salida);
                let entrada = if f.estereo {
                    let r = rango(ini_in[i], 2, "/");
                    format!("Input: Stereo > {r} ({n} L / {n} R)")
                } else {
                    format!("Input: Mono > {}: {n}", ini_in[i])
                };
                let mut t = tr!(
                    fmt "Track \"{n}\": in the input button choose {entrada}. Arm recording (red button) and turn on monitoring (the speaker).",
                    "Pista \"{n}\": en el botón de entrada elige {entrada}. Arma la grabación (botón rojo) y activa el monitoreo (el altavoz)."
                );
                if !env.contains(&0) {
                    t += tr!(" In Route, uncheck \"Master send\".", " En Route, desmarca \"Master send\".");
                }
                for &j in env.iter().filter(|&&j| j != 0) {
                    let s = &cfg.salida[j];
                    let canal = if s.estereo { rango(ini_out[j], 2, "/") } else { format!("Mono > {}", ini_out[j]) };
                    let sn = &s.nombre;
                    t += &format!(" Route > Add new hardware output > {canal} (\"{sn}\").");
                }
                if env.is_empty() {
                    t += tr!(" It goes to no output (recording only).", " No va a ninguna salida (solo para grabar).");
                }
                v.push(t);
            }
        }
        "studio one" => {
            v.push(tr!(
                "Studio One > Options > Audio Setup: audio device \"Simple Matrix\".",
                "Studio One > Opciones > Configuración de audio (Options > Audio Setup): dispositivo de audio \"Simple Matrix\"."
            )
            .into());
            let ent: Vec<String> = pistas
                .iter()
                .map(|&i| {
                    let f = &cfg.entrada[i];
                    let n = &f.nombre;
                    let c = rango(ini_in[i], f.ancho(), "-");
                    if f.estereo {
                        tr!(fmt "\"{n}\" (stereo, channel {c})", "\"{n}\" (estéreo, canal {c})")
                    } else {
                        tr!(fmt "\"{n}\" (mono, channel {c})", "\"{n}\" (mono, canal {c})")
                    }
                })
                .collect();
            let ent = ent.join(", ");
            v.push(tr!(
                fmt "Song > Song Setup > Audio I/O Setup, Inputs tab: add {ent}.",
                "Canción > Configuración de canción > E/S de audio (Song > Song Setup > Audio I/O Setup), pestaña Entradas: agrega {ent}."
            ));
            let c0 = rango(ini_out[0], cfg.salida[0].ancho(), "-");
            let mut t = tr!(
                fmt "In the Outputs tab, \"Main\" goes on channels {c0} (\"{s0}\").",
                "En la pestaña Salidas, \"Main\" va en los canales {c0} (\"{s0}\")."
            );
            for (j, s) in cfg.salida.iter().enumerate().skip(1) {
                let (n, c) = (&s.nombre, rango(ini_out[j], s.ancho(), "-"));
                t += &if s.estereo {
                    tr!(fmt " Add \"{n}\" (stereo, channel {c}).", " Agrega \"{n}\" (estéreo, canal {c}).")
                } else {
                    tr!(fmt " Add \"{n}\" (mono, channel {c}).", " Agrega \"{n}\" (mono, canal {c}).")
                };
            }
            v.push(t);
            if cfg.salida.len() > 1 {
                let buses = cfg.salida.iter().skip(1).map(|s| format!("\"{}\"", s.nombre)).collect::<Vec<_>>().join(", ");
                v.push(tr!(
                    fmt "Create a Bus for each of these outputs: {buses}. Set each bus's output to the one with the same name.",
                    "Crea un Bus por cada una de estas salidas: {buses}. En cada bus, pon como salida la del mismo nombre."
                ));
            }
            for &i in pistas {
                let f = &cfg.entrada[i];
                let n = &f.nombre;
                let env = envios_de(f, &cfg.salida);
                let mut t = tr!(
                    fmt "Track \"{n}\": input \"{n}\" and turn on monitoring (the blue speaker).",
                    "Pista \"{n}\": entrada \"{n}\" y activa el monitoreo (el altavoz azul)."
                );
                let envio = |j: usize| {
                    let b = &cfg.salida[j].nombre;
                    tr!(fmt " Add a Send to the \"{b}\" bus.", " Agrega un envío (Send) al bus \"{b}\".")
                };
                let otros: Vec<usize> = env.iter().copied().filter(|&j| j != 0).collect();
                if env.contains(&0) {
                    t += tr!(" Output: Main.", " Salida: Main.");
                    for &j in &otros {
                        t += &envio(j);
                    }
                } else if let Some((&first, rest)) = otros.split_first() {
                    let b = &cfg.salida[first].nombre;
                    t += &tr!(fmt " Output: the \"{b}\" bus (not Main).", " Salida: el bus \"{b}\" (no Main).");
                    for &j in rest {
                        t += &envio(j);
                    }
                } else {
                    t += tr!(" No output (recording only).", " Sin salida (solo para grabar).");
                }
                v.push(t);
            }
        }
        _ => {
            v.push(
                tr!(
                    "In your DAW's audio settings, choose the \"Simple Matrix\" ASIO driver.",
                    "En la configuración de audio de tu DAW, elige el driver ASIO \"Simple Matrix\"."
                )
                .into(),
            );
            for &i in pistas {
                let f = &cfg.entrada[i];
                let env = envios_de(f, &cfg.salida);
                let dest: Vec<String> = env
                    .iter()
                    .map(|&j| {
                        let (c, sn) = (rango(ini_out[j], cfg.salida[j].ancho(), "-"), &cfg.salida[j].nombre);
                        tr!(fmt "output {c} (\"{sn}\")", "salida {c} (\"{sn}\")")
                    })
                    .collect();
                let (n, c) = (&f.nombre, rango(ini_in[i], f.ancho(), "-"));
                let tipo = if f.estereo { tr!("stereo", "estéreo") } else { "mono" };
                let dest = if dest.is_empty() { tr!("no output", "ninguna salida").to_string() } else { dest.join(tr!(" and ", " y ")) };
                v.push(tr!(fmt "Track \"{n}\": input {c} ({tipo}). Send it to: {dest}.", "Pista \"{n}\": entrada {c} ({tipo}). Mándala a: {dest}."));
            }
        }
    }
    // Micrófono virtual.
    for s in &cfg.salida {
        if s.tipo == Tipo::Dispositivo && s.dispositivo.to_lowercase().contains("cable input") {
            let (mic, n) = (s.dispositivo.replace("CABLE Input", "CABLE Output"), &s.nombre);
            v.push(tr!(
                fmt "In Discord or OBS, choose \"{mic}\" as the microphone. It carries what you send to \"{n}\".",
                "En Discord u OBS, elige como micrófono \"{mic}\". Ahí llega lo que mandas a \"{n}\"."
            ));
            break;
        }
    }
    if pistas.iter().any(|&i| cfg.entrada[i].tipo == Tipo::Windows) {
        v.push(
            tr!(
                "If Discord plays on the same device as \"PC audio\", set Discord's output to your speakers or headphones directly.",
                "Si Discord suena en el mismo dispositivo que \"el sonido de la PC\", en Discord pon como salida tus parlantes o audífonos directamente."
            )
            .into(),
        );
    }
    v
}
