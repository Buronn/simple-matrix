//! Mete el ícono y los datos de versión dentro de SimpleMatrix.exe.
//! Sin esto, la barra de tareas y los accesos directos muestran el ícono genérico de Windows.

include!("src/icono.rs");

use std::io::Write;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=src/icono.rs");
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());

    let ico = out.join("SimpleMatrix.ico");
    std::fs::write(&ico, armar_ico(&[16, 20, 24, 32, 40, 48, 64, 256])).unwrap();

    let v = std::env::var("CARGO_PKG_VERSION").unwrap();
    let n: Vec<u16> = v.split(['.', '-']).filter_map(|p| p.parse().ok()).chain([0; 4]).take(4).collect();
    let coma = format!("{},{},{},{}", n[0], n[1], n[2], n[3]);
    let rc = out.join("app.rc");
    let mut f = std::fs::File::create(&rc).unwrap();
    write!(
        f,
        r#"1 ICON "{ico}"
1 VERSIONINFO
FILEVERSION {coma}
PRODUCTVERSION {coma}
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "0c0a04b0"
    BEGIN
      VALUE "FileDescription", "Simple Matrix"
      VALUE "ProductName", "Simple Matrix"
      VALUE "FileVersion", "{v}"
      VALUE "ProductVersion", "{v}"
      VALUE "OriginalFilename", "SimpleMatrix.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0c0a, 1200
  END
END
"#,
        ico = ico.display().to_string().replace('\\', "\\\\"),
    )
    .unwrap();
    drop(f);
    embed_resource::compile(&rc, embed_resource::NONE).manifest_required().unwrap();
}

/// Archivo .ico con una imagen BMP de 32 bits (con transparencia) por tamaño.
fn armar_ico(tamanos: &[usize]) -> Vec<u8> {
    let imagenes: Vec<Vec<u8>> = tamanos.iter().map(|&n| bmp(n)).collect();
    let mut o = Vec::new();
    o.extend_from_slice(&[0, 0, 1, 0]);
    o.extend_from_slice(&(tamanos.len() as u16).to_le_bytes());
    let mut pos = 6 + 16 * tamanos.len();
    for (&n, img) in tamanos.iter().zip(&imagenes) {
        let b = if n >= 256 { 0 } else { n as u8 };
        o.extend_from_slice(&[b, b, 0, 0]);
        o.extend_from_slice(&1u16.to_le_bytes()); // planos
        o.extend_from_slice(&32u16.to_le_bytes()); // bits por píxel
        o.extend_from_slice(&(img.len() as u32).to_le_bytes());
        o.extend_from_slice(&(pos as u32).to_le_bytes());
        pos += img.len();
    }
    for img in imagenes {
        o.extend_from_slice(&img);
    }
    o
}

fn bmp(n: usize) -> Vec<u8> {
    let rgba = icono_rgba(n);
    let mascara_fila = n.div_ceil(32) * 4;
    let mut o = Vec::new();
    o.extend_from_slice(&40u32.to_le_bytes());
    o.extend_from_slice(&(n as i32).to_le_bytes());
    o.extend_from_slice(&(2 * n as i32).to_le_bytes()); // color + máscara
    o.extend_from_slice(&1u16.to_le_bytes());
    o.extend_from_slice(&32u16.to_le_bytes());
    o.extend_from_slice(&[0; 24]);
    for y in (0..n).rev() {
        for x in 0..n {
            let i = (y * n + x) * 4;
            o.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    // Máscara AND (1 = transparente), para quien no use el canal alfa.
    for y in (0..n).rev() {
        let mut fila = vec![0u8; mascara_fila];
        for x in 0..n {
            if rgba[(y * n + x) * 4 + 3] == 0 {
                fila[x / 8] |= 0x80 >> (x % 8);
            }
        }
        o.extend_from_slice(&fila);
    }
    o
}
