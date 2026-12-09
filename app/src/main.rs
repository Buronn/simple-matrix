//! Simple Matrix: ventana para configurar el driver.
#![windows_subsystem = "windows"]

mod actualizar;
mod archivo;
mod bandeja;
mod guia;
mod icono;
mod tema;
mod vista;
use guia::adivinar_daw;

use common::apps;
use common::asio;
use common::config::{self, Config, Fila, Tipo, TipoInterfaz};
use common::devices::{self, Dev};
use common::shared::{self, Shared, MAX_CH};
use common::{idioma, tr};
use eframe::egui::{self, Color32, RichText};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

const VERDE: Color32 = Color32::from_rgb(80, 200, 120);
const AMARILLO: Color32 = Color32::from_rgb(235, 190, 60);
const ROJO: Color32 = Color32::from_rgb(230, 80, 70);

fn main() -> eframe::Result<()> {
    // Al iniciar Windows: abrir sin ventana, solo con el ícono junto al reloj.
    let oculta = std::env::args().any(|a| a == bandeja::ARG_BANDEJA);
    let dev = std::env::var_os("SIMPLEMATRIX_DEV").is_some();
    unsafe {
        use windows::core::w;
        use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        use windows::Win32::System::Threading::CreateMutexW;
        use windows::Win32::UI::WindowsAndMessaging::*;
        // Una sola ventana abierta a la vez: si ya hay una, traerla al frente.
        let _m = CreateMutexW(None, true, w!("Local\\SimpleMatrixApp"));
        // SIMPLEMATRIX_DEV: permite abrir una segunda ventana para pruebas.
        // Si ya está abierta (aunque esté en segundo plano), mostrarla.
        if GetLastError() == ERROR_ALREADY_EXISTS && !dev {
            if !oculta && !bandeja::pedir_mostrar() {
                // Una versión anterior a 1.4.0 (sin ícono junto al reloj).
                if let Ok(h) = FindWindowW(None, w!("Simple Matrix")) {
                    let _ = ShowWindow(h, if IsIconic(h).as_bool() { SW_RESTORE } else { SW_SHOW });
                    let _ = SetForegroundWindow(h);
                }
            }
            return Ok(());
        }
        std::mem::forget(_m);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Simple Matrix")
            .with_inner_size([1130.0, 700.0])
            .with_min_inner_size([820.0, 440.0])
            .with_icon(icono())
            .with_transparent(true)
            // Barra de título propia (ver `controles_ventana`): la de Windows se ve mal con el
            // fondo translúcido en Windows 10.
            .with_decorations(false),
        ..Default::default()
    };
    if !dev {
        bandeja::refrescar_con_windows();
    }
    bandeja::iniciar();
    eframe::run_native("Simple Matrix", opts, Box::new(|cc| Ok(Box::new(App::new(cc, oculta)))))
}

/// Ícono de la ventana (el mismo que va dentro del .exe, ver build.rs).
fn icono() -> egui::IconData {
    let n = 64;
    egui::IconData { rgba: icono::icono_rgba(n), width: n as u32, height: n as u32 }
}

struct Listas {
    asio: Vec<String>,
    caps: Vec<Dev>,
    rends: Vec<Dev>,
    default_out: Option<Dev>,
    apps: Vec<apps::App>,
}

impl Listas {
    fn cargar() -> Listas {
        Listas {
            asio: asio::list_drivers(),
            caps: devices::list(false),
            rends: devices::list(true),
            default_out: devices::default_render(),
            apps: apps::lista(),
        }
    }
}

struct App {
    cfg: Config,
    saved: Config,
    prev: Config,
    dirty_at: Option<Instant>,
    l: Listas,
    shm: Option<&'static Shared>,
    alive: (u32, Instant),
    beat: (u32, Instant),
    met_in: Vec<Medidor>,
    met_out: Vec<Medidor>,
    driver_ok: bool,
    aviso: Option<(String, Color32, Instant)>,
    probe_err: Option<String>,
    iconos: HashMap<String, Option<egui::TextureHandle>>,
    apps_at: Instant,
    /// La configuración guardada no se pudo leer (motivo técnico, va en el informe).
    config_perdida: Option<String>,
    /// El usuario ya cerró el aviso de configuración perdida.
    config_perdida_visto: bool,
    /// Búsqueda de versión nueva en curso, y su resultado ("1.2.0").
    busqueda: Option<Receiver<Result<Option<String>, String>>>,
    /// La búsqueda en curso la pidió el usuario (botón en Opciones): avisar también si no hay nada.
    busqueda_manual: bool,
    /// Cuándo se buscó la última versión (se vuelve a buscar cada 3 horas: la app puede
    /// quedar abierta días en segundo plano).
    buscado_at: Instant,
    version_nueva: Option<String>,
    /// Actualización en curso (descarga e instalador).
    actualizando: Option<std::sync::Arc<std::sync::Mutex<actualizar::Estado>>>,
    /// Lo último que se puede deshacer: mensaje, configuración de antes y cuándo pasó.
    deshacer: Option<(String, Config, Instant)>,
    /// Cuándo se guardó por última vez (para mostrar "Guardado").
    guardado_at: Option<Instant>,
    seguir_al_cerrar: bool,
    con_windows: bool,
    /// Ocultar la ventana en el próximo cuadro (al cerrarla, o si se abrió al iniciar Windows).
    ocultar: bool,
    /// Ventana "Guía del DAW" abierta.
    guia: bool,
    /// Idioma elegido en Opciones (None = el de Windows).
    idioma: Option<bool>,
    /// Tema elegido en Opciones (None = el de Windows, Some(true) = oscuro).
    tema: Option<bool>,
    /// Fila abierta con los tres puntos, en cada sección.
    abierta_in: Option<usize>,
    abierta_out: Option<usize>,
    /// Ya se pidió el fondo translúcido a Windows.
    fondo_listo: bool,
}

/// Saturación: el pico llegó a 0 dBFS.
const SATURA: f32 = 0.999;

/// Medidor de un canal: nivel (cae rápido), pico que se queda un momento y marca de saturación.
#[derive(Clone, Copy)]
struct Medidor {
    nivel: f32,
    pico: f32,
    pico_at: Instant,
    saturo: bool,
}

impl Medidor {
    fn nuevo() -> Medidor {
        Medidor { nivel: 0.0, pico: 0.0, pico_at: Instant::now(), saturo: false }
    }

    fn actualizar(&mut self, v: f32) {
        self.nivel = v.max(self.nivel * 0.85);
        if v >= self.pico {
            self.pico = v;
            self.pico_at = Instant::now();
        } else if self.pico_at.elapsed() > Duration::from_millis(1500) {
            self.pico *= 0.92;
        }
        if v >= SATURA {
            self.saturo = true;
        }
    }
}

/// Elige una interfaz razonable la primera vez (evita drivers virtuales o genéricos).
fn elegir_interfaz(lista: &[String]) -> String {
    let generico = ["vb-matrix", "asio4all", "realtek", "voicemeeter", "flexasio", "generic", "thunderbolt"];
    lista
        .iter()
        .find(|n| !generico.iter().any(|g| n.to_lowercase().contains(g)))
        .or(lista.first())
        .cloned()
        .unwrap_or_default()
}

