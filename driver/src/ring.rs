//! Buffer circular sin bloqueos (un productor, un consumidor) y un lector que
//! se adapta a la deriva de reloj entre dos dispositivos (Focusrite vs. USB/Windows)
//! remuestreando muy levemente. Mantiene el buffer lo más vacío posible para
//! agregar la menor latencia que permita cada dispositivo.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

pub struct Ring {
    data: Box<[UnsafeCell<f32>]>,
    cap: usize, // en frames, potencia de 2
    pub ch: usize,
    w: AtomicUsize,
    r: AtomicUsize,
}

unsafe impl Sync for Ring {}
unsafe impl Send for Ring {}

impl Ring {
    pub fn new(frames: usize, ch: usize) -> Arc<Ring> {
        let cap = frames.next_power_of_two();
        let data = (0..cap * ch).map(|_| UnsafeCell::new(0.0)).collect();
        Arc::new(Ring { data, cap, ch, w: AtomicUsize::new(0), r: AtomicUsize::new(0) })
    }

    pub fn available(&self) -> usize {
        self.w.load(Ordering::Acquire).wrapping_sub(self.r.load(Ordering::Acquire))
    }

    /// Solo llamar cuando ni el productor ni el consumidor están corriendo.
    pub fn clear(&self) {
        self.r.store(self.w.load(Ordering::Acquire), Ordering::Release);
    }

    /// Productor: agrega frames intercalados. Si no caben, descarta el resto.
    pub fn push(&self, frames: &[f32]) {
        let ch = self.ch;
        let n = frames.len() / ch;
        let w = self.w.load(Ordering::Relaxed);
        let r = self.r.load(Ordering::Acquire);
        let n = n.min(self.cap - w.wrapping_sub(r));
        for i in 0..n {
            let base = ((w.wrapping_add(i)) & (self.cap - 1)) * ch;
            for c in 0..ch {
                unsafe { *self.data[base + c].get() = frames[i * ch + c] };
            }
        }
        self.w.store(w.wrapping_add(n), Ordering::Release);
    }

    fn pop_frame(&self, out: &mut [f32]) -> bool {
        let r = self.r.load(Ordering::Relaxed);
        if self.w.load(Ordering::Acquire) == r {
            return false;
        }
        let base = (r & (self.cap - 1)) * self.ch;
        for (c, o) in out.iter_mut().enumerate() {
            *o = unsafe { *self.data[base + c].get() };
        }
        self.r.store(r.wrapping_add(1), Ordering::Release);
        true
    }

    fn skip(&self, n: usize) {
        let r = self.r.load(Ordering::Relaxed);
        let n = n.min(self.available());
        self.r.store(r.wrapping_add(n), Ordering::Release);
    }
}

/// Lector con corrección de deriva de reloj (interpolación lineal).
pub struct Reader {
    ring: Arc<Ring>,
    ch: usize,
    prev: Vec<f32>,
    cur: Vec<f32>,
    phase: f64,
    ratio: f64,
    priming: bool,
    margin: f64,
    max_margin: f64,
    max_excess: usize,
    min_fill: usize,
    acc_frames: usize,
    window: usize,
}

impl Reader {
    pub fn new(ring: Arc<Ring>, sr: u32) -> Reader {
        let ch = ring.ch;
        let sr = sr as f64;
        Reader {
            ring,
            ch,
            prev: vec![0.0; ch],
            cur: vec![0.0; ch],
            phase: 0.0,
            ratio: 1.0,
            priming: true,
            margin: sr * 0.003, // empieza con 3 ms de margen
            max_margin: sr * 0.050,
            max_excess: (sr * 0.080) as usize,
            min_fill: usize::MAX,
            acc_frames: 0,
            window: (sr * 0.25) as usize,
        }
    }

    pub fn reset(&mut self) {
        self.priming = true;
        self.ratio = 1.0;
        self.phase = 0.0;
    }

    /// Llena `out` (frames intercalados) siempre; con silencio si no hay datos.
    pub fn read(&mut self, out: &mut [f32]) {
        let ch = self.ch;
        let frames = out.len() / ch;
        let margin = self.margin as usize;

        if self.priming {
            if self.ring.available() >= margin + frames + 2 {
                self.ring.pop_frame(&mut self.prev);
                self.ring.pop_frame(&mut self.cur);
                self.phase = 0.0;
                self.ratio = 1.0;
                self.priming = false;
                self.min_fill = usize::MAX;
                self.acc_frames = 0;
            } else {
                out.fill(0.0);
                return;
            }
        }

        // Si se acumuló demasiado (por ejemplo, tras un corte), saltar para no sumar latencia.
        let avail = self.ring.available();
        if avail > margin + frames + self.max_excess {
            self.ring.skip(avail - (margin + frames));
        }

        for f in 0..frames {
            while self.phase >= 1.0 {
                std::mem::swap(&mut self.prev, &mut self.cur);
                if !self.ring.pop_frame(&mut self.cur) {
                    // Se vació: silencio, volver a cebar y subir un poco el margen.
                    out[f * ch..].fill(0.0);
                    self.priming = true;
                    self.margin = (self.margin * 1.5).min(self.max_margin);
                    return;
                }
                self.phase -= 1.0;
            }
            let t = self.phase as f32;
            for c in 0..ch {
                out[f * ch + c] = self.prev[c] + (self.cur[c] - self.prev[c]) * t;
            }
            self.phase += self.ratio;
        }

        // Control: llevar el mínimo de llenado (después de leer) hacia el margen.
        self.min_fill = self.min_fill.min(self.ring.available());
        self.acc_frames += frames;
        if self.acc_frames >= self.window {
            let err = self.min_fill as f64 - self.margin;
            self.ratio = 1.0 + (err * 2e-5).clamp(-0.005, 0.005);
            self.min_fill = usize::MAX;
            self.acc_frames = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Simula un productor (paquetes de 480 frames, reloj desviado `drift`) y un
    /// consumidor (bloques de 256 frames a 48 kHz exactos) durante 120 s.
    fn simulate(drift: f64) -> (usize, f64, usize) {
        let sr = 48_000u32;
        let ring = Ring::new(65_536, 2);
        let mut rd = Reader::new(ring.clone(), sr);
        let prod_dt = 480.0 / (sr as f64 * (1.0 + drift));
        let cons_dt = 256.0 / sr as f64;
        let (mut tp, mut tc) = (0.0f64, 0.0f64);
        let pkt = vec![0.5f32; 480 * 2];
        let mut out = vec![0f32; 256 * 2];
        let mut underflows = 0;
        let mut was_priming = true;
        let (mut fill_sum, mut fill_n, mut fill_max) = (0.0, 0usize, 0usize);
        while tc < 120.0 {
            if tp <= tc {
                ring.push(&pkt);
                tp += prod_dt;
            } else {
                rd.read(&mut out);
                if rd.priming && !was_priming {
                    underflows += 1;
                }
                was_priming = rd.priming;
                if tc > 30.0 {
                    let f = ring.available();
                    fill_sum += f as f64;
                    fill_n += 1;
                    fill_max = fill_max.max(f);
                }
                tc += cons_dt;
            }
        }
        (underflows, fill_sum / fill_n as f64, fill_max)
    }

    #[test]
    fn deriva_de_reloj() {
        for drift in [0.0, 0.0002, -0.0002, 0.001, -0.001] {
            let (u, avg, max) = simulate(drift);
            println!("drift {drift:+}: cortes={u} llenado prom={avg:.0} max={max} frames");
            assert!(u <= 3, "demasiados cortes con drift {drift}");
            assert!(max < 2_000, "latencia creciendo con drift {drift}");
        }
    }
}
