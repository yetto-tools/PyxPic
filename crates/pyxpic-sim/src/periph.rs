//! Periféricos. Cada uno se construye desde los datos del chip (nombres de registro y de bit de `registers.json`), no desde direcciones del código,
//! y ve **todos** los accesos a sus registros por cualquier ruta (directa, por INDF...).
//!
//! `tick` se llama una vez por cada ciclo de instrucción terminado, después de la instrucción que lo contiene (los efectos de escritura de esa instrucción ya
//! están aplicados), como el simulador de MPLAB.

use crate::analog::AnalogEnv;
use crate::bus::{Bus, Path, ResetKind};
use crate::time::SimTime;

/// Lo que un periférico pide al chip entero al contar (el chip lo atiende al terminar la instrucción).
#[derive(Default, Debug, Clone, Copy)]
pub struct Requests {
    /// El perro guardián venció: despierta del sueño (TO = 0) o reinicia el programa.
    pub wdt_overflow: bool,
    /// El reloj del sistema cambió a esta frecuencia (el oscilador interno terminó de conmutar).
    pub set_fosc_hz: Option<f64>,
    /// Timer2 acaba de empezar un periodo (TMR2 = PR2 y se borra): la hora, para el PWM de los módulos CCP.
    pub t2_period_start: Option<SimTime>,
    /// Un módulo CCP pide empezar una conversión del ADC (evento especial).
    pub adc_trigger: Option<SimTime>,
    /// Baseline: cambió un pin vigilado por el despertar por cambio de pin (`GPWU` = 0): despierta con un reset.
    pub pin_wake: bool,
}

pub struct TickCx<'a> {
    pub bus: &'a mut Bus,
    /// Número de ciclo de instrucción que acaba de terminar (el primero es 1).
    pub now: u64,
    /// Duración de un ciclo de instrucción (4 · Tosc) en picosegundos.
    pub tcy_ps: u64,
    /// La hora al terminar el ciclo `now`.
    pub t_end: SimTime,
    pub req: &'a mut Requests,
    /// El entorno analógico (alimentación, temperatura, fuentes de las entradas).
    pub analog: &'a mut AnalogEnv,
    /// Las señales de los pines como formas de onda (TX del EUSART, RX que manda el exterior).
    pub lines: &'a mut crate::lines::Lines,
    /// Avisos para el usuario (una escritura a un registro que todavía no se modela...).
    pub warn: &'a mut Vec<String>,
    /// Cada bandera que un periférico levanta, con el ciclo.
    pub log: &'a mut Vec<(&'static str, u64)>,
}

/// La memoria no volátil de un periférico: sobrevive a los reinicios.
pub struct Nvm<'a> {
    pub data: &'a mut Vec<u8>,
    pub wear: &'a mut Vec<u32>,
}

pub trait Peripheral {
    fn on_read(&mut self, _addr: u16, _path: Path, _t: SimTime, value: u8) -> u8 {
        value
    }
    fn on_write(&mut self, _addr: u16, _old: u8, _new: u8, _path: Path, _t: SimTime) {}
    fn tick(&mut self, _cx: &mut TickCx) {}
    /// Un ciclo con el núcleo dormido (SLEEP): solo cuentan los periféricos con reloj propio (el perro guardián).
    fn tick_asleep(&mut self, _cx: &mut TickCx) {}
    /// Antes de ejecutar una instrucción: el periférico refresca su copia de las señales externas si cambiaron (lo que lee el programa debe ser lo que hay en ese instante).
    fn sync(&mut self, _bus: &Bus, _lines: &crate::lines::Lines) {}
    fn on_clrwdt(&mut self, _t: SimTime) {}
    /// El núcleo acaba de entrar a una interrupción (rompe secuencias que exigen instrucciones seguidas).
    fn on_interrupt(&mut self) {}
    /// La memoria no volátil de este periférico, si la tiene (la EEPROM): sus bytes y cuántas veces se escribió cada uno.
    fn nvm(&mut self) -> Option<Nvm<'_>> {
        None
    }
    /// Lo que el periférico ya sabe que va a conectar o soltar en las entradas analógicas (hora, canal conectado desde entonces) por las escrituras que el programa acaba de hacer
    /// y aún no ha procesado: la red parte el tramo en esas horas en vez de enterarse un ciclo después.
    fn adc_plan(&self) -> Vec<(SimTime, Option<usize>)> {
        Vec::new()
    }
    fn on_sleep(&mut self, _t: SimTime) {}
    /// Cambió un fusible de configuración (`"WDTE"`...) a ON (`true`) u OFF.
    fn on_config(&mut self, _field: &str, _on: bool) {}
    fn reset(&mut self, _kind: ResetKind) {}
    /// Después de que el chip aplicó un reinicio al bus: el periférico ajusta los bits que el hardware pone (HTS, LTS...).
    fn after_reset(&mut self, _bus: &mut Bus, _kind: ResetKind) {}
    /// Si el núcleo despierta de SLEEP con este periférico como reloj del sistema: cuánto tarda el oscilador en volver a arrancar (picosegundos) y, si falta
    /// el dato, un aviso. `None` si el periférico no es el reloj.
    fn wake_delay(&self, _bus: &Bus) -> Option<(u64, Option<String>)> {
        None
    }
    /// ¿El perro guardián está funcionando (fusible o SWDTEN)? Solo lo responde el WDT.
    fn wdt_on(&self, _bus: &Bus) -> bool {
        false
    }
    /// La frecuencia de reloj del sistema que este periférico impone, si es el que la decide.
    fn clock_hz(&self) -> Option<f64> {
        None
    }
}