impl App {
    fn new(cc: &eframe::CreationContext, oculta: bool) -> App {
        tema::fuentes(&cc.egui_ctx);
        tema::aplicar(&cc.egui_ctx);
        let primera_vez = config::path().map(|p| !p.exists()).unwrap_or(true);
        let (mut cfg, config_perdida) = config::load_app();
        let primera_vez = primera_vez || config_perdida.is_some();
        let l = Listas::cargar();
        if primera_vez && cfg.interfaz.asio.is_empty() {
            cfg.interfaz.asio = elegir_interfaz(&l.asio);
        }
        let old = Instant::now() - Duration::from_secs(10);
        let mut app = App {
            saved: cfg.clone(),
            prev: cfg.clone(),
            cfg,
            dirty_at: None,
            l,
            shm: shared::get(),
            alive: (0, old),
            beat: (0, old),
            met_in: vec![Medidor::nuevo(); MAX_CH],
            met_out: vec![Medidor::nuevo(); MAX_CH],
            driver_ok: asio::driver_installed(),
            aviso: None,
            probe_err: None,
            iconos: HashMap::new(),
            apps_at: Instant::now(),
            config_perdida,
            config_perdida_visto: false,
            buscado_at: Instant::now(),
            busqueda_manual: false,
            busqueda: Some({
                std::thread::spawn(actualizar::limpiar_descargas);
                actualizar::buscar()
            }),
            version_nueva: None,
            actualizando: None,
            deshacer: None,
            guardado_at: None,
            seguir_al_cerrar: bandeja::seguir_al_cerrar(),
            con_windows: bandeja::con_windows(),
            ocultar: oculta,
            guia: false,
            idioma: idioma::elegido(),
            tema: tema::elegido(),
            abierta_in: None,
            abierta_out: None,
            fondo_listo: false,
        };
        // La configuración predeterminada tiene los nombres en español.
        if primera_vez && !idioma::es() && app.cfg.entrada.len() == 3 && app.cfg.salida.len() == 1 {
            for (f, n) in app.cfg.entrada.iter_mut().zip(["Input 1", "Input 2", "PC audio"]) {
                f.nombre = n.into();
            }
            app.cfg.salida[0].nombre = "Monitors".into();
        }
        if app.cfg.daw.is_empty() {
            app.cfg.daw = adivinar_daw();
        }
        if let Some(s) = app.shm {
            app.alive.0 = s.alive.load(Ordering::Relaxed);
            app.beat.0 = s.heartbeat.load(Ordering::Relaxed);
        }
        app.actualizar_canales();
        if primera_vez {
            app.guardar();
        }
        app
    }

    fn daw_cargado(&self) -> bool {
        self.alive.1.elapsed() < Duration::from_millis(1000)
    }
    fn sonando(&self) -> bool {
        self.beat.1.elapsed() < Duration::from_millis(500)
    }

    fn clave_interfaz(&self) -> String {
        let i = &self.cfg.interfaz;
        format!("{:?}|{}|{}|{}", i.tipo, i.asio, i.entrada_windows, i.salida_windows)
    }

    /// Averigua cuántos canales tiene la interfaz elegida.
    fn actualizar_canales(&mut self) {
        self.probe_err = None;
        let i = &mut self.cfg.interfaz;
        match i.tipo {
            TipoInterfaz::Asio => {
                if i.asio.is_empty() {
                    return;
                }
                // Si el DAW ya la tiene abierta, preguntarle al driver.
                if let Some(s) = self.shm {
                    if self.alive.1.elapsed() < Duration::from_millis(1000)
                        && Shared::get_str(&s.iface_name).starts_with(&format!("Asio|{}|", i.asio))
                    {
                        i.canales_entrada = s.iface_in.load(Ordering::Relaxed) as usize;
                        i.canales_salida = s.iface_out.load(Ordering::Relaxed) as usize;
                        return;
                    }
                }
                match asio::probe_channels(&i.asio) {
                    Ok((a, b)) => {
                        i.canales_entrada = a;
                        i.canales_salida = b;
                    }
                    Err(e) => self.probe_err = Some(tr!(fmt "Couldn't query the interface: {e}", "No pude consultar la interfaz: {e}")),
                }
            }
            TipoInterfaz::Windows => {
                let ch = |l: &[Dev], n: &str| l.iter().find(|d| d.name == n).map(|d| d.channels).unwrap_or(0);
                i.canales_entrada = ch(&self.l.caps, &i.entrada_windows);
                i.canales_salida = ch(&self.l.rends, &i.salida_windows);
            }
        }
    }

    fn guardar(&mut self) {
        match config::save(&self.cfg) {
            Ok(()) => {
                self.saved = self.cfg.clone();
                self.guardado_at = Some(Instant::now());
            }
            Err(e) => self.avisar(tr!(fmt "Couldn't save: {e}", "No pude guardar: {e}"), ROJO),
        }
        self.dirty_at = None;
    }

    /// Cada cuánto redibujar sin que el usuario haga nada. Con sonido, los medidores se mueven
    /// (30 por segundo); sin sonido, basta con revisar el estado de vez en cuando.
    fn cada_cuanto(&self) -> Duration {
        if self.ocultar {
            return Duration::ZERO;
        }
        let medidores = self.met_in.iter().chain(&self.met_out).any(|m| m.nivel > 1e-4 || m.pico > 1e-4);
        if medidores || self.actualizando.is_some() || self.busqueda_manual {
            Duration::from_millis(33)
        } else if self.sonando() || self.dirty_at.is_some() {
            // El DAW suena pero en silencio: revisar seguido, para que el medidor arranque enseguida.
            Duration::from_millis(150)
        } else {
            Duration::from_millis(500)
        }
    }

