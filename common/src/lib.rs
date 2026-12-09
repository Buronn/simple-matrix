//! Código compartido entre el driver ASIO y la aplicación.
#![allow(dead_code)]

pub mod apps;
pub mod asio;
pub mod config;
pub mod devices;
pub mod idioma;
pub mod shared;

use windows::core::GUID;

/// Nombre con el que aparece el driver en los DAW.
pub const DRIVER_NAME: &str = "Simple Matrix";

/// CLSID del driver (también se usa como IID, por convención ASIO).
pub const CLSID: GUID = GUID::from_u128(0x5e1a7c3b_9d24_4f6e_8b1a_2c7d3e9f4a10);
