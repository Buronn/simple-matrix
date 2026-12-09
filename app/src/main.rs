//! Simple Matrix: ventana para configurar el driver.
#![windows_subsystem = "windows"]

mod actualizar;
mod archivo;
mod bandeja;
mod guia;
mod icono;
use guia::adivinar_daw;

use common::apps;
use common::asio;
use common::config::{self, Config, Fila, Tipo, TipoInterfaz};
use common::devices::{self, Dev};
use common::shared::{self, Shared, MAX_CH};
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
            .with_icon(icono()),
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
    busqueda: Option<Receiver<Option<String>>>,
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
        cc.egui_ctx.set_zoom_factor(1.1);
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
        };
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
                    Err(e) => self.probe_err = Some(format!("No pude consultar la interfaz: {e}")),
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
            Err(e) => self.avisar(format!("No pude guardar: {e}"), ROJO),
        }
        self.dirty_at = None;
    }

    /// "Todo guardado": que se note que cada cambio se guarda solo.
    fn guardado_ui(&self, ui: &mut egui::Ui) {
        let reciente = self.guardado_at.is_some_and(|t| t.elapsed() < Duration::from_secs(3));
        let (txt, col) = if self.dirty_at.is_some() {
            ("Guardando...", Color32::GRAY)
        } else if reciente {
            ("Guardado", VERDE)
        } else {
            ("Todo guardado", Color32::GRAY)
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            visto_bueno(ui, col);
            ui.label(RichText::new(txt).color(col));
        })
        .response
        .on_hover_text("Cada cambio se guarda solo, al instante. No hace falta un botón \"Guardar\".");
    }

    /// Botón "Opciones" (con una tuerca) y su menú.
    fn opciones_ui(&mut self, ui: &mut egui::Ui) {
        let r = ui.add(egui::Button::new("        Opciones"));
        tuerca(ui, egui::pos2(r.rect.left() + 12.0, r.rect.center().y), ui.visuals().text_color());
        let id = ui.make_persistent_id("opciones");
        if r.clicked() {
            ui.memory_mut(|m| m.toggle_popup(id));
        }
        let (mut copiar, mut exportar, mut importar) = (false, false, false);
        egui::popup_below_widget(ui, id, &r, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
            ui.set_width(360.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(
                RichText::new("En tu DAW elige el driver ASIO \"Simple Matrix\". El volumen y el mute se aplican al instante.")
                    .weak(),
            );
            ui.separator();
            if ui
                .checkbox(&mut self.con_windows, "Abrir al iniciar Windows")
                .on_hover_text("Simple Matrix se abre sola al prender el computador, sin mostrar la ventana (en segundo plano).")
                .changed()
            {
                if let Err(e) = bandeja::set_con_windows(self.con_windows) {
                    self.avisar(e, ROJO);
                    self.con_windows = bandeja::con_windows();
                }
            }
            if ui
                .checkbox(&mut self.seguir_al_cerrar, "Mantener en segundo plano")
                .on_hover_text(
                    "Al cerrar la ventana, Simple Matrix sigue abierta en el ícono junto al reloj.\n\
                     Para cerrarla del todo: clic derecho en ese ícono > Salir.",
                )
                .changed()
            {
                bandeja::set_seguir_al_cerrar(self.seguir_al_cerrar);
            }
            ui.separator();
            ui.horizontal(|ui| {
                exportar = ui
                    .button("Exportar configuración")
                    .on_hover_text("Guarda tu configuración en un archivo, por ejemplo para pasársela a un amigo")
                    .clicked();
                importar = ui
                    .button("Importar configuración")
                    .on_hover_text("Usa la configuración de un archivo (por ejemplo, la de un amigo). Puedes deshacerlo.")
                    .clicked();
            });
            copiar = ui
                .button("Copiar informe para pedir ayuda")
                .on_hover_text("Copia tu configuración y lo que pasó, para pegarlo en un chat con quien te ayuda")
                .clicked();
        });
        if copiar || exportar || importar {
            ui.memory_mut(|m| m.close_popup());
        }
        if copiar {
            ui.ctx().copy_text(self.informe());
            self.avisar("Informe copiado. Pégalo (Ctrl+V) en el chat con quien te ayuda.".into(), VERDE);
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
        t += &format!("Driver instalado: {}\n", if self.driver_ok { "sí" } else { "no" });
        let estado = match self.shm {
            Some(s) if self.sonando() => format!(
                "sonando en el DAW, {} Hz, buffer {}",
                s.sample_rate.load(Ordering::Relaxed),
                s.buffer_size.load(Ordering::Relaxed)
            ),
            _ if self.daw_cargado() => "el DAW cargó el driver (detenido)".into(),
            _ => "ningún DAW usa el driver".into(),
        };
        t += &format!("Estado: {estado}\n");
        if let Some(s) = self.shm {
            let e = s.error();
            if !e.is_empty() {
                t += &format!("Aviso del driver: {e}\n");
            }
        }
        if self.ruta_pendiente() {
            t += "Hay cambios sin aplicar en el DAW\n";
        }
        if let Some(e) = &self.probe_err {
            t += &format!("{e}\n");
        }
        if let Some(e) = &self.config_perdida {
            t += &format!("La configuración anterior no se pudo leer (quedó en config.toml.viejo): {e}\n");
        }
        t += &format!("Drivers ASIO: {}\n", self.l.asio.join(", "));
        let nombres = |l: &[Dev]| l.iter().map(|d| d.name.as_str()).collect::<Vec<_>>().join(", ");
        t += &format!("Entradas de Windows: {}\n", nombres(&self.l.caps));
        t += &format!("Salidas de Windows: {}\n", nombres(&self.l.rends));
        let cfg = config::to_text(&self.cfg);
        t += &format!("\n--- config.toml ---\n{cfg}");
        let log = config::dir().and_then(|d| std::fs::read_to_string(d.join("log.txt")).ok()).unwrap_or_default();
        let lineas: Vec<&str> = log.trim_start_matches('\u{feff}').lines().collect();
        t += "\n--- log.txt (últimas líneas) ---\n";
        if lineas.is_empty() {
            t += "(vacío)\n";
        }
        for l in &lineas[lineas.len().saturating_sub(40)..] {
            t += l;
            t += "\n";
        }
        t
    }

    fn exportar(&mut self) {
        let Some(destino) = archivo::elegir_destino("Simple Matrix - configuración.toml") else { return };
        match config::exportar(&self.cfg, &destino) {
            Ok(()) => self.avisar(format!("Configuración guardada en {}", destino.display()), VERDE),
            Err(e) => self.avisar(format!("No pude guardar el archivo: {e}"), ROJO),
        }
    }

    fn importar(&mut self) {
        let Some(origen) = archivo::elegir_origen() else { return };
        let txt = match std::fs::read_to_string(&origen) {
            Ok(t) => t,
            Err(e) => return self.avisar(format!("No pude abrir el archivo: {e}"), ROJO),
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
                    avisos.push(format!("{faltan} fila(s) usan dispositivos que no están en esta PC: elígelos de nuevo."));
                }
                let nombre = origen.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.deshacer = Some((format!("Importaste \"{nombre}\"."), antes, Instant::now()));
                let color = if avisos.is_empty() { VERDE } else { AMARILLO };
                let msg = if avisos.is_empty() { "Configuración importada.".to_string() } else { avisos.join(" ") };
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
    let Ok(k) = k else { return "desconocido".into() };
    let leer = |n: &str| k.get_value::<String, _>(n).unwrap_or_default();
    let build = leer("CurrentBuild");
    let mut nombre = leer("ProductName");
    // Windows 11 sigue diciendo "Windows 10" en el registro.
    if build.parse::<u32>().unwrap_or(0) >= 22000 {
        nombre = nombre.replacen("Windows 10", "Windows 11", 1);
    }
    format!("{nombre} {} (compilación {build})", leer("DisplayVersion"))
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

/// Medidor de una fila (uno o dos canales). Hacer clic borra la marca de saturación.
fn medidor(ui: &mut egui::Ui, m: &mut [Medidor]) {
    let nivel = m.iter().map(|x| x.nivel).fold(0.0, f32::max);
    let pico = m.iter().map(|x| x.pico).fold(0.0, f32::max);
    let saturo = m.iter().any(|x| x.saturo);
    let db = |v: f32| 20.0 * v.max(1e-6).log10();
    let frac = |v: f32| ((db(v) + 60.0) / 60.0).clamp(0.0, 1.0);
    let color = |v: f32| match db(v) {
        d if d > -1.0 => ROJO,
        d if d > -12.0 => AMARILLO,
        _ => VERDE,
    };

    let (rect, resp) = ui.allocate_exact_size(egui::vec2(106.0, 12.0), egui::Sense::click());
    let barra = egui::Rect::from_min_size(rect.min, egui::vec2(90.0, 12.0));
    let luz = egui::Rect::from_min_size(egui::pos2(rect.max.x - 11.0, rect.min.y), egui::vec2(11.0, 12.0));
    let p = ui.painter();
    let borde = ui.visuals().widgets.noninteractive.bg_stroke;
    p.rect_filled(barra, 3.0, ui.visuals().extreme_bg_color);
    p.rect_stroke(barra, 3.0, borde, egui::StrokeKind::Inside);
    if frac(nivel) > 0.0 {
        let mut r = barra;
        r.set_width(barra.width() * frac(nivel));
        p.rect_filled(r, 3.0, color(nivel));
    }
    if frac(pico) > 0.0 {
        let x = (barra.left() + barra.width() * frac(pico)).clamp(barra.left() + 1.0, barra.right() - 1.0);
        p.line_segment([egui::pos2(x, barra.top() + 1.0), egui::pos2(x, barra.bottom() - 1.0)], egui::Stroke::new(2.0_f32, color(pico)));
    }
    // Luz de saturación: queda prendida hasta que se hace clic.
    p.rect_filled(luz, 3.0, if saturo { ROJO } else { ui.visuals().extreme_bg_color });
    p.rect_stroke(luz, 3.0, borde, egui::StrokeKind::Inside);

    let txt = if saturo {
        "Llegó al máximo y puede sonar distorsionado: baja el volumen.\nHaz clic para borrar la marca roja.".to_string()
    } else if pico > 1e-6 {
        format!("{:.0} dB (pico {:.0} dB)", db(nivel), db(pico))
    } else {
        "Sin señal".into()
    };
    if resp.on_hover_text(txt).clicked() {
        m.iter_mut().for_each(|x| x.saturo = false);
    }
}

fn texto_ruta(f: &Fila, entrada: bool, l: &Listas) -> String {
    let lista = if f.tipo == Tipo::Dispositivo && entrada { &l.caps } else { &l.rends };
    let falta = !f.dispositivo.is_empty() && !lista.iter().any(|d| d.name == f.dispositivo);
    let dev = if falta { format!("{} (desconectado)", f.dispositivo) } else { f.dispositivo.clone() };
    match f.tipo {
        Tipo::Interfaz => {
            let que = if entrada { "Entrada" } else { "Salida" };
            if f.estereo {
                format!("Interfaz · {que}s {}-{}", f.canal, f.canal + 1)
            } else {
                format!("Interfaz · {que} {}", f.canal)
            }
        }
        _ if f.dispositivo.is_empty() => "Elige...".into(),
        Tipo::Dispositivo if entrada => format!("Micrófono · {dev}"),
        Tipo::Dispositivo => format!("Windows · {dev}"),
        Tipo::Windows => format!("Sonido de la PC · {dev}"),
        Tipo::App => match l.apps.iter().find(|a| a.exe == f.dispositivo) {
            Some(a) => format!("Aplicación · {}", a.nombre),
            None => format!("Aplicación · {} (cerrada)", nombre_exe(&f.dispositivo)),
        },
        Tipo::Nada => "Nada".into(),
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

fn icono_ui(ui: &mut egui::Ui, iconos: &Iconos, exe: &str, size: f32) {
    match iconos.get(exe).and_then(|t| t.as_ref()) {
        Some(t) => {
            ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(size, size)));
        }
        None => {
            let (r, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
            ui.painter().rect_filled(r.shrink(1.0), 4.0, Color32::from_gray(70));
        }
    }
}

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

fn combo_ruta(ui: &mut egui::Ui, id: (&str, usize), f: &mut Fila, entrada: bool, n_iface: usize, l: &Listas, iconos: &Iconos) {
    egui::ComboBox::from_id_salt(id)
        .width(270.0)
        .selected_text(texto_ruta(f, entrada, l))
        .show_ui(ui, |ui| {
            ui.label(RichText::new("Interfaz de audio").weak());
            let que = if entrada { "Entrada" } else { "Salida" };
            if f.estereo {
                for c in (1..n_iface).step_by(2) {
                    let sel = f.tipo == Tipo::Interfaz && f.canal == c;
                    if ui.selectable_label(sel, format!("{que}s {}-{}", c, c + 1)).clicked() {
                        f.tipo = Tipo::Interfaz;
                        f.canal = c;
                    }
                }
            } else {
                for c in 1..=n_iface {
                    let sel = f.tipo == Tipo::Interfaz && f.canal == c;
                    if ui.selectable_label(sel, format!("{que} {c}")).clicked() {
                        f.tipo = Tipo::Interfaz;
                        f.canal = c;
                    }
                }
            }
            let mut opcion = |ui: &mut egui::Ui, tipo: Tipo, d: &Dev| {
                let sel = f.tipo == tipo && f.dispositivo == d.name;
                if ui.selectable_label(sel, &d.name).clicked() {
                    f.tipo = tipo;
                    f.dispositivo = d.name.clone();
                    f.canal = 1;
                }
            };
            ui.separator();
            if entrada {
                ui.label(RichText::new("Micrófonos de Windows").weak());
                for d in &l.caps {
                    opcion(ui, Tipo::Dispositivo, d);
                }
                ui.separator();
                ui.label(RichText::new("Sonido de la PC (lo que suena en...)").weak());
                for d in &l.rends {
                    opcion(ui, Tipo::Windows, d);
                }
                ui.separator();
                ui.label(RichText::new("Una aplicación (solo su sonido)").weak());
                if l.apps.is_empty() {
                    ui.label(RichText::new("Ninguna aplicación está usando el audio. Abre la música o el video y vuelve a mirar.").weak().small());
                }
                for a in &l.apps {
                    ui.horizontal(|ui| {
                        icono_ui(ui, iconos, &a.exe, 18.0);
                        let sel = f.tipo == Tipo::App && f.dispositivo == a.exe;
                        let txt = if a.sonando { format!("{}  (sonando)", a.nombre) } else { a.nombre.clone() };
                        if ui.selectable_label(sel, txt).clicked() {
                            let generico = f.nombre.is_empty()
                                || f.nombre.starts_with("Entrada")
                                || f.nombre.starts_with("Aplicación")
                                || (f.tipo == Tipo::App && f.nombre == nombre_app(&f.dispositivo, l));
                            f.tipo = Tipo::App;
                            f.dispositivo = a.exe.clone();
                            f.canal = 1;
                            f.estereo = true;
                            if generico {
                                f.nombre = a.nombre.clone();
                            }
                        }
                    });
                }
            } else {
                ui.label(RichText::new("Salidas de Windows").weak());
                for d in &l.rends {
                    opcion(ui, Tipo::Dispositivo, d);
                }
            }
            ui.separator();
            if ui.selectable_label(f.tipo == Tipo::Nada, "Nada").clicked() {
                f.tipo = Tipo::Nada;
            }
        });
}

/// Dibuja las filas de entradas o salidas. Devuelve el id de un dispositivo
/// si se pidió usarlo como salida de Windows.
fn filas_ui(
    ui: &mut egui::Ui,
    id: &str,
    filas: &mut Vec<Fila>,
    entrada: bool,
    n_iface: usize,
    l: &Listas,
    met: &mut [Medidor],
    iconos: &Iconos,
) -> (Option<String>, Option<(usize, String)>) {
    ui.spacing_mut().slider_width = 110.0;
    let mut quitar = None;
    let mut usar_salida = None;
    let mut ch = 0usize;
    egui::Grid::new(id).num_columns(7).spacing([14.0, 10.0]).striped(true).show(ui, |ui| {
        let h = |t: &str| RichText::new(t).weak();
        ui.label(h("DAW"));
        ui.label(h("Nombre"));
        ui.label(h(if entrada { "Viene de" } else { "Va a" }));
        ui.label(h("Nivel"));
        ui.label(h(""));
        ui.label(h("Volumen"));
        ui.label(h(""));
        ui.end_row();

        for (i, f) in filas.iter_mut().enumerate() {
            let w = f.ancho();
            let num = if w == 2 { format!("{}-{}", ch + 1, ch + 2) } else { format!("{}", ch + 1) };
            ui.label(RichText::new(num).strong().size(16.0));

            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut f.nombre).desired_width(120.0));
                let t = if f.estereo { "Estéreo" } else { "Mono" };
                if ui.button(t).on_hover_text("Cambiar entre mono y estéreo").clicked() {
                    f.estereo = !f.estereo;
                    if f.estereo && f.tipo == Tipo::Interfaz && f.canal % 2 == 0 {
                        f.canal -= 1; // los pares estéreo empiezan en impar
                    }
                }
            });

            ui.vertical(|ui| {
                if f.tipo == Tipo::App && !f.dispositivo.is_empty() {
                    ui.horizontal(|ui| {
                        icono_ui(ui, iconos, &f.dispositivo, 20.0);
                        combo_ruta(ui, (id, i), f, entrada, n_iface, l, iconos);
                    });
                    ui.label(RichText::new("Tú la sigues escuchando normal. Para dejar de compartirla, usa Mute.").weak().small());
                } else {
                    combo_ruta(ui, (id, i), f, entrada, n_iface, l, iconos);
                }
                let es_disp = matches!(f.tipo, Tipo::Dispositivo | Tipo::Windows | Tipo::App) && !f.dispositivo.is_empty();
                if es_disp && !f.estereo {
                    ui.horizontal(|ui| {
                        if ui.selectable_label(f.canal == 1, "Izquierdo").clicked() {
                            f.canal = 1;
                        }
                        if ui.selectable_label(f.canal == 2, "Derecho").clicked() {
                            f.canal = 2;
                        }
                    });
                }
                if entrada && f.tipo == Tipo::Windows && !f.dispositivo.is_empty() {
                    let es_def = l.default_out.as_ref().is_some_and(|d| d.name == f.dispositivo);
                    if es_def {
                        ui.label(RichText::new("Es la salida de Windows").color(VERDE).small());
                    } else if ui
                        .small_button("Usar como salida de Windows")
                        .on_hover_text("Todo el sonido de la PC va a entrar al DAW por aquí")
                        .clicked()
                    {
                        usar_salida = l.rends.iter().find(|d| d.name == f.dispositivo).map(|d| d.id.clone());
                    }
                }
            });

            let n = met.len();
            medidor(ui, &mut met[ch.min(n)..(ch + w).min(n)]);

            let mut b = egui::Button::new(if f.mute { "Silenciado" } else { "Mute" }).min_size(egui::vec2(80.0, 0.0));
            if f.mute {
                b = b.fill(Color32::from_rgb(150, 45, 40));
            }
            if ui.add(b).clicked() {
                f.mute = !f.mute;
            }

            ui.add(egui::Slider::new(&mut f.volumen_db, -60.0..=12.0).suffix(" dB").fixed_decimals(1));

            if ui.button("Quitar").clicked() {
                quitar = Some(i);
            }
            ui.end_row();
            ch += w;
        }
    });
    let quitar = quitar.map(|i| (i, filas.remove(i).nombre));
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let n = filas.len() + 1;
        let base = if entrada { "Entrada" } else { "Salida" };
        if ui.button("+ Agregar mono").clicked() {
            filas.push(Fila { nombre: format!("{base} {n}"), tipo: Tipo::Nada, ..Default::default() });
        }
        if ui.button("+ Agregar estéreo").clicked() {
            filas.push(Fila { nombre: format!("{base} {n}"), estereo: true, tipo: Tipo::Nada, ..Default::default() });
        }
        if entrada
            && ui
                .button("+ Compartir una aplicación")
                .on_hover_text("Música, YouTube, un juego...: solo el sonido de esa aplicación")
                .clicked()
        {
            filas.push(Fila { nombre: "Aplicación".into(), estereo: true, tipo: Tipo::App, ..Default::default() });
        }
    });
    (usar_salida, quitar)
}