    /// "Guardado": que se note que cada cambio se guarda solo.
    fn guardado_ui(&self, ui: &mut egui::Ui, p: &tema::Paleta) {
        let reciente = self.guardado_at.is_some_and(|t| t.elapsed() < Duration::from_secs(3));
        let (txt, col) = if self.dirty_at.is_some() {
            (tr!("Saving...", "Guardando..."), p.tenue)
        } else if reciente {
            (tr!("Saved", "Guardado"), p.ok)
        } else {
            (tr!("All saved", "Todo guardado"), p.tenue)
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new(txt).size(12.0).color(col));
            visto_bueno(ui, col);
        })
        .response
        .on_hover_text(tr!("Changes save automatically.", "Los cambios se guardan solos."));
    }

    /// Etiqueta de estado: sonando, detenido, esperando al DAW.
    fn estado_ui(&self, ui: &mut egui::Ui, p: &tema::Paleta) {
        let (txt, col, fondo) = if self.sonando() {
            let s = self.shm.unwrap();
            let sr = s.sample_rate.load(Ordering::Relaxed) as f32 / 1000.0;
            let bs = s.buffer_size.load(Ordering::Relaxed);
            (tr!(fmt "Playing · {sr} kHz · buffer {bs}", "Sonando · {sr} kHz · buffer {bs}"), p.ok, p.ok_fondo)
        } else if self.daw_cargado() {
            (tr!("DAW loaded, stopped", "DAW cargado, detenido").to_string(), p.aviso, p.aviso_fondo)
        } else if !self.driver_ok {
            (tr!("Driver not installed", "Driver no instalado").to_string(), p.peligro, p.aviso_fondo)
        } else {
            (tr!("Waiting for the DAW", "Esperando al DAW").to_string(), p.tenue, p.fila)
        };
        egui::Frame::new().fill(fondo).corner_radius(99).inner_margin(egui::Margin::symmetric(12, 5)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, col);
                ui.label(RichText::new(txt).font(tema::fuerte(12.0)).color(col));
            });
        });
    }

    /// Botón con la interfaz de audio elegida; abre la lista para cambiarla.
    fn interfaz_ui(&mut self, ui: &mut egui::Ui, p: &tema::Paleta) {
        let i = &self.cfg.interfaz;
        let nombre = match i.tipo {
            TipoInterfaz::Asio if i.asio.is_empty() => tr!("Choose your audio interface", "Elige tu interfaz de audio").to_string(),
            TipoInterfaz::Asio => i.asio.clone(),
            TipoInterfaz::Windows => tr!("Windows device (no ASIO)", "Dispositivo de Windows (sin ASIO)").to_string(),
        };
        let (a, b) = (i.canales_entrada, i.canales_salida);
        let canales = tr!(fmt "{a} in · {b} out", "{a} entradas · {b} salidas");
        let mut job = egui::text::LayoutJob::default();
        let fmt = |font: egui::FontId, color: Color32| egui::TextFormat { font_id: font, color, ..Default::default() };
        job.append(&nombre, 0.0, fmt(tema::fuerte(13.5), p.texto));
        job.append(&canales, 10.0, fmt(egui::FontId::proportional(12.0), p.tenue));
        job.append("▾", 8.0, fmt(egui::FontId::proportional(12.0), p.tenue));
        let r = ui
            .add(egui::Button::new(job).min_size(egui::vec2(0.0, 32.0)))
            .on_hover_text(tr!("Your audio interface: click to change it", "Tu interfaz de audio: clic para cambiarla"));
        let id = ui.make_persistent_id("interfaz");
        if r.clicked() {
            ui.memory_mut(|m| m.toggle_popup(id));
        }
        let (mut cambio, mut refrescar) = (false, false);
        egui::popup_below_widget(ui, id, &r, egui::PopupCloseBehavior::CloseOnClick, |ui| {
            ui.set_min_width(320.0);
            ui.label(RichText::new(tr!("Audio interface (ASIO)", "Interfaz de audio (ASIO)")).small().weak());
            let i = &mut self.cfg.interfaz;
            for n in &self.l.asio {
                let sel = i.tipo == TipoInterfaz::Asio && &i.asio == n;
                if ui.selectable_label(sel, n).clicked() && !sel {
                    i.tipo = TipoInterfaz::Asio;
                    i.asio = n.clone();
                    cambio = true;
                }
            }
            ui.separator();
            let sel = i.tipo == TipoInterfaz::Windows;
            if ui.selectable_label(sel, tr!("Use a Windows device (no ASIO)", "Usar un dispositivo de Windows (sin ASIO)")).clicked() && !sel {
                i.tipo = TipoInterfaz::Windows;
                cambio = true;
            }
            ui.separator();
            refrescar = ui.button(tr!("Refresh devices", "Actualizar dispositivos")).clicked();
        });
        if refrescar {
            self.l = Listas::cargar();
            self.driver_ok = asio::driver_installed();
        }
        if cambio || refrescar {
            self.actualizar_canales();
        }
    }

    /// Botón "Opciones" (una tuerca) y su menú.
    fn opciones_ui(&mut self, ui: &mut egui::Ui) {
        let r = ui.add(egui::Button::new("").min_size(egui::vec2(34.0, 30.0))).on_hover_text(tr!("Options", "Opciones"));
        tuerca(ui, r.rect.center(), ui.visuals().text_color());
        let id = ui.make_persistent_id("opciones");
        if r.clicked() {
            ui.memory_mut(|m| m.toggle_popup(id));
        }
        let (mut copiar, mut exportar, mut importar) = (false, false, false);
        egui::popup_below_widget(ui, id, &r, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
            ui.set_width(360.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(
                RichText::new(tr!(
                    "In your DAW, choose the \"Simple Matrix\" ASIO driver.",
                    "En tu DAW, elige el driver ASIO \"Simple Matrix\"."
                ))
                .weak(),
            );
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(tr!("Language:", "Idioma:"));
                for (v, t) in [(None, tr!("Automatic", "Automático")), (Some(false), "English"), (Some(true), "Español")] {
                    if ui.selectable_label(self.idioma == v, t).clicked() && self.idioma != v {
                        self.idioma = v;
                        idioma::elegir(v);
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label(tr!("Theme:", "Tema:"));
                for (v, t) in [(None, tr!("Automatic", "Automático")), (Some(true), tr!("Dark", "Oscuro")), (Some(false), tr!("Light", "Claro"))] {
                    if ui.selectable_label(self.tema == v, t).clicked() && self.tema != v {
                        self.tema = v;
                        tema::elegir(ui.ctx(), v);
                    }
                }
            });
            if ui
                .checkbox(&mut self.con_windows, tr!("Start with Windows", "Abrir al iniciar Windows"))
                .on_hover_text(tr!(
                    "Opens in the background when you turn on the computer.",
                    "Se abre en segundo plano al encender el computador."
                ))
                .changed()
            {
                if let Err(e) = bandeja::set_con_windows(self.con_windows) {
                    self.avisar(e, ROJO);
                    self.con_windows = bandeja::con_windows();
                }
            }
            if ui
                .checkbox(&mut self.seguir_al_cerrar, tr!("Keep running in the background", "Mantener en segundo plano"))
                .on_hover_text(tr!(
                    "Closing the window keeps Simple Matrix in its icon next to the clock.\n\
                     To quit: right-click that icon > Quit.",
                    "Al cerrar la ventana, sigue en el ícono junto al reloj.\n\
                     Para salir: clic derecho en ese ícono > Salir."
                ))
                .changed()
            {
                bandeja::set_seguir_al_cerrar(self.seguir_al_cerrar);
            }
            ui.separator();
            ui.horizontal(|ui| {
                exportar = ui
                    .button(tr!("Export settings", "Exportar configuración"))
                    .on_hover_text(tr!(
                        "Saves your settings to a file, for example to share with a friend.",
                        "Guarda tu configuración en un archivo, por ejemplo para un amigo."
                    ))
                    .clicked();
                importar = ui
                    .button(tr!("Import settings", "Importar configuración"))
                    .on_hover_text(tr!("Loads settings from a file. You can undo it.", "Carga la configuración de un archivo. Puedes deshacerlo."))
                    .clicked();
            });
            ui.horizontal(|ui| {
                if self.busqueda_manual {
                    ui.add_enabled(false, egui::Button::new(tr!("Checking...", "Buscando...")));
                    ui.spinner();
                } else if ui
                    .button(tr!("Check for updates", "Buscar actualizaciones"))
                    .on_hover_text(tr!("Checks now if there's a new version.", "Revisa ahora si hay una versión nueva."))
                    .clicked()
                {
                    self.busqueda_manual = true;
                    self.buscado_at = Instant::now();
                    self.busqueda = Some(actualizar::buscar());
                }
                ui.label(RichText::new(concat!("v", env!("CARGO_PKG_VERSION"))).weak());
            });
            copiar = ui
                .button(tr!("Copy report for help", "Copiar informe para pedir ayuda"))
                .on_hover_text(tr!(
                    "Copies your settings and recent events, to paste in a chat.",
                    "Copia tu configuración y lo último que pasó, para pegarlo en un chat."
                ))
                .clicked();
        });
        if copiar || exportar || importar {
            ui.memory_mut(|m| m.close_popup());
        }
        if copiar {
            ui.ctx().copy_text(self.informe());
            self.avisar(tr!("Report copied. Paste it (Ctrl+V) in the chat.", "Informe copiado. Pégalo (Ctrl+V) en el chat.").into(), VERDE);
        }
        if exportar {
            self.exportar();
        }
        if importar {
            self.importar();
        }
    }

    fn avisar(&mut self, msg: String, color: Color32) {
        self.aviso = Some((msg, color, Instant::now()));
    }

    /// Volumen y mute en vivo.
    fn enviar_volumen(&self) {
        let Some(s) = self.shm else { return };
        for (i, c) in config::expandir(&self.cfg.entrada, true).iter().take(MAX_CH).enumerate() {
            shared::store_f(&s.gain_in[i], c.gain);
        }
        for (i, c) in config::expandir(&self.cfg.salida, false).iter().take(MAX_CH).enumerate() {
            shared::store_f(&s.gain_out[i], c.gain);
        }
        s.gain_gen.fetch_add(1, Ordering::Relaxed);
    }

    fn leer_driver(&mut self) {
        let Some(s) = self.shm else { return };
        let a = s.alive.load(Ordering::Relaxed);
        if a != self.alive.0 {
            self.alive = (a, Instant::now());
        }
        let b = s.heartbeat.load(Ordering::Relaxed);
        if b != self.beat.0 {
            self.beat = (b, Instant::now());
        }
        let sonando = self.sonando();
        for (m, p) in self.met_in.iter_mut().zip(&s.peak_in).chain(self.met_out.iter_mut().zip(&s.peak_out)) {
            m.actualizar(if sonando { shared::take_peak(p) } else { 0.0 });
        }
    }

    /// Lista de aplicaciones con audio (cada 3 s) y sus íconos.
    fn refrescar_apps(&mut self, ctx: &egui::Context) {
        if self.apps_at.elapsed() > Duration::from_secs(3) {
            self.apps_at = Instant::now();
            self.l.apps = apps::lista();
        }
        for a in &self.l.apps {
            if !self.iconos.contains_key(&a.exe) {
                let t = icono_exe(&a.ruta).map(|img| ctx.load_texture(format!("icono-{}", a.exe), img, egui::TextureOptions::LINEAR));
                self.iconos.insert(a.exe.clone(), t);
            }
        }
    }

    /// Texto para pegar en un chat cuando algo no suena: versión, estado, configuración y log.
    fn informe(&self) -> String {
        let mut t = format!("Simple Matrix v{}\n", env!("CARGO_PKG_VERSION"));
        t += &format!("Windows: {}\n", version_windows());
        let si = if self.driver_ok { tr!("yes", "sí") } else { "no" };
        t += &tr!(fmt "Driver installed: {si}\n", "Driver instalado: {si}\n");
        let estado = match self.shm {
            Some(s) if self.sonando() => {
                let (sr, bs) = (s.sample_rate.load(Ordering::Relaxed), s.buffer_size.load(Ordering::Relaxed));
                tr!(fmt "playing in the DAW, {sr} Hz, buffer {bs}", "sonando en el DAW, {sr} Hz, buffer {bs}")
            }
            _ if self.daw_cargado() => tr!("the DAW loaded the driver (stopped)", "el DAW cargó el driver (detenido)").into(),
            _ => tr!("no DAW is using the driver", "ningún DAW usa el driver").into(),
        };
        t += &tr!(fmt "Status: {estado}\n", "Estado: {estado}\n");
        if let Some(s) = self.shm {
            let e = s.error();
            if !e.is_empty() {
                t += &tr!(fmt "Driver notice: {e}\n", "Aviso del driver: {e}\n");
            }
        }
        if self.ruta_pendiente() {
            t += tr!("Changes not applied in the DAW yet\n", "Hay cambios sin aplicar en el DAW\n");
        }
        if let Some(e) = &self.probe_err {
            t += &format!("{e}\n");
        }
        if let Some(e) = &self.config_perdida {
            t += &tr!(
                fmt "Previous settings couldn't be read (kept as config.toml.viejo): {e}\n",
                "La configuración anterior no se pudo leer (quedó en config.toml.viejo): {e}\n"
            );
        }
        t += &format!("ASIO drivers: {}\n", self.l.asio.join(", "));
        let nombres = |l: &[Dev]| l.iter().map(|d| d.name.as_str()).collect::<Vec<_>>().join(", ");
        let (caps, rends) = (nombres(&self.l.caps), nombres(&self.l.rends));
        t += &tr!(fmt "Windows inputs: {caps}\n", "Entradas de Windows: {caps}\n");
        t += &tr!(fmt "Windows outputs: {rends}\n", "Salidas de Windows: {rends}\n");
        let cfg = config::to_text(&self.cfg);
        t += &format!("\n--- config.toml ---\n{cfg}");
        let log = config::dir().and_then(|d| std::fs::read_to_string(d.join("log.txt")).ok()).unwrap_or_default();
        let lineas: Vec<&str> = log.trim_start_matches('\u{feff}').lines().collect();
        t += tr!("\n--- log.txt (last lines) ---\n", "\n--- log.txt (últimas líneas) ---\n");
        if lineas.is_empty() {
            t += tr!("(empty)\n", "(vacío)\n");
        }
        for l in &lineas[lineas.len().saturating_sub(40)..] {
            t += l;
            t += "\n";
        }
        t
    }

    fn exportar(&mut self) {
        let nombre = tr!("Simple Matrix - settings.toml", "Simple Matrix - configuración.toml");
        let Some(destino) = archivo::elegir_destino(nombre) else { return };
        let d = destino.display();
        match config::exportar(&self.cfg, &destino) {
            Ok(()) => self.avisar(tr!(fmt "Settings saved to {d}", "Configuración guardada en {d}"), VERDE),
            Err(e) => self.avisar(tr!(fmt "Couldn't save the file: {e}", "No pude guardar el archivo: {e}"), ROJO),
        }
    }

    fn importar(&mut self) {
        let Some(origen) = archivo::elegir_origen() else { return };
        let txt = match std::fs::read_to_string(&origen) {
            Ok(t) => t,
            Err(e) => return self.avisar(tr!(fmt "Couldn't open the file: {e}", "No pude abrir el archivo: {e}"), ROJO),
        };
        match config::importar(&txt, &self.cfg, &self.l.asio) {
            Err(e) => self.avisar(e, ROJO),
            Ok((nueva, mut avisos)) => {
                let antes = std::mem::replace(&mut self.cfg, nueva);
                if antes.interfaz != self.cfg.interfaz {
                    self.actualizar_canales();
                }
                // Dispositivos de Windows que no están en esta PC.
                let faltan = self
                    .cfg
                    .entrada
                    .iter()
                    .map(|f| (f, true))
                    .chain(self.cfg.salida.iter().map(|f| (f, false)))
                    .filter(|(f, entrada)| {
                        let lista = match f.tipo {
                            Tipo::Dispositivo if *entrada => &self.l.caps,
                            Tipo::Dispositivo | Tipo::Windows => &self.l.rends,
                            _ => return false,
                        };
                        !f.dispositivo.is_empty() && !lista.iter().any(|d| d.name == f.dispositivo)
                    })
                    .count();
                if faltan > 0 {
                    avisos.push(tr!(
                        fmt "{faltan} row(s) use devices that aren't on this PC: choose them again.",
                        "{faltan} fila(s) usan dispositivos que no están en esta PC: elígelos de nuevo."
                    ));
                }
                let nombre = origen.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.deshacer = Some((tr!(fmt "You imported \"{nombre}\".", "Importaste \"{nombre}\"."), antes, Instant::now()));
                let color = if avisos.is_empty() { VERDE } else { AMARILLO };
                let msg = if avisos.is_empty() { tr!("Settings imported.", "Configuración importada.").to_string() } else { avisos.join(" ") };
                self.avisar(msg, color);
            }
        }
    }

    fn ruta_pendiente(&self) -> bool {
        let Some(s) = self.shm else { return false };
        let h = s.routing_hash.load(Ordering::Relaxed);
        self.daw_cargado() && h != 0 && h != self.cfg.routing_hash()
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if self.cfg != self.saved {
            let _ = config::save(&self.cfg);
        }
    }
}

