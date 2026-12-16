//! Periféricos. Cada uno se construye desde los datos del chip (nombres de registro y de bit de `registers.json`), no desde direcciones del código,
//! y ve **todos** los accesos a sus registros por cualquier ruta (directa, por INDF...).
//!
//! `tick` se llama una vez por cada ciclo de instrucción terminado, después de la instrucción que lo contiene (los efectos de escritura de esa instrucción ya
//! están aplicados), como el simulador de MPLAB.

use crate::bus::{Bus, Path, ResetKind};
use crate::time::SimTime;

/// Lo que un periférico pide al chip entero al contar (el chip lo atiende al terminar la instrucción).
#[derive(Default, Debug, Clone, Copy)]
pub struct Requests {
    /// El perro guardián venció: despierta del sueño (TO = 0) o reinicia el programa.
    pub wdt_overflow: bool,
}

pub struct TickCx<'a> {
    pub bus: &'a mut Bus,
    /// Número de ciclo de instrucción que acaba de terminar (el primero es 1).
    pub now: u64,
    /// Duración de un ciclo de instrucción (4 · Tosc) en picosegundos.
    pub tcy_ps: u64,
    pub req: &'a mut Requests,
    /// Avisos para el usuario (una escritura a un registro que todavía no se modela...).
    pub warn: &'a mut Vec<String>,
    /// Cada bandera que un periférico levanta, con el ciclo.
    pub log: &'a mut Vec<(&'static str, u64)>,
}

pub trait Peripheral {
    fn on_read(&mut self, _addr: u16, _path: Path, _t: SimTime, value: u8) -> u8 {
        value
    }
    fn on_write(&mut self, _addr: u16, _old: u8, _new: u8, _path: Path, _t: SimTime) {}
    fn tick(&mut self, _cx: &mut TickCx) {}
    /// Un ciclo con el núcleo dormido (SLEEP): solo cuentan los periféricos con reloj propio (el perro guardián).
    fn tick_asleep(&mut self, _cx: &mut TickCx) {}
    fn on_clrwdt(&mut self, _t: SimTime) {}
    fn on_sleep(&mut self, _t: SimTime) {}
    /// Cambió un fusible de configuración (`"WDTE"`...) a ON (`true`) u OFF.
    fn on_config(&mut self, _field: &str, _on: bool) {}
    fn reset(&mut self, _kind: ResetKind) {}
}

fn bit_value(bus: &Bus, name: &str) -> Option<bool> {
    let (a, b) = bus.bit_of(name)?;
    Some(bus.peek(a) >> b & 1 != 0)
}

/// Levanta una bandera de interrupción (la escribe el hardware, no el programa).
fn raise(cx: &mut TickCx, flag: &'static str) {
    if let Some((a, b)) = cx.bus.bit_of(flag) {
        cx.bus.hw_set(a, 1 << b, 1 << b);
        if cx.log.len() < 4096 {
            cx.log.push((flag, cx.now));
        }
    }
}

/// Timer0 de 8 bits con reloj interno (DS40001291H sección 5). El reloj externo T0CKI llega con los pines.
pub struct Timer0 {
    tmr0: u16,
    pre: u32,
    inhibit: u32,
}

impl Timer0 {
    /// Escribir TMR0 pone a cero el preescalador y salta los tres próximos incrementos (medido en el simulador de MPLAB: dos ciclos después del de la
    /// escritura, que también cuenta).
    const INHIBIT_AFTER_WRITE: u32 = 3;

    pub fn new(bus: &Bus) -> Option<Timer0> {
        bus.bit_of("T0CS")?;
        Some(Timer0 { tmr0: bus.addr_of("TMR0")?, pre: 0, inhibit: 0 })
    }
}

impl Peripheral for Timer0 {
    fn on_write(&mut self, addr: u16, _old: u8, _new: u8, _path: Path, _t: SimTime) {
        if addr == self.tmr0 {
            self.pre = 0;
            self.inhibit = Self::INHIBIT_AFTER_WRITE;
        }
    }

    fn tick(&mut self, cx: &mut TickCx) {
        if bit_value(cx.bus, "T0CS") != Some(false) {
            return; // contador de pulsos externos: sin modelar todavía
        }
        if self.inhibit > 0 {
            self.inhibit -= 1;
            return;
        }
        let div = if bit_value(cx.bus, "PSA") == Some(false) {
            let ps = (0..3).fold(0u32, |acc, i| acc | (bit_value(cx.bus, &format!("PS{i}")).unwrap_or(false) as u32) << i);
            2u32 << ps
        } else {
            1
        };
        self.pre += 1;
        if self.pre >= div {
            self.pre = 0;
            let v = cx.bus.peek(self.tmr0).wrapping_add(1);
            cx.bus.poke(self.tmr0, v);
            if v == 0 {
                raise(cx, "T0IF");
            }
        }
    }

    fn reset(&mut self, _kind: ResetKind) {
        self.pre = 0;
        self.inhibit = 0;
    }
}

