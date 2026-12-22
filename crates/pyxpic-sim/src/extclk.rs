//! Un contador de flancos sobre un pin de puerto: lo usan los relojes externos T0CKI (RA4) y T1CKI (RC0).
//!
//! Cuenta los flancos de la señal externa **dentro de cada ciclo** (no solo el nivel al final), con el pin como entrada; si el pin es salida cuenta los cambios del latch que ve al final
//! de cada ciclo (un reloj generado por el propio programa). No modela la sincronización con el reloj interno (laguna L30), pero **vigila los anchos y periodos mínimos** del
//! datasheet (parámetros 40-47 de DS40001291H p.254) con la hora exacta de cada flanco: un pulso o un periodo más corto que el mínimo avisa de que el conteo no está garantizado
//! (el contador sigue contándolo: no se sabe si el hardware lo descarta).

use crate::bus::Bus;
use crate::periph::TickCx;
use crate::time::SimTime;

type BitRef = (u16, u8);

/// Los mínimos de la señal externa (ps) según la configuración del temporizador.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PulseLimits {
    pub min_high_ps: u64,
    pub min_low_ps: u64,
    pub min_period_ps: u64,
    /// El nombre de la señal y los parámetros del datasheet que mandan, para el aviso.
    pub name: &'static str,
    pub cite: &'static str,
}

/// Los parámetros 40-42 y 45-47 de `electrical.json` (`timing.*`): con ellos se arman los mínimos según la configuración. Sin esos datos no se vigila nada.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PulseSpec {
    t0_frac: f64,
    t0_offset_ns: f64,
    t0_prescaled_ns: f64,
    t0_period_floor_ns: f64,
    period_offset_ns: f64,
    t1_frac: f64,
    t1_offset_ns: f64,
    t1_sync_prescaled_ns: f64,
    t1_async_ns: f64,
    t1_period_floor_ns: f64,
    t1_period_async_ns: f64,
}

impl PulseSpec {
    pub fn from_spec(e: &pyxpic_device::ElectricalSpec) -> Option<PulseSpec> {
        let g = |k: &str| e.param(k).and_then(|p| p.min);
        Some(PulseSpec {
            t0_frac: g("timing.t0cki_width_tcy_frac")?,
            t0_offset_ns: g("timing.t0cki_width_offset_ns")?,
            t0_prescaled_ns: g("timing.t0cki_width_prescaled_ns")?,
            t0_period_floor_ns: g("timing.t0cki_period_floor_ns")?,
            period_offset_ns: g("timing.ckix_period_offset_ns")?,
            t1_frac: g("timing.t1cki_width_tcy_frac")?,
            t1_offset_ns: g("timing.t1cki_width_offset_ns")?,
            t1_sync_prescaled_ns: g("timing.t1cki_width_sync_prescaled_ns")?,
            t1_async_ns: g("timing.t1cki_width_async_ns")?,
            t1_period_floor_ns: g("timing.t1cki_period_floor_ns")?,
            t1_period_async_ns: g("timing.t1cki_period_async_ns")?,
        })
    }

    /// T0CKI (parámetros 40, 41 y 42): sin preescalador `frac`·TCY + `offset` de ancho y el mayor de `floor` o (TCY + 40 ns)/N de periodo; con preescalador un ancho fijo.
    pub fn t0cki(&self, tcy_ps: u64, div: u32) -> PulseLimits {
        let w = if div <= 1 { ps(self.t0_frac * tcy_ps as f64 + self.t0_offset_ns * 1e3) } else { ps(self.t0_prescaled_ns * 1e3) };
        let p = ps(self.t0_period_floor_ns * 1e3).max(ps(tcy_ps as f64 + self.period_offset_ns * 1e3) / u64::from(div.max(1)));
        PulseLimits { min_high_ps: w, min_low_ps: w, min_period_ps: p, name: "T0CKI", cite: "DS40001291H p.254, parámetros 40, 41 y 42" }
    }

    /// T1CKI (parámetros 45, 46 y 47): síncrono sin preescalador `frac`·TCY + `offset`, síncrono con preescalador y asíncrono anchos fijos; periodo síncrono el mayor de `floor` o
    /// (TCY + 40 ns)/N, asíncrono fijo.
    pub fn t1cki(&self, tcy_ps: u64, div: u32, asynchronous: bool) -> PulseLimits {
        let (w, p) = if asynchronous {
            (ps(self.t1_async_ns * 1e3), ps(self.t1_period_async_ns * 1e3))
        } else {
            let w = if div <= 1 { ps(self.t1_frac * tcy_ps as f64 + self.t1_offset_ns * 1e3) } else { ps(self.t1_sync_prescaled_ns * 1e3) };
            (w, ps(self.t1_period_floor_ns * 1e3).max(ps(tcy_ps as f64 + self.period_offset_ns * 1e3) / u64::from(div.max(1))))
        };
        PulseLimits { min_high_ps: w, min_low_ps: w, min_period_ps: p, name: "T1CKI", cite: "DS40001291H p.254, parámetros 45, 46 y 47" }
    }
}