// ---------------------------------------------------------------------------
// Dibujo

/// Por ejemplo "Windows 10 Pro 22H2 (compilación 19045)".
fn version_windows() -> String {
    let k = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let Ok(k) = k else { return "?".into() };
    let leer = |n: &str| k.get_value::<String, _>(n).unwrap_or_default();
    let build = leer("CurrentBuild");
    let mut nombre = leer("ProductName");
    // Windows 11 sigue diciendo "Windows 10" en el registro.
    if build.parse::<u32>().unwrap_or(0) >= 22000 {
        nombre = nombre.replacen("Windows 10", "Windows 11", 1);
    }
    format!("{nombre} {} (build {build})", leer("DisplayVersion"))
}

fn abrir_link(url: &str) {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(url), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

fn abrir_carpeta() {
    if let Some(d) = config::dir() {
        let _ = std::process::Command::new("explorer.exe").arg(d).spawn();
    }
}

fn texto_ruta(f: &Fila, entrada: bool, l: &Listas) -> String {
    let lista = if f.tipo == Tipo::Dispositivo && entrada { &l.caps } else { &l.rends };
    let falta = !f.dispositivo.is_empty() && !lista.iter().any(|d| d.name == f.dispositivo);
    let dev = &f.dispositivo;
    let dev = if falta { tr!(fmt "{dev} (disconnected)", "{dev} (desconectado)") } else { dev.clone() };
    match f.tipo {
        Tipo::Interfaz => format!("{} · {}", tr!("Interface", "Interfaz"), nombre_canales(entrada, f.estereo, f.canal)),
        _ if f.dispositivo.is_empty() => tr!("Choose...", "Elige...").into(),
        Tipo::Dispositivo if entrada => tr!(fmt "Mic · {dev}", "Micrófono · {dev}"),
        Tipo::Dispositivo => format!("Windows · {dev}"),
        Tipo::Windows => tr!(fmt "PC audio · {dev}", "Sonido de la PC · {dev}"),
        Tipo::App => match l.apps.iter().find(|a| a.exe == f.dispositivo) {
            Some(a) => format!("{} · {}", tr!("App", "Aplicación"), a.nombre),
            None => {
                let n = nombre_exe(&f.dispositivo);
                tr!(fmt "App · {n} (closed)", "Aplicación · {n} (cerrada)")
            }
        },
        Tipo::Nada => tr!("None", "Nada").into(),
    }
}

/// "Input 3", "Outputs 1-2"...
fn nombre_canales(entrada: bool, estereo: bool, c: usize) -> String {
    let d = c + 1;
    match (entrada, estereo) {
        (true, true) => tr!(fmt "Inputs {c}-{d}", "Entradas {c}-{d}"),
        (true, false) => tr!(fmt "Input {c}", "Entrada {c}"),
        (false, true) => tr!(fmt "Outputs {c}-{d}", "Salidas {c}-{d}"),
        (false, false) => tr!(fmt "Output {c}", "Salida {c}"),
    }
}

/// "chrome.exe" -> "Chrome"
fn nombre_exe(exe: &str) -> String {
    let b = exe.strip_suffix(".exe").unwrap_or(exe);
    let mut c = b.chars();
    c.next().map(|p| p.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn nombre_app(exe: &str, l: &Listas) -> String {
    l.apps.iter().find(|a| a.exe == exe).map(|a| a.nombre.clone()).unwrap_or_else(|| nombre_exe(exe))
}

type Iconos = HashMap<String, Option<egui::TextureHandle>>;

/// Ícono del ejecutable (32x32) como imagen para egui.
fn icono_exe(ruta: &str) -> Option<egui::ColorImage> {
    use windows::core::HSTRING;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};
    unsafe {
        let mut info = SHFILEINFOW::default();
        let r = SHGetFileInfoW(
            &HSTRING::from(ruta),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if r == 0 || info.hIcon.is_invalid() {
            return None;
        }
        let mut ii = ICONINFO::default();
        let ok = GetIconInfo(info.hIcon, &mut ii).is_ok();
        let n = 32usize;
        let mut px = vec![0u8; n * n * 4];
        if ok {
            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = n as i32;
            bmi.bmiHeader.biHeight = -(n as i32);
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            let dc = GetDC(None);
            let mut b2 = bmi;
            GetDIBits(dc, ii.hbmColor, 0, n as u32, Some(px.as_mut_ptr() as *mut _), &mut b2, DIB_RGB_COLORS);
            if !px.chunks(4).any(|c| c[3] != 0) {
                // Ícono viejo sin transparencia: usar la máscara.
                let mut m = vec![0u8; n * n * 4];
                let mut b3 = bmi;
                GetDIBits(dc, ii.hbmMask, 0, n as u32, Some(m.as_mut_ptr() as *mut _), &mut b3, DIB_RGB_COLORS);
                for (p, k) in px.chunks_mut(4).zip(m.chunks(4)) {
                    p[3] = if k[0] == 0 { 255 } else { 0 };
                }
            }
            ReleaseDC(None, dc);
            let _ = DeleteObject(ii.hbmColor);
            let _ = DeleteObject(ii.hbmMask);
        }
        let _ = DestroyIcon(info.hIcon);
        if !ok {
            return None;
        }
        for p in px.chunks_mut(4) {
            p.swap(0, 2);
        }
        Some(egui::ColorImage::from_rgba_unmultiplied([n, n], &px))
    }
}

impl eframe::App for App {
    /// Transparente: el fondo lo pintan los paneles (con algo de transparencia si Windows lo permite).
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.cfg != self.saved {
            self.guardar();
        }
        bandeja::quitar();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Versión nueva: al abrir y cada 3 horas, también en segundo plano.
        if self.busqueda.is_none()
            && self.version_nueva.is_none()
            && self.buscado_at.elapsed() > Duration::from_secs(3 * 3600)
        {
            self.buscado_at = Instant::now();
            self.busqueda = Some(actualizar::buscar());
        }
        let recibido = self.busqueda.as_ref().and_then(|rx| rx.try_recv().ok());
        {
            if let Some(r) = recibido {
                if self.busqueda_manual {
                    let actual = env!("CARGO_PKG_VERSION");
                    match &r {
                        Ok(None) => self.avisar(
                            tr!(fmt "You have the latest version ({actual}).", "Tienes la última versión ({actual})."),
                            VERDE,
                        ),
                        Err(_) => self.avisar(
                            tr!(
                                "Couldn't check for updates. Check your internet connection.",
                                "No pude buscar actualizaciones. Revisa tu conexión a internet."
                            )
                            .into(),
                            AMARILLO,
                        ),
                        Ok(Some(_)) => {}
                    }
                }
                self.busqueda_manual = false;
                let v = r.ok().flatten();
                if let (Some(n), true) = (&v, bandeja::en_segundo_plano() || self.ocultar) {
                    bandeja::globo(
                        &tr!(fmt "New version of Simple Matrix ({n})", "Hay una versión nueva de Simple Matrix ({n})"),
                        tr!("Click here and press \"Update now\".", "Haz clic aquí y presiona \"Actualizar ahora\"."),
                    );
                }
                self.version_nueva = v;
                self.busqueda = None;
            }
        }
        // En segundo plano (ventana minimizada y escondida, ver bandeja.rs): dibujar lo mínimo.
        if bandeja::en_segundo_plano() {
            ctx.request_repaint_after(Duration::from_secs(1));
            return;
        }
        // Abierta al iniciar Windows: eframe muestra la ventana después del primer cuadro;
        // esconderla en cuanto se vea.
        if self.ocultar && bandeja::ventana_visible() {
            self.ocultar = false;
            bandeja::ocultar_ventana();
            ctx.request_repaint_after(Duration::from_secs(1));
            return;
        }
        // Cerrar la ventana: mantener en segundo plano, salvo que se pida salir de verdad.
        if ctx.input(|i| i.viewport().close_requested()) && self.seguir_al_cerrar && !bandeja::saliendo() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.ocultar = true;
            if self.cfg != self.saved {
                self.guardar();
            }
            if !bandeja::globo_visto() {
                bandeja::globo(
                    tr!("Simple Matrix is still running", "Simple Matrix sigue en segundo plano"),
                    tr!(
                        "It keeps working from this icon next to the clock. To quit: right-click the icon > Quit.",
                        "Sigue funcionando en este ícono junto al reloj. Para salir: clic derecho en el ícono > Salir."
                    ),
                );
                bandeja::marcar_globo_visto();
            }
        }
        self.leer_driver();
        self.refrescar_apps(ctx);
        ctx.request_repaint_after(self.cada_cuanto());
        // Fondo translúcido: se pide una vez, cuando la ventana ya existe.
        if !self.fondo_listo {
            if let Some(h) = bandeja::ventana_principal() {
                self.fondo_listo = true;
                if tema::fondo_translucido(h) {
                    tema::aplicar(ctx);
                }
            }
        }
        let p = tema::paleta(ctx.style().visuals.dark_mode);

        // ---- Barra superior
        let marco_arriba = egui::Frame::new().fill(p.panel).inner_margin(egui::Margin::symmetric(16, 10));
        egui::TopBottomPanel::top("estado").frame(marco_arriba).show_separator_line(false).show(ctx, |ui| {
            // La barra hace de barra de título: arrastrar mueve la ventana, doble clic la maximiza.
            // Va primero, así los botones que se dibujan encima reciben sus propios clics.
            let barra = egui::Rect::from_min_size(ui.max_rect().min - egui::vec2(16.0, 10.0), egui::vec2(ui.max_rect().width() + 32.0, 52.0));
            let arrastre = ui.interact(barra, egui::Id::new("barra_titulo"), egui::Sense::click_and_drag());
            if arrastre.drag_started_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            if arrastre.double_clicked() {
                let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
            }
            ui.horizontal(|ui| {
                logo(ui, &p);
                ui.label(RichText::new("Simple Matrix").font(tema::fuerte(17.0)));
                ui.label(RichText::new(concat!("v", env!("CARGO_PKG_VERSION"))).size(12.0).weak());
                ui.add_space(6.0);
                self.interfaz_ui(ui, &p);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    controles_ventana(ui, &p);
                    ui.add_space(6.0);
                    self.opciones_ui(ui);
                    if ui
                        .add(egui::Button::new(tr!("DAW setup guide", "Guía para tu DAW")).selected(self.guia))
                        .on_hover_text(tr!(
                            "Step by step: how to set up REAPER, Studio One or another DAW.",
                            "Paso a paso: cómo configurar REAPER, Studio One u otro DAW."
                        ))
                        .clicked()
                    {
                        self.guia = !self.guia;
                    }
                    self.estado_ui(ui, &p);
                    self.guardado_ui(ui, &p);
                });
            });
            if self.cfg.interfaz.tipo == TipoInterfaz::Windows {
                let mut cambio = false;
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let i = &mut self.cfg.interfaz;
                    for (titulo, valor, lista, salt) in [
                        (tr!("Input:", "Entrada:"), &mut i.entrada_windows, &self.l.caps, "win_in"),
                        (tr!("Output:", "Salida:"), &mut i.salida_windows, &self.l.rends, "win_out"),
                    ] {
                        ui.label(RichText::new(titulo).weak());
                        let txt = if valor.is_empty() { tr!("Choose...", "Elige...").to_string() } else { valor.clone() };
                        egui::ComboBox::from_id_salt(salt).width(260.0).selected_text(txt).show_ui(ui, |ui| {
                            for d in lista {
                                if ui.selectable_label(*valor == d.name, &d.name).clicked() && *valor != d.name {
                                    *valor = d.name.clone();
                                    cambio = true;
                                }
                            }
                        });
                    }
                    ui.label(
                        RichText::new(tr!(
                            "Adds about 20-30 ms of latency. Use ASIO (or ASIO4ALL) if you can.",
                            "Agrega unos 20-30 ms de latencia. Si puedes, usa ASIO (o ASIO4ALL)."
                        ))
                        .size(12.0)
                        .color(p.aviso),
                    );
                });
                if cambio {
                    self.actualizar_canales();
                }
            }
            if let Some(e) = &self.probe_err {
                ui.label(RichText::new(e).color(p.aviso));
            }
            if let Some(s) = self.shm {
                let e = s.error();
                if !e.is_empty() && self.daw_cargado() {
                    ui.label(RichText::new(tr!(fmt "Driver notice: {e}", "Aviso del driver: {e}")).color(p.aviso));
                }
            }
            let mut entendido = false;
            if self.config_perdida.is_some() && !self.config_perdida_visto {
                ui.add_space(6.0);
                banner(ui, p.aviso_fondo, |ui| {
                    ui.label(
                        RichText::new(tr!(
                            "Couldn't read your previous settings, so this is a fresh start. \
                             The old file was kept as config.toml.viejo.",
                            "No pude leer tu configuración anterior, así que empecé una nueva. \
                             La anterior quedó como config.toml.viejo."
                        ))
                        .color(p.aviso),
                    );
                    if ui.button(tr!("Open folder", "Abrir carpeta")).clicked() {
                        abrir_carpeta();
                    }
                    entendido = ui.button(tr!("OK", "Entendido")).clicked();
                });
            }
            if entendido {
                self.config_perdida_visto = true;
            }
            let (mut cerrar, mut empezar, mut salir) = (false, false, false);
            if let Some(v) = &self.version_nueva {
                let estado = self.actualizando.as_ref().map(|e| e.lock().unwrap().clone());
                let daw = self.daw_cargado();
                ui.add_space(6.0);
                banner(ui, p.ok_fondo, |ui| match estado {
                    None => {
                        ui.label(RichText::new(tr!(fmt "New version available ({v}).", "Hay una versión nueva ({v}).")).color(p.ok));
                        if daw {
                            ui.add_enabled(false, egui::Button::new(tr!("Update now", "Actualizar ahora")));
                            ui.label(RichText::new(tr!("Close the DAW to update.", "Cierra el DAW para actualizar.")).color(p.aviso));
                        } else {
                            empezar = ui
                                .button(RichText::new(tr!("Update now", "Actualizar ahora")).font(tema::fuerte(13.5)))
                                .on_hover_text(tr!(
                                    "Windows will ask for permission: answer \"Yes\". Your settings are kept.",
                                    "Windows te pedirá permiso: responde \"Sí\". Tu configuración se mantiene."
                                ))
                                .clicked();
                        }
                        cerrar = ui.button(tr!("Not now", "Ahora no")).clicked();
                    }
                    Some(actualizar::Estado::Descargando { hecho, total }) => {
                        ui.label(RichText::new(tr!(fmt "Downloading version {v}...", "Descargando la versión {v}...")).color(p.ok));
                        let mb = hecho as f32 / 1_048_576.0;
                        let barra = match total {
                            Some(t) if t > 0 => {
                                let tmb = t as f32 / 1_048_576.0;
                                egui::ProgressBar::new(hecho as f32 / t as f32).text(tr!(fmt "{mb:.1} of {tmb:.1} MB", "{mb:.1} de {tmb:.1} MB"))
                            }
                            _ => egui::ProgressBar::new(0.0).text(format!("{mb:.1} MB")).animate(true),
                        };
                        ui.add(barra.desired_width(220.0));
                    }
                    Some(actualizar::Estado::Abriendo) => {
                        ui.label(
                            RichText::new(tr!("Windows will ask for permission: answer \"Yes\".", "Windows te pedirá permiso: responde \"Sí\"."))
                                .color(p.ok),
                        );
                    }
                    Some(actualizar::Estado::Instalando) => {
                        ui.label(
                            RichText::new(tr!("Installing... Simple Matrix will restart.", "Instalando... Simple Matrix se vuelve a abrir sola."))
                                .color(p.ok),
                        );
                        salir = true;
                    }
                    Some(actualizar::Estado::Error(m)) => {
                        ui.label(RichText::new(m).color(p.aviso));
                        empezar = ui.button(tr!("Retry", "Reintentar")).clicked();
                        if ui.button(tr!("Download in browser", "Descargar con el navegador")).clicked() {
                            abrir_link(&actualizar::link_descarga());
                        }
                        cerrar = ui.button(tr!("Not now", "Ahora no")).clicked();
                    }
                });
                if empezar {
                    self.actualizando = Some(actualizar::actualizar(v.clone()));
                }
            }
            if cerrar {
                self.version_nueva = None;
                self.actualizando = None;
            }
            if salir {
                // Cerrar para que el instalador pueda reemplazar SimpleMatrix.exe.
                self.guardar();
                bandeja::salir_de_verdad();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });

        // ---- Barra inferior: solo aparece si hay algo que avisar.
        let hay_aviso = self.aviso.as_ref().is_some_and(|(_, _, t)| t.elapsed() < Duration::from_secs(5));
        let hay_deshacer = self.deshacer.as_ref().is_some_and(|(_, _, t)| t.elapsed() < Duration::from_secs(10));
        let abajo = self.ruta_pendiente() || !self.driver_ok || hay_aviso || hay_deshacer;
        let marco_abajo = egui::Frame::new().fill(p.panel).inner_margin(egui::Margin::symmetric(16, 8));
        egui::TopBottomPanel::bottom("ayuda").frame(marco_abajo).show_separator_line(false).show_animated(ctx, abajo, |ui| {
            if self.ruta_pendiente() {
                let mut aplicar = false;
                banner(ui, p.aviso_fondo, |ui| {
                    ui.label(
                        RichText::new(tr!(
                            "You changed channels or routes: the DAW has to restart its audio.",
                            "Cambiaste canales o rutas: el DAW tiene que reiniciar el audio."
                        ))
                        .color(p.aviso),
                    );
                    aplicar = ui.button(RichText::new(tr!("Apply in the DAW", "Aplicar en el DAW")).font(tema::fuerte(13.5))).clicked();
                });
                if aplicar {
                    self.guardar();
                    if let Some(s) = self.shm {
                        s.set_error("");
                        s.reset_request.store(1, Ordering::Release);
                    }
                    self.avisar(tr!("Sent to the DAW.", "Pedido enviado al DAW.").into(), VERDE);
                }
            }
            if !self.driver_ok {
                ui.label(
                    RichText::new(tr!(
                        "The driver isn't installed. Run the Simple Matrix installer again.",
                        "El driver no está instalado. Vuelve a ejecutar el instalador de Simple Matrix."
                    ))
                    .color(p.peligro),
                );
            }
            if let Some((m, c, t)) = &self.aviso {
                if t.elapsed() < Duration::from_secs(5) {
                    ui.label(RichText::new(m).color(tono(*c, &p)));
                }
            }
            let mut volver = false;
            if let Some((m, _, t)) = &self.deshacer {
                if t.elapsed() < Duration::from_secs(10) {
                    ui.horizontal(|ui| {
                        ui.label(m);
                        volver = ui.button(RichText::new(tr!("Undo", "Deshacer")).font(tema::fuerte(13.5))).clicked();
                    });
                }
            }
            if volver {
                if let Some((_, antes, _)) = self.deshacer.take() {
                    let otra_interfaz = antes.interfaz != self.cfg.interfaz;
                    self.cfg = antes;
                    if otra_interfaz {
                        self.actualizar_canales();
                    }
                }
            }
        });

        // ---- Contenido: entrada y salida del DAW, lado a lado si cabe.
        egui::CentralPanel::default().frame(egui::Frame::new().fill(p.fondo).inner_margin(16)).show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let antes = self.cfg.clone();
                let ancho = ui.available_width();
                let dos = ancho >= 940.0;
                let s_in = vista::Seccion {
                    id: "entradas",
                    titulo: tr!("DAW input", "Entrada al DAW"),
                    sub: tr!("Each row is an input in your DAW", "Cada fila es una entrada en tu DAW"),
                    entrada: true,
                    n_iface: self.cfg.interfaz.canales_entrada,
                    angosta: false,
                };
                let s_out = vista::Seccion {
                    id: "salidas",
                    titulo: tr!("DAW output", "Salida del DAW"),
                    sub: tr!("The master is 1-2", "El máster es la 1-2"),
                    entrada: false,
                    n_iface: self.cfg.interfaz.canales_salida,
                    angosta: dos,
                };
                let (mut p_in, mut p_out) = (vista::Pedidos::default(), vista::Pedidos::default());
                let (cfg, l, iconos) = (&mut self.cfg, &self.l, &self.iconos);
                let (met_in, met_out) = (&mut self.met_in, &mut self.met_out);
                let (ab_in, ab_out) = (&mut self.abierta_in, &mut self.abierta_out);
                if dos {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;
                        let iz = ((ancho - 14.0) * 0.6).floor();
                        ui.vertical(|ui| {
                            ui.set_width(iz);
                            p_in = vista::seccion(ui, &s_in, &mut cfg.entrada, l, met_in, iconos, ab_in);
                        });
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width());
                            p_out = vista::seccion(ui, &s_out, &mut cfg.salida, l, met_out, iconos, ab_out);
                        });
                    });
                } else {
                    p_in = vista::seccion(ui, &s_in, &mut cfg.entrada, l, met_in, iconos, ab_in);
                    ui.add_space(14.0);
                    p_out = vista::seccion(ui, &s_out, &mut cfg.salida, l, met_out, iconos, ab_out);
                }

                let mut quitadas = vec![];
                quitadas.extend(p_in.quitada.map(|(_, n)| n));
                if let Some((q, nombre)) = p_out.quitada {
                    quitadas.push(nombre);
                    // Corregir los envíos elegidos a mano.
                    for f in self.cfg.entrada.iter_mut() {
                        if let Some(v) = &mut f.envios {
                            v.retain(|&j| j != q);
                            for j in v.iter_mut() {
                                if *j > q {
                                    *j -= 1;
                                }
                            }
                        }
                    }
                }
                if let Some(nombre) = quitadas.first() {
                    let nombre = if nombre.trim().is_empty() { tr!("a row", "una fila").to_string() } else { format!("\"{nombre}\"") };
                    self.deshacer = Some((tr!(fmt "You removed {nombre}.", "Quitaste {nombre}."), antes, Instant::now()));
                }
                if let Some(id) = p_in.usar_salida {
                    match devices::set_default_render(&id) {
                        Ok(()) => self.avisar(tr!("Done: Windows sound now goes into the DAW.", "Listo: ahora el sonido de Windows entra al DAW.").into(), VERDE),
                        Err(e) => self.avisar(e, ROJO),
                    }
                    self.l.default_out = devices::default_render();
                }
            });
        });

        bordes_ventana(ctx, &p);

        // ---- Guía del DAW (oculta hasta que se pide con el botón de arriba)
        if self.guia {
            let l = &self.l;
            let nombre_app = |exe: &str| nombre_app(exe, l);
            let mut abierta = true;
            egui::Window::new(tr!("DAW setup guide", "Guía para tu DAW"))
                .id(egui::Id::new("guia"))
                .open(&mut abierta)
                .collapsible(false)
                .resizable(true)
                .default_size([980.0, 560.0])
                .default_pos(ctx.screen_rect().left_top() + egui::vec2(40.0, 90.0))
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        guia::mostrar(ui, &mut self.cfg, &nombre_app);
                    });
                });
            self.guia = abierta;
        }

        // ---- Guardar y enviar cambios
        if self.cfg != self.prev {
            self.enviar_volumen();
            self.prev = self.cfg.clone();
            self.dirty_at = Some(Instant::now());
        }
        if self.dirty_at.is_some_and(|t| t.elapsed() > Duration::from_millis(500)) {
            self.guardar();
        }
        // Si el DAW usa otra configuración de interfaz, tomar sus canales.
        if self.daw_cargado() {
            if let Some(s) = self.shm {
                if Shared::get_str(&s.iface_name) == self.clave_interfaz() {
                    let (a, b) = (s.iface_in.load(Ordering::Relaxed) as usize, s.iface_out.load(Ordering::Relaxed) as usize);
                    let i = &mut self.cfg.interfaz;
                    if (a, b) != (i.canales_entrada, i.canales_salida) && (a, b) != (0, 0) {
                        i.canales_entrada = a;
                        i.canales_salida = b;
                    }
                }
            }
        }
    }
}