fn bit_value(bus: &Bus, name: &str) -> Option<bool> {
    let (a, b) = bus.bit_of(name)?;
    Some(bus.peek(a) >> b & 1 != 0)
}

/// Levanta una bandera de interrupción (la escribe el hardware, no el programa).
pub(crate) fn raise(cx: &mut TickCx, flag: &'static str) {
    if let Some((a, b)) = cx.bus.bit_of(flag) {
        cx.bus.hw_set(a, 1 << b, 1 << b);
        if cx.log.len() < 4096 {
            cx.log.push((flag, cx.now));
        }
    }
}

/// Timer0 de 8 bits (DS40001291H sección 5): reloj interno o flancos de T0CKI (RA4) con `T0CS` = 1 y `T0SE` eligiendo el flanco.
pub struct Timer0 {
    tmr0: u16,
    pre: u32,
    inhibit: u32,
    t0cki: crate::extclk::EdgeCounter,
    /// Los mínimos de T0CKI de `electrical.json`; sin ellos no se vigila el ancho.
    pulses: Option<crate::extclk::PulseSpec>,
}

impl Timer0 {
    /// Escribir TMR0 pone a cero el preescalador y salta los tres próximos incrementos (medido en el simulador de MPLAB: dos ciclos después del de la
    /// escritura, que también cuenta).
    const INHIBIT_AFTER_WRITE: u32 = 3;