/// Timer1 de 16 bits con reloj interno (TMR1ON = 1, TMR1CS = 0).
pub struct Timer1 {
    lo: u16,
    hi: u16,
    pre: u32,
}

impl Timer1 {
    pub fn new(bus: &Bus) -> Option<Timer1> {
        bus.bit_of("TMR1ON")?;
        Some(Timer1 { lo: bus.addr_of("TMR1L")?, hi: bus.addr_of("TMR1H")?, pre: 0 })
    }
}

impl Peripheral for Timer1 {
    fn on_write(&mut self, addr: u16, _old: u8, _new: u8, _path: Path, _t: SimTime) {
        if addr == self.lo || addr == self.hi {
            self.pre = 0;
        }
    }

    fn tick(&mut self, cx: &mut TickCx) {
        if bit_value(cx.bus, "TMR1ON") != Some(true) || bit_value(cx.bus, "TMR1CS") != Some(false) {
            return;
        }
        let ps = (0..2).fold(0u32, |acc, i| acc | (bit_value(cx.bus, &format!("T1CKPS{i}")).unwrap_or(false) as u32) << i);
        self.pre += 1;
        if self.pre >= 1 << ps {
            self.pre = 0;
            let n = (u16::from(cx.bus.peek(self.hi)) << 8 | u16::from(cx.bus.peek(self.lo))).wrapping_add(1);
            cx.bus.poke(self.lo, n as u8);
            cx.bus.poke(self.hi, (n >> 8) as u8);
            if n == 0 {
                raise(cx, "TMR1IF");
            }
        }
    }

    fn reset(&mut self, _kind: ResetKind) {
        self.pre = 0;
    }
}

/// Timer2 de 8 bits con registro de periodo, preescalador y postescalador.
pub struct Timer2 {
    tmr2: u16,
    pr2: u16,
    t2con: u16,
    pre: u32,
    post: u32,
    /// Al encender Timer2 el ciclo de la propia escritura no cuenta (medido en el simulador de MPLAB).
    inhibit: bool,
}

impl Timer2 {
    pub fn new(bus: &Bus) -> Option<Timer2> {
        bus.bit_of("TMR2ON")?;
        Some(Timer2 { tmr2: bus.addr_of("TMR2")?, pr2: bus.addr_of("PR2")?, t2con: bus.addr_of("T2CON")?, pre: 0, post: 0, inhibit: false })
    }
}

impl Peripheral for Timer2 {
    fn on_write(&mut self, addr: u16, old: u8, new: u8, _path: Path, _t: SimTime) {
        if addr == self.tmr2 {
            self.pre = 0;
        }
        if addr == self.t2con {
            let on = |v: u8| v & 0x04 != 0;
            if !on(old) && on(new) {
                self.inhibit = true;
            }
        }
    }

    fn tick(&mut self, cx: &mut TickCx) {
        if std::mem::take(&mut self.inhibit) {
            return;
        }
        let t2con = cx.bus.peek(self.t2con);
        if t2con & 0x04 == 0 {
            return;
        }
        let pre = match t2con & 3 {
            0 => 1,
            1 => 4,
            _ => 16,
        };
        self.pre += 1;
        if self.pre < pre {
            return;
        }
        self.pre = 0;
        if cx.bus.peek(self.tmr2) == cx.bus.peek(self.pr2) {
            cx.bus.poke(self.tmr2, 0);
            self.post += 1;
            if self.post > u32::from(t2con >> 3 & 0xF) {
                self.post = 0;
                raise(cx, "TMR2IF");
            }
        } else {
            cx.bus.poke(self.tmr2, cx.bus.peek(self.tmr2).wrapping_add(1));
        }
    }

    fn reset(&mut self, _kind: ResetKind) {
        self.pre = 0;
        self.post = 0;
        self.inhibit = false;
    }
}

/// Perro guardián (DS40001291H sección 14.6). Corre con su propio oscilador: sigue contando dormido.
///
/// - **Habilitación**: el bit `WDTE` de la palabra de configuración, o `SWDTEN` si el chip lo tiene y `WDTE` está apagado.
/// - **Periodo**: con `WDTCON` (`WDTPS`), `32 << WDTPS` periodos del LFINTOSC; sin él, el periodo nominal `TWDT` del datasheet. Ambos de `electrical.json`.
///   El preescalador de OPTION_REG (si `PSA = 1`) lo multiplica por `2^PS`.
/// - **CLRWDT** y **SLEEP** lo ponen a cero.
pub struct Watchdog {
    /// El bit WDTE de la configuración está en ON.
    pub fused: bool,
    swdten: Option<(u16, u8)>,
    wdtps: Vec<(u16, u8)>,
    psa: (u16, u8),
    ps: Vec<(u16, u8)>,
    base: WdtBase,
    cycles: u64,
    clear_after_tick: bool,
}