/// El logo: una matriz de 3x3 con la diagonal encendida.
fn logo(ui: &mut egui::Ui, p: &tema::Paleta) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 8.0, p.acento);
    let celda = 4.0;
    let paso = 5.5;
    let inicio = r.center() - egui::vec2(paso, paso);
    for f in 0..3 {
        for c in 0..3 {
            let centro = inicio + egui::vec2(c as f32 * paso, f as f32 * paso);
            let a = if f == c { 255 } else { 110 };
            ui.painter().rect_filled(
                egui::Rect::from_center_size(centro, egui::vec2(celda, celda)),
                1.0,
                Color32::from_rgba_unmultiplied(255, 255, 255, a),
            );
        }
    }
}

/// Minimizar, maximizar y cerrar (dibujados), de derecha a izquierda.
fn controles_ventana(ui: &mut egui::Ui, p: &tema::Paleta) {
    use egui::{pos2, vec2, Sense, Stroke, ViewportCommand};
    let max = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
    let col = p.texto;
    let boton = |ui: &mut egui::Ui, cerrar: bool, tip: &str| {
        let (r, resp) = ui.allocate_exact_size(vec2(38.0, 30.0), Sense::click());
        if resp.hovered() {
            let fondo = if cerrar { Color32::from_rgb(196, 43, 28) } else { ui.visuals().widgets.hovered.bg_fill };
            ui.painter().rect_filled(r, 6.0, fondo);
        }
        let c = if cerrar && resp.hovered() { Color32::WHITE } else { col };
        (r.center(), c, resp.on_hover_text(tip))
    };
    let s = |c| Stroke::new(1.2_f32, c);
    // Cerrar
    let (m, c, r) = boton(ui, true, tr!("Close", "Cerrar"));
    ui.painter().line_segment([m + vec2(-5.0, -5.0), m + vec2(5.0, 5.0)], s(c));
    ui.painter().line_segment([m + vec2(-5.0, 5.0), m + vec2(5.0, -5.0)], s(c));
    if r.clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
    }
    // Maximizar / restaurar
    let (m, c, r) = boton(ui, false, if max { tr!("Restore", "Restaurar") } else { tr!("Maximize", "Maximizar") });
    if max {
        ui.painter().rect_stroke(egui::Rect::from_center_size(m + vec2(-1.5, 1.5), vec2(8.0, 8.0)), 1.0, s(c), egui::StrokeKind::Middle);
        ui.painter().line(vec![m + vec2(-2.0, -4.5), m + vec2(4.5, -4.5), m + vec2(4.5, 2.0)], s(c));
    } else {
        ui.painter().rect_stroke(egui::Rect::from_center_size(m, vec2(10.0, 10.0)), 1.0, s(c), egui::StrokeKind::Middle);
    }
    if r.clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max));
    }
    // Minimizar
    let (m, c, r) = boton(ui, false, tr!("Minimize", "Minimizar"));
    ui.painter().line_segment([pos2(m.x - 5.0, m.y), pos2(m.x + 5.0, m.y)], s(c));
    if r.clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
    }
}