    /// `t0cki` es el pin (puerto y bit) de la función T0CKI: RA4 en la gama media, GP2 en el baseline.
    pub fn new(bus: &Bus, t0cki: (char, u8), pulses: Option<crate::extclk::PulseSpec>) -> Option<Timer0> {
        bus.bit_of("T0CS")?;
        Some(Timer0 { tmr0: bus.addr_of("TMR0")?, pre: 0, inhibit: 0, t0cki: crate::extclk::EdgeCounter::new(bus, t0cki.0, t0cki.1), pulses })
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
        let external = bit_value(cx.bus, "T0CS") != Some(false);
        let div = if bit_value(cx.bus, "PSA") == Some(false) {
            let ps = (0..3).fold(0u32, |acc, i| acc | (bit_value(cx.bus, &format!("PS{i}")).unwrap_or(false) as u32) << i);
            2u32 << ps
        } else {
            1
        };
        let limits = self.pulses.filter(|_| external).map(|p| p.t0cki(cx.tcy_ps, div));
        let (up, down) = self.t0cki.poll(cx, limits);
        // cuántos incrementos del preescalador pide este ciclo: uno por ciclo con reloj interno; uno por flanco elegido con T0CKI
        let ticks = if external {
            if bit_value(cx.bus, "T0SE") == Some(true) {
                down
            } else {
                up
            }
        } else {
            1
        };
        // la inhibición tras escribir TMR0 se midió con el reloj interno (MPLAB); con T0CKI no se descuenta (laguna L30)
        if !external && self.inhibit > 0 {
            self.inhibit -= 1;
            return;
        }
        for _ in 0..ticks {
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
    }

    fn reset(&mut self, _kind: ResetKind) {
        self.pre = 0;
        self.inhibit = 0;
        self.t0cki.reset();
    }
}

/// Timer1 de 16 bits con compuerta (T1G o C2OUT, `T1GSS`, `T1GINV`, `TMR1GE`): reloj interno (TMR1CS = 0) o flancos de subida de T1CKI (RC0, TMR1CS = 1). Con T1CKI y `T1SYNC` = 1 (asíncrono) sigue contando durmiendo.
pub struct Timer1 {
    lo: u16,
    hi: u16,
    pre: u32,
    t1cki: crate::extclk::EdgeCounter,
    pulses: Option<crate::extclk::PulseSpec>,
    /// `C2OUT` enganchado en el flanco de bajada del reloj de Timer1 tras el preescalador (`C2SYNC` = 1, 8.8.2): lo que ve la compuerta.
    c2_latch: bool,
}

impl Timer1 {
    pub fn new(bus: &Bus, pulses: Option<crate::extclk::PulseSpec>) -> Option<Timer1> {
        bus.bit_of("TMR1ON")?;
        Some(Timer1 { lo: bus.addr_of("TMR1L")?, hi: bus.addr_of("TMR1H")?, pre: 0, t1cki: crate::extclk::EdgeCounter::new(bus, 'C', 0), pulses, c2_latch: false })
    }
}

impl Timer1 {
    fn count(&mut self, cx: &mut TickCx, asleep: bool) {
        let external = bit_value(cx.bus, "TMR1CS") == Some(true);
        let ps = (0..2).fold(0u32, |acc, i| acc | (bit_value(cx.bus, &format!("T1CKPS{i}")).unwrap_or(false) as u32) << i);
        let limits = self.pulses.filter(|_| external && bit_value(cx.bus, "TMR1ON") == Some(true)).map(|p| p.t1cki(cx.tcy_ps, 1 << ps, bit_value(cx.bus, "T1SYNC") == Some(true)));
        let (up, _) = self.t1cki.poll(cx, limits);
        // dormido solo cuenta el reloj externo asíncrono (T1SYNC = 1): el interno y el sincronizado se paran
        if bit_value(cx.bus, "TMR1ON") != Some(true) || (asleep && !(external && bit_value(cx.bus, "T1SYNC") == Some(true))) {
            return;
        }
        let ticks = if external { up } else { 1 };
        for _ in 0..ticks {
            self.pre += 1;
            if self.pre >= 1 << ps {
                self.pre = 0;
                // la compuerta (6.6): con TMR1GE solo cuenta si la fuente vale T1GINV; C2OUT sincronizado se engancha tras el preescalador, después del incremento
                let raw_c2 = bit_value(cx.bus, "C2OUT") == Some(true);
                let gate_open = if bit_value(cx.bus, "TMR1GE") == Some(true) {
                    let level = if bit_value(cx.bus, "T1GSS") == Some(true) {
                        cx.lines.pin_of("T1G").is_some_and(|(p, b)| cx.lines.pin_level(p, b))
                    } else if bit_value(cx.bus, "C2SYNC") == Some(true) {
                        self.c2_latch
                    } else {
                        raw_c2
                    };
                    level == (bit_value(cx.bus, "T1GINV") == Some(true))
                } else {
                    true
                };
                self.c2_latch = raw_c2;
                if gate_open {
                    let n = (u16::from(cx.bus.peek(self.hi)) << 8 | u16::from(cx.bus.peek(self.lo))).wrapping_add(1);
                    cx.bus.poke(self.lo, n as u8);
                    cx.bus.poke(self.hi, (n >> 8) as u8);
                    if n == 0 {
                        raise(cx, "TMR1IF");
                    }
                }
            }
        }
    }
}

impl Peripheral for Timer1 {
    fn on_write(&mut self, addr: u16, _old: u8, _new: u8, _path: Path, _t: SimTime) {
        if addr == self.lo || addr == self.hi {
            self.pre = 0;
        }
    }

    fn tick(&mut self, cx: &mut TickCx) {
        self.count(cx, false);
    }

    fn tick_asleep(&mut self, cx: &mut TickCx) {
        self.count(cx, true);
    }

