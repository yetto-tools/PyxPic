//! Un contador de flancos sobre un pin de puerto: lo usan los relojes externos T0CKI (RA4) y T1CKI (RC0).
//!
//! Cuenta los flancos de la señal externa **dentro de cada ciclo** (no solo el nivel al final), con el pin como entrada; si el pin es salida cuenta los cambios del latch que ve al final
//! de cada ciclo (un reloj generado por el propio programa). No modela la sincronización con el reloj interno ni los anchos mínimos de pulso (laguna L30).

use crate::bus::Bus;
use crate::periph::TickCx;
use crate::time::SimTime;

type BitRef = (u16, u8);

pub struct EdgeCounter {
    port: char,
    bit: u8,
    tris: Option<BitRef>,
    latch: Option<BitRef>,
    prev: bool,
    last_t: SimTime,
    primed: bool,
}

impl EdgeCounter {
    pub fn new(bus: &Bus, port: char, bit: u8) -> EdgeCounter {
        // el baseline (GPIO/TRISIO) llama a sus bits TRISIO<n> y GP<n>
        let tris = bus.bit_of(&format!("TRIS{port}{bit}")).or_else(|| bus.bit_of(&format!("TRISIO{bit}")));
        let latch = bus.bit_of(&format!("R{port}{bit}")).or_else(|| bus.bit_of(&format!("GP{bit}")));
        EdgeCounter { port, bit, tris, latch, prev: false, last_t: SimTime::ZERO, primed: false }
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
    pub fn poll(&mut self, cx: &TickCx) -> (u32, u32) {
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
            }
        }
        self.last_t = t;
        (up, down)
    }

    pub fn reset(&mut self) {
        self.primed = false;
    }
}