/// Sin la barra de Windows, los bordes para cambiar el tamaño los maneja la ventana, y se
/// dibuja una línea fina alrededor para que se distinga del escritorio.
fn bordes_ventana(ctx: &egui::Context, p: &tema::Paleta) {
    use egui::{CursorIcon as C, ResizeDirection as D};
    let pantalla = ctx.screen_rect();
    let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    if !max {
        ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("borde")))
            .rect_stroke(pantalla, 0.0, egui::Stroke::new(1.0_f32, p.borde), egui::StrokeKind::Inside);
    }
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    if max {
        return;
    }
    let g = 6.0;
    let (iz, de) = (pos.x - pantalla.left() < g, pantalla.right() - pos.x < g);
    let (ar, ab) = (pos.y - pantalla.top() < g, pantalla.bottom() - pos.y < g);
    let dir = match (iz, de, ar, ab) {
        (true, _, true, _) => Some((D::NorthWest, C::ResizeNorthWest)),
        (_, true, true, _) => Some((D::NorthEast, C::ResizeNorthEast)),
        (true, _, _, true) => Some((D::SouthWest, C::ResizeSouthWest)),
        (_, true, _, true) => Some((D::SouthEast, C::ResizeSouthEast)),
        (true, ..) => Some((D::West, C::ResizeWest)),
        (_, true, ..) => Some((D::East, C::ResizeEast)),
        (_, _, true, _) => Some((D::North, C::ResizeNorth)),
        (.., true) => Some((D::South, C::ResizeSouth)),
        _ => None,
    };
    if let Some((d, c)) = dir {
        ctx.set_cursor_icon(c);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(d));
        }
    }
}

