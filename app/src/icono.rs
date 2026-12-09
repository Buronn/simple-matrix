// Ícono de Simple Matrix: una grilla de 3x3 puntos (una "matriz") sobre fondo oscuro.
// Lo usan la ventana (main.rs) y build.rs, que arma el .ico que va dentro de SimpleMatrix.exe
// (el que muestran la barra de tareas, los accesos directos y la bandeja).

/// Píxeles RGBA de `n` x `n`, con suavizado de bordes.
pub fn icono_rgba(n: usize) -> Vec<u8> {
    const SS: usize = 4; // muestras por eje
    let mut rgba = vec![0u8; n * n * 4];
    let escala = 64.0 / n as f32;
    for y in 0..n {
        for x in 0..n {
            let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for sy in 0..SS {
                for sx in 0..SS {
                    // Coordenadas en la grilla de diseño de 64x64.
                    let u = (x as f32 + (sx as f32 + 0.5) / SS as f32) * escala;
                    let v = (y as f32 + (sy as f32 + 0.5) / SS as f32) * escala;
                    if let Some(c) = muestra(u, v) {
                        r += c[0] as f32;
                        g += c[1] as f32;
                        b += c[2] as f32;
                        a += 1.0;
                    }
                }
            }
            if a > 0.0 {
                let i = (y * n + x) * 4;
                rgba[i] = (r / a) as u8;
                rgba[i + 1] = (g / a) as u8;
                rgba[i + 2] = (b / a) as u8;
                rgba[i + 3] = (a / (SS * SS) as f32 * 255.0).round() as u8;
            }
        }
    }
    rgba
}

/// Color en el punto (u, v) del diseño de 64x64, o `None` si es transparente.
fn muestra(u: f32, v: f32) -> Option<[u8; 3]> {
    let (cx, cy) = ((u - 32.0).abs(), (v - 32.0).abs());
    // Cuadrado redondeado de fondo.
    let r = 12.0;
    let (dx, dy) = ((cx - (32.0 - r)).max(0.0), (cy - (32.0 - r)).max(0.0));
    if dx * dx + dy * dy > r * r {
        return None;
    }
    for gy in 0..3 {
        for gx in 0..3 {
            let (px, py) = (14.5 + gx as f32 * 18.0, 14.5 + gy as f32 * 18.0);
            if (u - px).powi(2) + (v - py).powi(2) < 6.5 * 6.5 {
                return Some(if (gx + gy) % 2 == 0 { [80, 200, 120] } else { [235, 190, 60] });
            }
        }
    }
    Some([30, 34, 42])
}