    fn reset(&mut self, _kind: ResetKind) {
        self.pre = 0;
        self.t1cki.reset();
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
        // §7.1: escribir TMR2 o T2CON borra el preescalador y el postescalador
        if addr == self.tmr2 || addr == self.t2con {
            self.pre = 0;
            self.post = 0;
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
            cx.req.t2_period_start = Some(cx.t_end);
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
    fn wdt_on(&self, bus: &Bus) -> bool {
        self.enabled(bus)
    }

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

/// El oscilador interno (DS40001291H sección 4.5): HFINTOSC con postescalador `IRCF` y LFINTOSC de 31 kHz.
///
/// **Cambio de frecuencia** (4.5.5, p.69): entre 8 MHz y 125 kHz no hay retardo de arranque, porque todas salen del mismo HFINTOSC; solo la sincronización
/// del conmutador (espera un flanco del reloj actual y uno del nuevo: `T_viejo + T_nuevo`, que el datasheet acota en 2·TOSC del más lento, parámetro
/// OS06). De o a los 31 kHz se suma el arranque del oscilador que estaba apagado: el HFINTOSC (`osc.hfintosc_start_5v_us`, OS10) al volver de 31 kHz; el
/// LFINTOSC sigue encendido si el perro guardián está habilitado y, si estaba apagado, su arranque no está en el datasheet (se toma 0 y se avisa).
/// Hasta que termina el cambio el sistema sigue con la frecuencia anterior. `HTS` y `LTS` indican qué oscilador funciona.
///
/// Solo manda el reloj del sistema si la configuración elige el oscilador interno (`FOSC = INTRC_*`) o si `SCS = 1`.
pub struct Oscillator {
    osccon: u16,
    ircf: Vec<(u16, u8)>,
    scs: (u16, u8),
    hts: (u16, u8),
    lts: (u16, u8),
    osts: Option<(u16, u8)>,
    swdten: Option<(u16, u8)>,
    /// (IRCF, hercios) del oscilador interno, de `oscillator.json`.
    table: Vec<(u8, f64)>,
    hf_start_s: f64,
    /// Arranque en frío del LFINTOSC tras SLEEP: no está en el datasheet; sale de una medida (`osc.lfintosc_start_us`, prueba T20) o falta.
    lf_start_s: Option<f64>,
    twarm_tosc: Option<f64>,
    internal_cfg: bool,
    scs_set: bool,
    wdt_cfg: bool,
    active_ircf: u8,
    pending: Option<(u8, SimTime)>,
    said_lf_start: bool,
}

impl Oscillator {
    pub fn new(bus: &Bus, table: Vec<(u8, f64)>, hf_start_s: Option<f64>, lf_start_s: Option<f64>, twarm_tosc: Option<f64>) -> Option<Oscillator> {
        if table.len() < 2 {
            return None;
        }
        let ircf = (0..3).filter_map(|i| bus.bit_of(&format!("IRCF{i}"))).collect::<Vec<_>>();
        if ircf.len() != 3 {
            return None;
        }
        Some(Oscillator {
            osccon: bus.addr_of("OSCCON")?,
            ircf,
            scs: bus.bit_of("SCS")?,
            hts: bus.bit_of("HTS")?,
            lts: bus.bit_of("LTS")?,
            osts: bus.bit_of("OSTS"),
            swdten: bus.bit_of("SWDTEN"),
            table,
            hf_start_s: hf_start_s.unwrap_or(0.0),
            lf_start_s,
            twarm_tosc,
            internal_cfg: false,
            scs_set: false,
            wdt_cfg: false,
            active_ircf: 6,
            pending: None,
            said_lf_start: false,
        })
    }

    fn hz(&self, ircf: u8) -> f64 {
        self.table.iter().find(|(i, _)| *i == ircf).map(|(_, hz)| *hz).unwrap_or(4_000_000.0)
    }

    fn selected_ircf(&self, bus: &Bus) -> u8 {
        self.ircf.iter().enumerate().fold(0u8, |acc, (i, &(a, b))| acc | ((bus.peek(a) >> b & 1) << i))
    }

    fn drives_the_system(&self, _bus: &Bus) -> bool {
        self.internal_cfg || self.scs_set
    }

    fn lf_stays_on(&self, bus: &Bus) -> bool {
        self.wdt_cfg || self.swdten.is_some_and(|(a, b)| bus.peek(a) >> b & 1 != 0)
    }

    fn update_status(&self, bus: &mut Bus, warn: &mut Vec<String>) {
        let _ = warn;
        // el HFINTOSC solo funciona si manda el reloj del sistema (con un cristal o un RC externo está apagado y HTS = 0)
        let drives = self.drives_the_system(bus);
        let lf = (drives && self.active_ircf == 0) || self.lf_stays_on(bus);
        let hf = drives && self.active_ircf != 0;
        bus.hw_set(self.hts.0, 1 << self.hts.1, if hf { 1 << self.hts.1 } else { 0 });
        bus.hw_set(self.lts.0, 1 << self.lts.1, if lf { 1 << self.lts.1 } else { 0 });
        if let Some((a, b)) = self.osts {
            // OSTS = 1: el sistema corre del oscilador primario (el de FOSC); 0: del interno
            let internal = self.drives_the_system(bus);
            bus.hw_set(a, 1 << b, if internal { 0 } else { 1 << b });
        }
    }
}

impl Peripheral for Oscillator {
    fn on_write(&mut self, addr: u16, _old: u8, new: u8, _path: Path, t: SimTime) {
        if addr != self.osccon {
            return;
        }
        self.scs_set = new >> self.scs.1 & 1 != 0;
        // IRCF del valor que se acaba de escribir
        let target = self.ircf.iter().enumerate().fold(0u8, |acc, (i, &(_, b))| acc | ((new >> b & 1) << i));
        let from = self.pending.map(|(i, _)| i).unwrap_or(self.active_ircf);
        if target == self.active_ircf && self.pending.is_none() || target == from && self.pending.is_some() {
            return;
        }
        let (f_old, f_new) = (self.hz(self.active_ircf), self.hz(target));
        let mut delay = 1.0 / f_old + 1.0 / f_new;
        if let Some(twarm) = self.twarm_tosc {
            delay = delay.min(twarm / f_old.min(f_new));
        }
        // arranque del oscilador que estaba apagado
        if self.active_ircf == 0 && target != 0 {
            delay += self.hf_start_s; // al elegir 31 kHz el HFINTOSC se apaga
        }
        self.pending = Some((target, t.plus_ps((delay * 1e12) as u64)));
    }

    fn tick(&mut self, cx: &mut TickCx) {
        let Some((ircf, at)) = self.pending else { return };
        if cx.t_end < at {
            return;
        }
        self.pending = None;
        self.active_ircf = ircf;
        if self.drives_the_system(cx.bus) {
            cx.req.set_fosc_hz = Some(self.hz(ircf));
        }
        self.update_status(cx.bus, cx.warn);
        if ircf == 0 && !self.lf_stays_on(cx.bus) && self.lf_start_s.is_none() && !self.said_lf_start {
            self.said_lf_start = true;
            cx.warn.push("cambio a 31 kHz: el datasheet no da el arranque del LFINTOSC apagado; solo se cuenta la sincronización del conmutador".into());
        }
    }

    fn reset(&mut self, _kind: ResetKind) {
        self.pending = None;
    }

    fn after_reset(&mut self, bus: &mut Bus, _kind: ResetKind) {
        self.pending = None;
        self.active_ircf = self.selected_ircf(bus);
        self.scs_set = bus.peek(self.scs.0) >> self.scs.1 & 1 != 0;
        let mut sink = Vec::new();
        self.update_status(bus, &mut sink);
    }

    fn on_config(&mut self, field: &str, on: bool) {
        match field {
            "FOSC_INTERNAL" => self.internal_cfg = on,
            "WDTE" => self.wdt_cfg = on,
            _ => {}
        }
    }

    fn clock_hz(&self) -> Option<f64> {
        (self.internal_cfg || self.scs_set).then(|| self.hz(self.active_ircf))
    }

    fn wake_delay(&self, bus: &Bus) -> Option<(u64, Option<String>)> {
        if !self.drives_the_system(bus) {
            return None;
        }
        if self.active_ircf != 0 {
            return Some(((self.hf_start_s * 1e12) as u64, None));
        }
        // LFINTOSC: apagado durante SLEEP (si el perro guardián no lo mantiene), y su arranque en frío no está en el datasheet
        if self.lf_stays_on(bus) {
            return Some((0, None));
        }
        match self.lf_start_s {
            Some(s) => Some(((s * 1e12) as u64, None)),
            None => Some((
                0,
                Some(
                    "despertar con el LFINTOSC apagado como reloj: su arranque en frío no está en el datasheet y se toma 0 (laguna L1; se mide con la prueba T20 y entra como osc.lfintosc_start_us)"
                        .into(),
                ),
            )),
        }
    }
}