/// Franja de aviso (versión nueva, cambios sin aplicar...).
fn banner(ui: &mut egui::Ui, fondo: Color32, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(fondo).corner_radius(8).inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(add);
    });
}

/// Los colores de aviso guardados (VERDE, AMARILLO, ROJO) en el tema actual.
fn tono(c: Color32, p: &tema::Paleta) -> Color32 {
    match c {
        VERDE => p.ok,
        AMARILLO => p.aviso,
        ROJO => p.peligro,
        c => c,
    }
}

/// Un visto bueno dibujado (el símbolo de la fuente se ve como un cuadrado).
fn visto_bueno(ui: &mut egui::Ui, col: Color32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
    let p = |x: f32, y: f32| r.left_top() + egui::vec2(x, y);
    ui.painter().line(vec![p(1.5, 6.5), p(4.5, 9.5), p(10.5, 2.5)], egui::Stroke::new(2.0_f32, col));
}

/// Una tuerca dibujada (para el botón "Opciones").
fn tuerca(ui: &egui::Ui, c: egui::Pos2, col: Color32) {
    let p = ui.painter();
    p.circle_filled(c, 5.2, col);
    // Ocho dientes, cada uno un cuadrilátero (convexo) girado.
    for i in 0..8 {
        let a = i as f32 / 8.0 * std::f32::consts::TAU;
        let (d, n) = (egui::vec2(a.cos(), a.sin()), egui::vec2(-a.sin(), a.cos()));
        let diente = vec![c + d * 4.0 - n * 1.6, c + d * 7.2 - n * 1.3, c + d * 7.2 + n * 1.3, c + d * 4.0 + n * 1.6];
        p.add(egui::Shape::convex_polygon(diente, col, egui::Stroke::NONE));
    }
    p.circle_filled(c, 2.3, ui.visuals().widgets.inactive.weak_bg_fill);
}