fn seccion(ui: &mut egui::Ui, titulo: &str, sub: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::group(ui.style()).inner_margin(12.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(titulo).size(18.0).strong());
        if !sub.is_empty() {
            ui.label(RichText::new(sub).weak());
        }
        ui.add_space(6.0);
        add(ui);
    });
    ui.add_space(10.0);
}

impl eframe::App for App {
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
        if let Some(rx) = &self.busqueda {
            if let Ok(v) = rx.try_recv() {
                if let (Some(n), true) = (&v, bandeja::en_segundo_plano() || self.ocultar) {
                    bandeja::globo(
                        &format!("Hay una versión nueva de Simple Matrix ({n})"),
                        "Haz clic aquí y presiona \"Actualizar ahora\".",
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
                    "Simple Matrix sigue en segundo plano",
                    "Sigue funcionando en este ícono junto al reloj. Para cerrarla del todo: clic derecho en el ícono > Salir.",
                );
                bandeja::marcar_globo_visto();
            }
        }
        self.leer_driver();
        self.refrescar_apps(ctx);
        ctx.request_repaint_after(Duration::from_millis(if self.ocultar { 0 } else { 33 }));

        // ---- Barra superior: estado
        egui::TopBottomPanel::top("estado").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Simple Matrix").size(22.0).strong());
                ui.label(RichText::new(concat!("v", env!("CARGO_PKG_VERSION"))).weak());
                ui.add_space(8.0);
                self.opciones_ui(ui);
                ui.add_space(8.0);
                self.guardado_ui(ui);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (txt, col) = if self.sonando() {
                        let s = self.shm.unwrap();
                        let sr = s.sample_rate.load(Ordering::Relaxed) as f32 / 1000.0;
                        let bs = s.buffer_size.load(Ordering::Relaxed);
                        (format!("Sonando en el DAW · {sr} kHz · buffer {bs}"), VERDE)
                    } else if self.daw_cargado() {
                        ("El DAW cargó Simple Matrix (detenido)".to_string(), AMARILLO)
                    } else if !self.driver_ok {
                        ("Driver no instalado".to_string(), ROJO)
                    } else {
                        ("Esperando al DAW".to_string(), Color32::GRAY)
                    };
                    ui.label(RichText::new(txt).color(col).size(15.0));
                    let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 5.0, col);
                });
            });
            if let Some(s) = self.shm {
                let e = s.error();
                if !e.is_empty() && self.daw_cargado() {
                    ui.label(RichText::new(format!("Aviso del driver: {e}")).color(AMARILLO));
                }
            }
            let mut entendido = false;
            if self.config_perdida.is_some() && !self.config_perdida_visto {
                egui::Frame::new().fill(Color32::from_rgb(70, 58, 20)).inner_margin(8.0).corner_radius(4.0).show(ui, |ui| {
                    ui.label(
                        RichText::new(
                            "No pude leer tu configuración anterior, así que empezamos con una nueva. \
                             La anterior quedó guardada como config.toml.viejo, por si alguien te ayuda a recuperarla.",
                        )
                        .color(AMARILLO),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Abrir carpeta").clicked() {
                            abrir_carpeta();
                        }
                        entendido = ui.button("Entendido").clicked();
                    });
                });
            }
            if entendido {
                self.config_perdida_visto = true;
            }
            let (mut cerrar, mut empezar, mut salir) = (false, false, false);
            if let Some(v) = &self.version_nueva {
                let estado = self.actualizando.as_ref().map(|e| e.lock().unwrap().clone());
                let daw = self.daw_cargado();
                egui::Frame::new().fill(Color32::from_rgb(30, 64, 44)).inner_margin(8.0).corner_radius(4.0).show(ui, |ui| {
                    ui.horizontal(|ui| match estado {
                        None => {
                            ui.label(RichText::new(format!("Hay una versión nueva de Simple Matrix ({v}).")).color(VERDE));
                            if daw {
                                ui.add_enabled(false, egui::Button::new("Actualizar ahora"));
                                ui.label(RichText::new("Cierra el DAW para actualizar.").color(AMARILLO));
                            } else {
                                empezar = ui
                                    .button(RichText::new("Actualizar ahora").strong())
                                    .on_hover_text(
                                        "Descarga e instala la versión nueva. Windows te va a pedir permiso: responde \"Sí\".\n\
                                         Tu configuración se mantiene.",
                                    )
                                    .clicked();
                            }
                            cerrar = ui.button("Ahora no").clicked();
                        }
                        Some(actualizar::Estado::Descargando { hecho, total }) => {
                            ui.label(RichText::new(format!("Descargando la versión {v}...")).color(VERDE));
                            let mb = hecho as f32 / 1_048_576.0;
                            let barra = match total {
                                Some(t) if t > 0 => egui::ProgressBar::new(hecho as f32 / t as f32).text(format!("{mb:.1} de {:.1} MB", t as f32 / 1_048_576.0)),
                                _ => egui::ProgressBar::new(0.0).text(format!("{mb:.1} MB")).animate(true),
                            };
                            ui.add(barra.desired_width(220.0));
                        }
                        Some(actualizar::Estado::Abriendo) => {
                            ui.label(RichText::new("Windows te va a pedir permiso para instalar: responde \"Sí\".").color(VERDE));
                        }
                        Some(actualizar::Estado::Instalando) => {
                            ui.label(RichText::new("Instalando... Simple Matrix se cierra y se vuelve a abrir sola.").color(VERDE));
                            salir = true;
                        }
                        Some(actualizar::Estado::Error(m)) => {
                            ui.label(RichText::new(m).color(AMARILLO));
                            empezar = ui.button("Reintentar").clicked();
                            if ui.button("Descargar con el navegador").clicked() {
                                abrir_link(&actualizar::link_descarga());
                            }
                            cerrar = ui.button("Ahora no").clicked();
                        }
                    });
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
            ui.add_space(6.0);
        });

        // ---- Barra inferior: aplicar y ayuda
        // Solo aparece si hay algo que avisar.
        let hay_aviso = self.aviso.as_ref().is_some_and(|(_, _, t)| t.elapsed() < Duration::from_secs(5));
        let hay_deshacer = self.deshacer.as_ref().is_some_and(|(_, _, t)| t.elapsed() < Duration::from_secs(10));
        let abajo = self.ruta_pendiente() || !self.driver_ok || hay_aviso || hay_deshacer;
        egui::TopBottomPanel::bottom("ayuda").show_animated(ctx, abajo, |ui| {
            ui.add_space(6.0);
            if self.ruta_pendiente() {
                egui::Frame::new().fill(Color32::from_rgb(70, 58, 20)).inner_margin(8.0).corner_radius(4.0).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Cambiaste canales o rutas: el DAW tiene que reiniciar el audio.").color(AMARILLO));
                        if ui.button(RichText::new("Aplicar en el DAW").strong()).clicked() {
                            self.guardar();
                            if let Some(s) = self.shm {
                                s.set_error("");
                                s.reset_request.store(1, Ordering::Release);
                            }
                            self.avisar("Pedido enviado al DAW.".into(), VERDE);
                        }
                    });
                });
                ui.add_space(4.0);
            }
            if !self.driver_ok {
                ui.label(RichText::new("El driver no está instalado. Vuelve a ejecutar el instalador de Simple Matrix.").color(ROJO));
            }
            if let Some((m, c, t)) = &self.aviso {
                if t.elapsed() < Duration::from_secs(5) {
                    ui.label(RichText::new(m).color(*c));
                }
            }
            let mut volver = false;
            if let Some((m, _, t)) = &self.deshacer {
                if t.elapsed() < Duration::from_secs(10) {
                    ui.horizontal(|ui| {
                        ui.label(m);
                        volver = ui.button(RichText::new("Deshacer").strong()).clicked();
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
            ui.add_space(6.0);
        });

        // ---- Contenido
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let mut refrescar = false;
                let mut cambio_iface = false;

                seccion(ui, "1. Tu interfaz de audio", "", |ui| {
                    ui.horizontal(|ui| {
                        let i = &mut self.cfg.interfaz;
                        let actual = match i.tipo {
                            TipoInterfaz::Asio if i.asio.is_empty() => "Elige tu interfaz...".to_string(),
                            TipoInterfaz::Asio => i.asio.clone(),
                            TipoInterfaz::Windows => "Dispositivo de Windows (sin ASIO)".to_string(),
                        };
                        egui::ComboBox::from_id_salt("interfaz").width(340.0).selected_text(actual).show_ui(ui, |ui| {
                            for n in &self.l.asio {
                                let sel = i.tipo == TipoInterfaz::Asio && &i.asio == n;
                                if ui.selectable_label(sel, n).clicked() && !sel {
                                    i.tipo = TipoInterfaz::Asio;
                                    i.asio = n.clone();
                                    cambio_iface = true;
                                }
                            }
                            ui.separator();
                            let sel = i.tipo == TipoInterfaz::Windows;
                            if ui.selectable_label(sel, "Usar un dispositivo de Windows (si no tiene ASIO)").clicked() && !sel {
                                i.tipo = TipoInterfaz::Windows;
                                cambio_iface = true;
                            }
                        });
                        if ui.button("Actualizar dispositivos").clicked() {
                            refrescar = true;
                        }
                    });

                    if self.cfg.interfaz.tipo == TipoInterfaz::Windows {
                        ui.horizontal(|ui| {
                            let i = &mut self.cfg.interfaz;
                            for (titulo, valor, lista, salt) in [
                                ("Entrada:", &mut i.entrada_windows, &self.l.caps, "win_in"),
                                ("Salida:", &mut i.salida_windows, &self.l.rends, "win_out"),
                            ] {
                                ui.label(titulo);
                                let txt = if valor.is_empty() { "Elige...".to_string() } else { valor.clone() };
                                egui::ComboBox::from_id_salt(salt).width(280.0).selected_text(txt).show_ui(ui, |ui| {
                                    for d in lista {
                                        if ui.selectable_label(*valor == d.name, &d.name).clicked() && *valor != d.name {
                                            *valor = d.name.clone();
                                            cambio_iface = true;
                                        }
                                    }
                                });
                            }
                        });
                        ui.label(
                            RichText::new("Este modo agrega unos 20-30 ms de latencia. Si tu interfaz tiene driver ASIO (o funciona con ASIO4ALL), úsalo en su lugar.")
                                .color(AMARILLO),
                        );
                    }

                    let i = &self.cfg.interfaz;
                    ui.label(RichText::new(format!("{} entradas · {} salidas", i.canales_entrada, i.canales_salida)).weak());
                    if let Some(e) = &self.probe_err {
                        ui.label(RichText::new(e).color(AMARILLO));
                    }
                });

                let n_in = self.cfg.interfaz.canales_entrada;
                let n_out = self.cfg.interfaz.canales_salida;
                let mut usar = None;
                let antes = self.cfg.clone();
                let mut quitadas = vec![];
                seccion(ui, "2. Lo que entra al DAW", "Cada fila es una entrada en tu DAW (en tu pista eliges ese número).", |ui| {
                    let (u, quitada) = filas_ui(ui, "entradas", &mut self.cfg.entrada, true, n_in, &self.l, &mut self.met_in, &self.iconos);
                    usar = u;
                    quitadas.extend(quitada.map(|(_, n)| n));
                });
                seccion(ui, "3. Lo que sale del DAW", "Cada fila es una salida de tu DAW (el máster normalmente va a la 1-2).", |ui| {
                    let (_, quitada) = filas_ui(ui, "salidas", &mut self.cfg.salida, false, n_out, &self.l, &mut self.met_out, &self.iconos);
                    if let Some((q, nombre)) = quitada {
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
                });
                if let Some(nombre) = quitadas.first() {
                    let nombre = if nombre.trim().is_empty() { "una fila".to_string() } else { format!("\"{nombre}\"") };
                    self.deshacer = Some((format!("Quitaste {nombre}."), antes, Instant::now()));
                }
                let l = &self.l;
                let nombre_app = |exe: &str| nombre_app(exe, l);
                seccion(ui, "4. Así lo configuras en tu DAW", "", |ui| {
                    guia::mostrar(ui, &mut self.cfg, &nombre_app);
                });

                if let Some(id) = usar {
                    match devices::set_default_render(&id) {
                        Ok(()) => self.avisar("Listo: ahora el sonido de Windows entra al DAW.".into(), VERDE),
                        Err(e) => self.avisar(e, ROJO),
                    }
                    self.l.default_out = devices::default_render();
                }
                if refrescar {
                    self.l = Listas::cargar();
                    self.driver_ok = asio::driver_installed();
                    self.actualizar_canales();
                } else if cambio_iface {
                    self.actualizar_canales();
                }
            });
        });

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
