//! Configuración: la escribe la app y la lee el driver.
//! Archivo: %APPDATA%\SimpleMatrix\config.toml

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Tipo {
    /// Canal de la interfaz de audio.
    Interfaz,
    /// Entradas: un micrófono de Windows. Salidas: una salida de Windows.
    Dispositivo,
    /// Solo entradas: lo que suena en una salida de Windows (loopback).
    Windows,
    /// Solo entradas: el sonido de una aplicación (por ejecutable, en `dispositivo`).
    App,
    Nada,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Fila {
    pub nombre: String,
    pub estereo: bool,
    pub tipo: Tipo,
    /// Primer canal en la fuente o destino (empieza en 1).
    pub canal: usize,
    pub dispositivo: String,
    pub volumen_db: f32,
    pub mute: bool,
    /// Solo entradas: a qué salidas (índices de filas de salida) mandarla en el DAW.
    /// `None` = lo recomendado según el tipo. Solo sirve para el dibujo de ayuda.
    pub envios: Option<Vec<usize>>,
}

impl Default for Fila {
    fn default() -> Self {
        Fila {
            nombre: String::new(),
            estereo: false,
            tipo: Tipo::Nada,
            canal: 1,
            dispositivo: String::new(),
            volumen_db: 0.0,
            mute: false,
            envios: None,
        }
    }
}

impl Fila {
    pub fn ancho(&self) -> usize {
        if self.estereo {
            2
        } else {
            1
        }
    }
    pub fn gain(&self) -> f32 {
        if self.mute {
            0.0
        } else {
            10f32.powf(self.volumen_db / 20.0)
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum TipoInterfaz {
    Asio,
    Windows,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Interfaz {
    pub tipo: TipoInterfaz,
    /// Nombre del driver ASIO (tipo = "asio").
    pub asio: String,
    /// Dispositivos de Windows (tipo = "windows").
    pub entrada_windows: String,
    pub salida_windows: String,
    /// Cantidad de canales conocida (la guarda la app para armar los menús).
    pub canales_entrada: usize,
    pub canales_salida: usize,
}

impl Default for Interfaz {
    fn default() -> Self {
        Interfaz {
            tipo: TipoInterfaz::Asio,
            asio: String::new(),
            entrada_windows: String::new(),
            salida_windows: String::new(),
            canales_entrada: 2,
            canales_salida: 2,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Config {
    pub interfaz: Interfaz,
    pub entrada: Vec<Fila>,
    pub salida: Vec<Fila>,
    /// DAW elegido para las instrucciones: "reaper", "studio one" u "otro".
    pub daw: String,
}

impl Default for Config {
    fn default() -> Self {
        let f = |nombre: &str, estereo, tipo, canal| Fila {
            nombre: nombre.into(),
            estereo,
            tipo,
            canal,
            ..Default::default()
        };
        Config {
            interfaz: Interfaz::default(),
            entrada: vec![
                f("Entrada 1", false, Tipo::Interfaz, 1),
                f("Entrada 2", false, Tipo::Interfaz, 2),
                f("Audio de la PC", true, Tipo::Windows, 1),
            ],
            salida: vec![f("Monitores", true, Tipo::Interfaz, 1)],
            daw: String::new(),
        }
    }
}

/// Ruta concreta de un canal del DAW.
#[derive(Clone, PartialEq, Debug)]
pub enum Ruta {
    Nada,
    Interfaz(usize),         // canal 0-based
    Captura(String, usize),  // micrófono de Windows
    Loopback(String, usize), // audio de una salida de Windows
    Salida(String, usize),   // salida de Windows
    App(String, usize),      // sonido de una aplicación (ejecutable)
}

/// Un canal mono tal como lo ve el DAW.
#[derive(Clone, Debug)]
pub struct Canal {
    pub fila: usize,
    pub nombre: String,
    pub ruta: Ruta,
    pub gain: f32,
}

/// Convierte filas (mono o estéreo) en canales mono, en el orden que ve el DAW.
pub fn expandir(filas: &[Fila], entrada: bool) -> Vec<Canal> {
    let mut v = vec![];
    for (i, f) in filas.iter().enumerate() {
        for k in 0..f.ancho() {
            let c = f.canal.max(1) - 1 + k;
            let dev = f.dispositivo.clone();
            let ruta = match f.tipo {
                Tipo::Nada => Ruta::Nada,
                Tipo::Interfaz => Ruta::Interfaz(c),
                _ if dev.is_empty() => Ruta::Nada,
                Tipo::Dispositivo if entrada => Ruta::Captura(dev, c),
                Tipo::Windows if entrada => Ruta::Loopback(dev, c),
                Tipo::App if entrada => Ruta::App(dev, c),
                Tipo::App => Ruta::Nada,
                _ => Ruta::Salida(dev, c),
            };
            let nombre = match (f.estereo, k) {
                (false, _) => f.nombre.clone(),
                (true, 0) => format!("{} L", f.nombre),
                (true, _) => format!("{} R", f.nombre),
            };
            v.push(Canal { fila: i, nombre, ruta, gain: f.gain() });
        }
    }
    v
}

impl Config {
    /// Huella de todo lo que obliga a reiniciar el audio del DAW (no incluye volumen ni mute).
    pub fn routing_hash(&self) -> u64 {
        let mut c = self.clone();
        c.interfaz.canales_entrada = 0;
        c.interfaz.canales_salida = 0;
        c.daw.clear();
        for f in c.entrada.iter_mut().chain(c.salida.iter_mut()) {
            f.volumen_db = 0.0;
            f.mute = false;
            f.envios = None;
        }
        let s = toml::to_string(&c).unwrap_or_default();
        let mut h: u64 = 0xcbf29ce484222325;
        for b in s.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }
}

pub fn dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("SimpleMatrix"))
}

pub fn path() -> Option<PathBuf> {
    dir().map(|d| d.join("config.toml"))
}

const HEADER: &str = "# Simple Matrix - este archivo lo maneja la aplicación Simple Matrix.\n\n";

/// Lee el texto de un `config.toml`.
pub fn parse(txt: &str) -> Result<Config, String> {
    let mut c = toml::from_str::<Config>(txt).map_err(|e| e.to_string())?;
    // Hasta la 1.1.0, el nombre de algunas aplicaciones quedaba con basura después de un \0
    // ("Spotify\0...File"). La app y el driver lo limpian igual, así coincide el routing_hash.
    for f in c.entrada.iter_mut().chain(c.salida.iter_mut()) {
        if let Some(i) = f.nombre.find('\0') {
            f.nombre.truncate(i);
        }
    }
    Ok(c)
}

/// Carga la configuración (para el driver). Si no existe o no se puede leer, usa la
/// predeterminada sin tocar el archivo: de eso se encarga la app (ver `load_app`).
/// Así un driver viejo cargado en el DAW no borra la configuración de una app más nueva.
pub fn load() -> Config {
    path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|txt| parse(&txt).ok())
        .unwrap_or_default()
}

/// Carga la configuración (para la app). Si el archivo existe pero no se puede leer, lo guarda
/// como `config.toml.viejo`, usa la predeterminada y devuelve el motivo para avisarle al usuario.
pub fn load_app() -> (Config, Option<String>) {
    let Some(p) = path() else { return (Config::default(), None) };
    let Ok(txt) = std::fs::read_to_string(&p) else { return (Config::default(), None) };
    match parse(&txt) {
        Ok(c) => (c, None),
        Err(e) => {
            let viejo = p.with_extension("toml.viejo");
            let _ = std::fs::rename(&p, &viejo);
            (Config::default(), Some(e))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Configuración guardada por la versión 1.1.0. Tiene que seguir cargando igual siempre.
    const V1_1_0: &str = include_str!("../tests/config-1.1.0.toml");

    #[test]
    fn carga_configuracion_1_1_0() {
        let c = parse(V1_1_0).expect("la configuración 1.1.0 tiene que cargar");
        assert_eq!(c.interfaz.tipo, TipoInterfaz::Asio);
        assert_eq!(c.interfaz.asio, "Focusrite USB ASIO");
        assert_eq!((c.interfaz.canales_entrada, c.interfaz.canales_salida), (2, 4));
        assert_eq!(c.daw, "reaper");

        let tipos: Vec<Tipo> = c.entrada.iter().map(|f| f.tipo).collect();
        assert_eq!(tipos, [Tipo::Interfaz, Tipo::Dispositivo, Tipo::Windows, Tipo::App, Tipo::Nada]);
        assert_eq!(c.entrada[0].nombre, "Guitarra");
        assert_eq!(c.entrada[1].volumen_db, -6.0);
        assert!(c.entrada[2].mute);
        assert_eq!(c.entrada[3].dispositivo, "spotify.exe");
        assert_eq!(c.entrada[3].envios, Some(vec![0, 1]));
        assert_eq!(c.entrada[0].envios, None);

        assert_eq!(c.salida.len(), 2);
        assert_eq!(c.salida[1].tipo, Tipo::Dispositivo);
        assert_eq!(c.salida[1].dispositivo, "CABLE Input (VB-Audio Virtual Cable)");

        // Lo que ve el DAW: 1 + 1 + 2 + 2 + 1 entradas.
        let canales = expandir(&c.entrada, true);
        assert_eq!(canales.len(), 7);
        assert_eq!(canales[0].ruta, Ruta::Interfaz(0));
        assert_eq!(canales[4].nombre, "Spotify L");
        assert_eq!(canales[4].ruta, Ruta::App("spotify.exe".into(), 0));
    }

    #[test]
    fn tipo_interfaz_windows_carga() {
        let c = parse(
            "[interfaz]\ntipo = \"windows\"\nentrada_windows = \"Micrófono (USB)\"\nsalida_windows = \"Altavoces\"\n",
        )
        .unwrap();
        assert_eq!(c.interfaz.tipo, TipoInterfaz::Windows);
        assert_eq!(c.interfaz.entrada_windows, "Micrófono (USB)");
    }

    #[test]
    fn campos_que_faltan_usan_el_valor_predeterminado() {
        let c = parse("[[entrada]]\nnombre = \"Voz\"\ntipo = \"interfaz\"\n").unwrap();
        assert_eq!(c.entrada.len(), 1);
        let f = &c.entrada[0];
        assert_eq!((f.canal, f.estereo, f.volumen_db, f.mute), (1, false, 0.0, false));
        assert_eq!(c.interfaz, Interfaz::default());
        // Un archivo vacío da la configuración predeterminada.
        assert_eq!(parse("").unwrap(), Config::default());
    }

    #[test]
    fn limpia_nombres_con_basura_despues_de_un_nulo() {
        let c = parse("[[entrada]]\nnombre = \"Spotify\\u00008\\u0018\\u0001File\"\ntipo = \"app\"\n").unwrap();
        assert_eq!(c.entrada[0].nombre, "Spotify");
    }

    #[test]
    fn campos_desconocidos_se_ignoran() {
        // Una app más nueva puede agregar campos: una versión vieja los tiene que ignorar.
        let c = parse("campo_del_futuro = 3\n[interfaz]\ntipo = \"asio\"\notro = true\n").unwrap();
        assert_eq!(c.interfaz.tipo, TipoInterfaz::Asio);
    }

    #[test]
    fn guardar_y_volver_a_leer_da_lo_mismo() {
        let c = parse(V1_1_0).unwrap();
        let txt = toml::to_string_pretty(&c).unwrap();
        assert_eq!(parse(&format!("{HEADER}{txt}")).unwrap(), c);
    }

    #[test]
    fn importar_con_la_misma_interfaz() {
        let mut actual = Config::default();
        actual.daw = "studio one".into();
        let instalados = ["Focusrite USB ASIO".to_string()];
        let (c, avisos) = importar(V1_1_0, &actual, &instalados).unwrap();
        assert!(avisos.is_empty());
        assert_eq!(c.interfaz.asio, "Focusrite USB ASIO");
        assert_eq!(c.entrada.len(), 5);
        assert_eq!(c.daw, "studio one", "el DAW es de cada persona");
    }

    #[test]
    fn importar_sin_esa_interfaz_deja_la_tuya() {
        let mut actual = Config::default();
        actual.interfaz.asio = "ASIO4ALL v2".into();
        let (c, avisos) = importar(V1_1_0, &actual, &["ASIO4ALL v2".to_string()]).unwrap();
        assert_eq!(c.interfaz, actual.interfaz);
        assert_eq!(avisos.len(), 1);
        assert_eq!(c.salida.len(), 2, "las filas sí se importan");
    }

    #[test]
    fn importar_rechaza_archivos_que_no_son_configuracion() {
        let a = Config::default();
        for txt in ["", "hola", "[otra_cosa]\nx = 1\n", "[interfaz]\ntipo = \"futuro\"\n"] {
            assert!(importar(txt, &a, &[]).is_err(), "debería rechazar {txt:?}");
        }
    }

    #[test]
    fn exportar_e_importar_da_lo_mismo() {
        let c = parse(V1_1_0).unwrap();
        let p = std::env::temp_dir().join(format!("simplematrix-test-{}.toml", std::process::id()));
        exportar(&c, &p).unwrap();
        let txt = std::fs::read_to_string(&p).unwrap();
        let _ = std::fs::remove_file(&p);
        let (c2, avisos) = importar(&txt, &c, &[c.interfaz.asio.clone()]).unwrap();
        assert!(avisos.is_empty());
        assert_eq!(c2, c);
    }

    #[test]
    fn routing_hash_ignora_volumen_mute_envios_y_daw() {
        let base = parse(V1_1_0).unwrap();
        let h = base.routing_hash();
        let mut c = base.clone();
        c.daw = "studio one".into();
        c.interfaz.canales_entrada = 8;
        c.interfaz.canales_salida = 8;
        for f in c.entrada.iter_mut().chain(c.salida.iter_mut()) {
            f.volumen_db = 3.5;
            f.mute = !f.mute;
            f.envios = Some(vec![1]);
        }
        assert_eq!(c.routing_hash(), h, "volumen, mute, envíos y DAW no deben pedir 'Aplicar en el DAW'");
    }

    #[test]
    fn routing_hash_cambia_con_las_rutas() {
        let base = parse(V1_1_0).unwrap();
        let h = base.routing_hash();
        let cambios: [fn(&mut Config); 7] = [
            |c| c.entrada[0].canal = 2,
            |c| c.entrada[0].estereo = true,
            |c| c.entrada[0].nombre = "Bajo".into(),
            |c| c.entrada[1].dispositivo = "Otro micrófono".into(),
            |c| c.salida[0].tipo = Tipo::Nada,
            |c| c.interfaz.asio = "ASIO4ALL v2".into(),
            |c| {
                c.entrada.pop();
            },
        ];
        for (i, cambiar) in cambios.iter().enumerate() {
            let mut c = base.clone();
            cambiar(&mut c);
            assert_ne!(c.routing_hash(), h, "el cambio {i} tiene que reiniciar el audio del DAW");
        }
    }
}

/// El texto de `config.toml` (sin el encabezado).
pub fn to_text(cfg: &Config) -> String {
    toml::to_string_pretty(cfg).unwrap_or_else(|e| e.to_string())
}

/// Guarda de forma atómica (el driver nunca lee un archivo a medio escribir).
pub fn save(cfg: &Config) -> Result<(), String> {
    let p = path().ok_or("No encuentro %APPDATA%")?;
    std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
    let body = toml::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    let tmp = p.with_extension("toml.tmp");
    std::fs::write(&tmp, format!("{HEADER}{body}")).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())
}

/// Guarda una copia en otro archivo (para pasársela a otra persona).
pub fn exportar(cfg: &Config, destino: &std::path::Path) -> Result<(), String> {
    let body = toml::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    std::fs::write(destino, format!("{HEADER}{body}")).map_err(|e| e.to_string())
}

/// Lee una configuración exportada y la adapta a esta PC. Devuelve la configuración nueva
/// y avisos para el usuario.
/// - Si usa una interfaz ASIO que no está instalada aquí, se queda la interfaz actual.
/// - El DAW elegido es de cada persona: se queda el actual.
pub fn importar(txt: &str, actual: &Config, asio_instalados: &[String]) -> Result<(Config, Vec<String>), String> {
    let no_es = crate::tr!("That file isn't a Simple Matrix configuration.", "Ese archivo no es una configuración de Simple Matrix.");
    // Cualquier archivo .toml "carga" (con valores predeterminados): exigir algo nuestro.
    let tabla: toml::Table = txt.parse().map_err(|_| no_es.to_string())?;
    if !["interfaz", "entrada", "salida"].iter().any(|k| tabla.contains_key(*k)) {
        return Err(no_es.into());
    }
    let mut c = parse(txt).map_err(|_| no_es.to_string())?;
    let mut avisos = vec![];
    let i = &c.interfaz;
    if i.tipo == TipoInterfaz::Asio && !i.asio.is_empty() && !asio_instalados.contains(&i.asio) {
        let asio = &i.asio;
        avisos.push(crate::tr!(fmt
            "That configuration uses \"{asio}\", which isn't on this PC: kept yours.",
            "Esa configuración usa la interfaz \"{asio}\", que no está en esta PC: dejé la tuya."
        ));
        c.interfaz = actual.interfaz.clone();
    }
    c.daw = actual.daw.clone();
    Ok((c, avisos))
}