#[derive(Clone, Copy, Debug)]
enum WdtBase {
    /// Periodos de un LFINTOSC de `hz` hercios por cuenta de `32 << WDTPS`.
    Lfintosc { hz: f64 },
    /// El periodo nominal en segundos (chips sin WDTCON).
    Nominal { seconds: f64 },
}

impl Watchdog {
    /// `lfintosc_hz` y `nominal_s` salen de `electrical.json` (`osc.lfintosc_khz` y `reset.twdt_ms`, valor típico); sin ellos se usa 31 kHz y 18 ms, y
    /// quien llama debe avisarlo.
    pub fn new(bus: &Bus, lfintosc_hz: Option<f64>, nominal_s: Option<f64>) -> Option<Watchdog> {
        let psa = bus.bit_of("PSA")?;
        let ps = (0..3).filter_map(|i| bus.bit_of(&format!("PS{i}"))).collect::<Vec<_>>();
        if ps.len() != 3 {
            return None;
        }
        let swdten = bus.bit_of("SWDTEN");
        let wdtps = (0..4).filter_map(|i| bus.bit_of(&format!("WDTPS{i}"))).collect::<Vec<_>>();
        let base = if swdten.is_some() && wdtps.len() == 4 { WdtBase::Lfintosc { hz: lfintosc_hz.unwrap_or(31_000.0) } } else { WdtBase::Nominal { seconds: nominal_s.unwrap_or(0.018) } };
        Some(Watchdog { fused: false, swdten, wdtps, psa, ps, base, cycles: 0, clear_after_tick: false })
    }

    fn bit(bus: &Bus, (a, b): (u16, u8)) -> bool {
        bus.peek(a) >> b & 1 != 0
    }

    fn enabled(&self, bus: &Bus) -> bool {
        self.fused || self.swdten.is_some_and(|b| Self::bit(bus, b))
    }

    /// Ciclos de instrucción hasta que vence, con la configuración actual.
    pub fn period_cycles(&self, bus: &Bus, tcy_ps: u64) -> u64 {
        let post = if Self::bit(bus, self.psa) { 1u64 << self.ps.iter().enumerate().fold(0u32, |acc, (i, &b)| acc | (Self::bit(bus, b) as u32) << i) } else { 1 };
        let seconds = match self.base {
            WdtBase::Lfintosc { hz } => {
                let ps = self.wdtps.iter().enumerate().fold(0u32, |acc, (i, &b)| acc | (Self::bit(bus, b) as u32) << i);
                (32u64 << ps.min(11)) as f64 / hz
            }
            WdtBase::Nominal { seconds } => seconds,
        };
        (seconds * post as f64 * 1e12 / tcy_ps as f64) as u64
    }

    fn count(&mut self, cx: &mut TickCx) {
        if cx.req.wdt_overflow || !self.enabled(cx.bus) {
            return;
        }
        self.cycles += 1;
        if self.cycles >= self.period_cycles(cx.bus, cx.tcy_ps) {
            self.cycles = 0;
            cx.req.wdt_overflow = true;
        }
    }
}

impl Peripheral for Watchdog {
    fn tick(&mut self, cx: &mut TickCx) {
        self.count(cx);
        // SLEEP pone el contador a cero, pero el ciclo de la propia instrucción ya contó
        if std::mem::take(&mut self.clear_after_tick) {
            self.cycles = 0;
        }
    }

    fn tick_asleep(&mut self, cx: &mut TickCx) {
        self.count(cx);
    }

    fn on_clrwdt(&mut self, _t: SimTime) {
        self.cycles = 0;
    }

    fn on_sleep(&mut self, _t: SimTime) {
        self.clear_after_tick = true;
    }

    fn on_config(&mut self, field: &str, on: bool) {
        if field == "WDTE" {
            self.fused = on;
        }
    }

    fn reset(&mut self, _kind: ResetKind) {
        self.cycles = 0;
        self.clear_after_tick = false;
    }
}

/// Un registro cuyo efecto todavía no se modela. Escribirlo no cambia nada más que su valor, y se avisa **una vez** para que no pase en silencio.
pub struct Unmodeled {
    addr: u16,
    name: &'static str,
    consequence: &'static str,
    pending: bool,
    said: bool,
}

impl Unmodeled {
    pub fn new(bus: &Bus, name: &'static str, consequence: &'static str) -> Option<Unmodeled> {
        Some(Unmodeled { addr: bus.addr_of(name)?, name, consequence, pending: false, said: false })
    }
}

impl Peripheral for Unmodeled {
    fn on_write(&mut self, addr: u16, old: u8, new: u8, _path: Path, _t: SimTime) {
        if addr == self.addr && old != new {
            self.pending = true;
        }
    }

    fn tick(&mut self, cx: &mut TickCx) {
        if self.pending && !self.said {
            self.said = true;
            cx.warn.push(format!("{} escrito: {}", self.name, self.consequence));
        }
        self.pending = false;
    }
}
