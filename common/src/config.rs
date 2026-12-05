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

/// Carga la configuración. Si no existe (o es de una versión vieja), usa la predeterminada.
pub fn load() -> Config {
    let Some(p) = path() else { return Config::default() };
    match std::fs::read_to_string(&p) {
        Ok(txt) => match toml::from_str::<Config>(&txt) {
            Ok(c) => c,
            Err(_) => {
                let _ = std::fs::rename(&p, p.with_extension("toml.viejo"));
                Config::default()
            }
        },
        Err(_) => Config::default(),
    }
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