fn ps(v: f64) -> u64 {
    v.round() as u64
}

/// Picosegundos como nanosegundos, sin ceros de sobra (`519.999`, `520`).
fn ns(ps: u64) -> String {
    let s = format!("{:.3}", ps as f64 * 1e-3);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

pub struct EdgeCounter {
    port: char,
    bit: u8,
    tris: Option<BitRef>,
    latch: Option<BitRef>,
    prev: bool,
    last_t: SimTime,
    primed: bool,
    /// El último flanco visto y su nivel nuevo, y la hora del último de subida y de bajada: con ellos se miden los anchos y los periodos.
    last_edge: Option<(SimTime, bool)>,
    last_rise: Option<SimTime>,
    last_fall: Option<SimTime>,
    reported: Vec<&'static str>,
}

impl EdgeCounter {
    pub fn new(bus: &Bus, port: char, bit: u8) -> EdgeCounter {
        // el baseline (GPIO/TRISIO) llama a sus bits TRISIO<n> y GP<n>
        let tris = bus.bit_of(&format!("TRIS{port}{bit}")).or_else(|| bus.bit_of(&format!("TRISIO{bit}")));
        let latch = bus.bit_of(&format!("R{port}{bit}")).or_else(|| bus.bit_of(&format!("GP{bit}")));
        EdgeCounter { port, bit, tris, latch, prev: false, last_t: SimTime::ZERO, primed: false, last_edge: None, last_rise: None, last_fall: None, reported: Vec::new() }
    }

    fn level(&self, cx: &TickCx, t: SimTime) -> bool {
        let output = self.tris.is_some_and(|(a, b)| cx.bus.peek(a) >> b & 1 == 0);
        if output {
            self.latch.is_some_and(|(a, b)| cx.bus.peek(a) >> b & 1 != 0)
        } else {
            cx.lines.pin_ext_at(self.port, self.bit, t).unwrap_or(false)
        }
    }

    /// Los flancos de este ciclo: (de subida, de bajada), en orden. Hay que llamarlo en cada ciclo (también si el contador no cuenta) para no perder el nivel anterior.
    pub fn poll(&mut self, cx: &mut TickCx, limits: Option<PulseLimits>) -> (u32, u32) {
        let t = cx.t_end;
        if !self.primed {
            self.primed = true;
            self.last_t = SimTime(t.0.saturating_sub(cx.tcy_ps));
            self.prev = self.level(cx, self.last_t);
        }
        let mut times = cx.lines.pin_ext_edge_times(self.port, self.bit, self.last_t, t);
        times.push(t);
        let (mut up, mut down) = (0, 0);
        for at in times {
            let now = self.level(cx, at);
            if now != self.prev {
                if now {
                    up += 1;
                } else {
                    down += 1;
                }
                self.prev = now;
                if self.tris.is_some_and(|(a, b)| cx.bus.peek(a) >> b & 1 == 0) {
                    // una salida del propio chip no es una señal externa
                    self.last_edge = None;
                } else if let Some(l) = limits {
                    self.check(cx, at, now, l);
                } else {
                    self.last_edge = None;
                    self.last_rise = None;
                    self.last_fall = None;
                }
            }
        }
        self.last_t = t;
        (up, down)
    }

    /// Mide el pulso que acaba en el flanco `at` (que deja la señal en `now`) y el periodo desde el flanco anterior del mismo sentido, y avisa si no llegan al mínimo.
    fn check(&mut self, cx: &mut TickCx, at: SimTime, now: bool, l: PulseLimits) {
        if let Some((t0, _)) = self.last_edge {
            // acaba el nivel contrario a `now`: si ahora sube, terminó un pulso bajo
            let width = at.ps().saturating_sub(t0.ps());
            let (kind, min, label) = if now { ("bajo", l.min_low_ps, "low") } else { ("alto", l.min_high_ps, "high") };
            if width < min && !self.reported.contains(&label) {
                self.reported.push(label);
                cx.warn.push(format!(
                    "{}: pulso {kind} de {} ns, por debajo del mínimo de {} ns ({}): el contador puede perder el flanco o contarlo mal (comportamiento no garantizado)",
                    l.name,
                    ns(width),
                    ns(min),
                    l.cite
                ));
            }
        }
        let prev_same = if now { self.last_rise } else { self.last_fall };
        if let Some(p) = prev_same {
            let period = at.ps().saturating_sub(p.ps());
            if period < l.min_period_ps && !self.reported.contains(&"period") {
                self.reported.push("period");
                cx.warn.push(format!("{}: periodo de {} ns, por debajo del mínimo de {} ns ({}): el conteo no está garantizado", l.name, ns(period), ns(l.min_period_ps), l.cite));
            }
        }
        self.last_edge = Some((at, now));
        if now {
            self.last_rise = Some(at);
        } else {
            self.last_fall = Some(at);
        }
    }

    pub fn reset(&mut self) {
        self.primed = false;
        self.last_edge = None;
        self.last_rise = None;
        self.last_fall = None;
    }
}
