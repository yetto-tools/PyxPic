//! El EUSART en modo asíncrono (DS40001291H capítulo 12), con la señal de los pines como **forma de onda** (ver [`crate::lines`]).
//!
//! **Transmisor** (12.1.1): `TXREG` pasa al registro de desplazamiento al terminar la instrucción que lo escribió (un TCY) si este está libre; si no, espera al fin del bit de
//! parada del carácter anterior. `TXIF` (solo lectura) vale 1 con el transmisor encendido y `TXREG` vacío, y **es válido a partir del segundo ciclo** tras la escritura (p.150);
//! `TRMT` baja al escribir y sube cuando el registro de desplazamiento termina. La trama es inicio, 8 o 9 bits (LSb primero) y parada; cada bit dura `div · (n + 1) · TOSC` (tabla 12-3).
//!
//! **Receptor** (12.1.2): un reloj de 16 veces la velocidad (el BRG, que se reinicia al escribir `SPBRG`/`SPBRGH`, p.160) detecta el **flanco de bajada**; a los 8 relojes comprueba
//! que el inicio siga en 0 (si no, aborta sin error), y luego muestrea cada bit **por mayoría de tres muestras** en su centro. El bit de parada en 0 es un error de formato (`FERR`, por
//! carácter, del primero del FIFO). El carácter completo pasa a un FIFO de **dos** posiciones al centro del bit de parada y sube `RCIF`. Un tercero completo con el FIFO lleno pone
//! `OERR` y se pierde, y no se recibe nada más hasta apagar `CREN` o `SPEN`. Con `RX9` y `ADDEN` solo pasan los caracteres con el noveno bit en 1.
//!
//! Como el muestreo sale de la forma de onda, **la tolerancia de velocidad, los errores de formato y las pausas largas salen solos**, no se declaran.
//!
//! No modelado (se avisa al usarlo): modo síncrono, `SENDB` (carácter de ruptura), `ABDEN` (autobaudios) y `WUE`. Durmiendo el receptor no recibe.

use std::collections::VecDeque;

use crate::bus::{Bus, Path, ResetKind};
use crate::periph::{Peripheral, TickCx};
use crate::time::SimTime;

type BitRef = (u16, u8);

#[derive(Clone, Copy, Debug)]
enum Ev {
    Tx(SimTime, u8),
    Read,
    BrgReset(SimTime),
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    byte: u8,
    nine: bool,
    bit9: bool,
    /// Primer instante en que puede empezar: el fin del ciclo de la instrucción que escribió `TXREG`.
    earliest: SimTime,
}

#[derive(Clone, Copy, Debug)]
struct RxFrame {
    /// Cuándo el receptor ve el flanco de bajada (el siguiente tick del reloj de 16×).
    detected: SimTime,
    complete_at: SimTime,
    byte: u8,
    bit9: bool,
    ferr: bool,
}

pub struct Eusart {
    txreg: u16,
    rcreg: u16,
    spbrg: u16,
    spbrgh: u16,
    txsta: u16,
    baudctl: Option<u16>,
    txen: BitRef,
    sync: BitRef,
    tx9: BitRef,
    tx9d: BitRef,
    trmt: BitRef,
    brgh: BitRef,
    spen: BitRef,
    rx9: BitRef,
    cren: BitRef,
    adden: BitRef,
    ferr: BitRef,
    oerr: BitRef,
    rx9d: BitRef,
    brg16: Option<BitRef>,
    rcidl: Option<BitRef>,
    txif: BitRef,
    rcif: BitRef,
    events: Vec<Ev>,
    brg_ref: SimTime,
    pending: Option<Pending>,
    tsr_end: Option<SimTime>,
    rx_scan_from: SimTime,
    rx_busy: Option<RxFrame>,
    fifo: VecDeque<(u8, bool, bool)>,
    prev_cren: bool,
    notices: Vec<String>,
    said: Vec<String>,
}

impl Eusart {
    pub fn new(bus: &Bus) -> Option<Eusart> {
        let b = |n: &str| bus.bit_of(n);
        Some(Eusart {
            txreg: bus.addr_of("TXREG")?,
            rcreg: bus.addr_of("RCREG")?,
            spbrg: bus.addr_of("SPBRG")?,
            spbrgh: bus.addr_of("SPBRGH").unwrap_or(u16::MAX),
            txsta: bus.addr_of("TXSTA")?,
            baudctl: bus.addr_of("BAUDCTL"),
            txen: b("TXEN")?,
            sync: b("SYNC")?,
            tx9: b("TX9")?,
            tx9d: b("TX9D")?,
            trmt: b("TRMT")?,
            brgh: b("BRGH")?,
            spen: b("SPEN")?,
            rx9: b("RX9")?,
            cren: b("CREN")?,
            adden: b("ADDEN")?,
            ferr: b("FERR")?,
            oerr: b("OERR")?,
            rx9d: b("RX9D")?,
            brg16: b("BRG16"),
            rcidl: b("RCIDL"),
            txif: b("TXIF")?,
            rcif: b("RCIF")?,
            events: Vec::new(),
            brg_ref: SimTime::ZERO,
            pending: None,
            tsr_end: None,
            rx_scan_from: SimTime::ZERO,
            rx_busy: None,
            fifo: VecDeque::new(),
            prev_cren: false,
            notices: Vec::new(),
            said: Vec::new(),
        })
    }

    fn bit(bus: &Bus, (a, b): BitRef) -> bool {
        bus.peek(a) >> b & 1 != 0
    }

    fn set(bus: &mut Bus, (a, b): BitRef, on: bool) {
        bus.hw_set(a, 1 << b, if on { 1 << b } else { 0 });
    }

    fn warn_once(&mut self, cx: &mut TickCx, msg: String) {
        if !self.said.contains(&msg) && cx.warn.len() < 200 {
            self.said.push(msg.clone());
            cx.warn.push(msg);
        }
    }

    /// El periodo de un bit en picosegundos con el BRG actual (tabla 12-3: 64, 16 o 4 por `n + 1` periodos de reloj).
    fn bit_ps(&self, cx: &TickCx) -> f64 {
        let brg16 = self.brg16.is_some_and(|b| Self::bit(cx.bus, b));
        let brgh = Self::bit(cx.bus, self.brgh);
        let lo = u64::from(cx.bus.peek(self.spbrg));
        let n = if brg16 && self.spbrgh != u16::MAX { u64::from(cx.bus.peek(self.spbrgh)) << 8 | lo } else { lo };
        let div: u64 = match (brg16, brgh) {
            (false, false) => 64,
            (false, true) | (true, false) => 16,
            (true, true) => 4,
        };
        (div * (n + 1)) as f64 * (cx.tcy_ps as f64 / 4.0)
    }

    /// El siguiente instante de la rejilla de ciclos de instrucción (que pasa por `t_end`) igual o posterior a `x`.
    fn grid_up(t_end: SimTime, tcy: u64, x: SimTime) -> SimTime {
        if x <= t_end {
            let d = (t_end.0 - x.0) / tcy;
            SimTime(t_end.0 - d * tcy)
        } else {
            let d = (x.0 - t_end.0).div_ceil(tcy);
            SimTime(t_end.0 + d * tcy)
        }
    }

    fn reset_state(&mut self) {
        self.events.clear();
        self.pending = None;
        self.tsr_end = None;
        self.rx_busy = None;
        self.fifo.clear();
        self.prev_cren = false;
    }

    fn schedule_tx(&mut self, cx: &mut TickCx, start: SimTime, p: Pending) {
        let bit_ps = self.bit_ps(cx);
        let edges = crate::lines::Lines::frame(start, bit_ps, p.byte, p.nine.then_some(p.bit9), true);
        for &(t, l) in &edges {
            cx.lines.emit("TX", t, Some(l));
        }
        cx.lines.tx_edges.extend(edges);
        cx.lines.tx_log.push((p.byte, p.nine && p.bit9, start));
        let bits = if p.nine { 11.0 } else { 10.0 };
        self.tsr_end = Some(SimTime(start.0 + (bits * bit_ps).round() as u64));
    }

    fn sample(cx: &TickCx, t: SimTime, tick: u64) -> bool {
        // mayoría de tres muestras: una tick antes, en el centro y una después
        let at = |off: i64| SimTime((t.0 as i64 + off * tick as i64).max(0) as u64);
        [-1, 0, 1].iter().filter(|&&o| cx.lines.rx_level(at(o))).count() >= 2
    }

    /// Busca un carácter: devuelve el cuadro si el flanco de bajada supera la verificación del bit de inicio.
    fn start_frame(&mut self, cx: &mut TickCx, edge: SimTime) -> Option<RxFrame> {
        let bit_ps = self.bit_ps(cx);
        let tick = (bit_ps / 16.0).max(1.0);
        // el reloj de 16× corre libre desde la última escritura del BRG: el flanco se ve en el siguiente tick
        let k = if edge.0 > self.brg_ref.0 { ((edge.0 - self.brg_ref.0) as f64 / tick).ceil() } else { 0.0 };
        let detected = SimTime(self.brg_ref.0 + (k * tick) as u64);
        let t_at = |ticks: f64| SimTime(detected.0 + (ticks * tick) as u64);
        let t = tick as u64;
        if Self::sample(cx, t_at(8.0), t) {
            return None; // el inicio ya no es 0: aborta sin error
        }
        let nbits = if Self::bit(cx.bus, self.rx9) { 9 } else { 8 };
        let mut byte = 0u8;
        let mut bit9 = false;
        for i in 0..nbits {
            let level = Self::sample(cx, t_at(8.0 + 16.0 * (i + 1) as f64), t);
            if i < 8 {
                byte |= (level as u8) << i;
            } else {
                bit9 = level;
            }
        }
        let stop_at = t_at(8.0 + 16.0 * (nbits + 1) as f64);
        let ferr = !Self::sample(cx, stop_at, t);
        Some(RxFrame { detected, complete_at: stop_at, byte, bit9, ferr })
    }

    fn run(&mut self, cx: &mut TickCx) {
        for n in std::mem::take(&mut self.notices) {
            self.warn_once(cx, n);
        }
        let tcy = cx.tcy_ps;
        let spen = Self::bit(cx.bus, self.spen);
        for ev in std::mem::take(&mut self.events) {
            match ev {
                Ev::BrgReset(t) => self.brg_ref = t,
                Ev::Read => {
                    if self.fifo.pop_front().is_none() {
                        self.warn_once(cx, "RCREG leído sin ningún carácter recibido".into());
                    }
                }
                Ev::Tx(t, byte) => {
                    if !spen || !Self::bit(cx.bus, self.txen) {
                        self.warn_once(cx, "TXREG escrito con el transmisor apagado (TXEN o SPEN en 0): falta UART.start".into());
                    }
                    if self.pending.is_some() {
                        self.warn_once(cx, "TXREG escrito antes de que el byte anterior pasara al registro de desplazamiento: se pierde un byte (TXIF aún no era válido)".into());
                    }
                    let nine = Self::bit(cx.bus, self.tx9);
                    self.pending = Some(Pending { byte, nine, bit9: Self::bit(cx.bus, self.tx9d), earliest: Self::grid_up(cx.t_end, tcy, t) });
                }
            }
        }
        if !spen {
            // SPEN = 0 reinicia el EUSART (12.1.2.4/12.1.2.5): sin carácter pendiente, FIFO vacío y sin FERR ni OERR
            self.reset_state();
            for b in [self.ferr, self.oerr, self.rx9d, self.txif, self.rcif] {
                Self::set(cx.bus, b, false);
            }
            Self::set(cx.bus, self.trmt, true);
            if let Some(r) = self.rcidl {
                Self::set(cx.bus, r, true);
            }
            self.rx_scan_from = cx.t_end;
            return;
        }
        if Self::bit(cx.bus, self.sync) {
            self.warn_once(cx, "EUSART en modo síncrono (SYNC = 1): todavía no se modela".into());
            return;
        }

        // ---- transmisor
        if let Some(p) = self.pending {
            let free = self.tsr_end.map(|e| Self::grid_up(cx.t_end, tcy, e)).unwrap_or(p.earliest);
            let start = if free > p.earliest { free } else { p.earliest };
            // la transferencia de TXREG al registro de desplazamiento dura un TCY (12.1.1.2): TXREG queda vacío (y TXIF sube) un ciclo después de que empieza la trama
            if start.0 + tcy <= cx.t_end.0 {
                self.pending = None;
                self.schedule_tx(cx, start, p);
            }
        }
        let txen = Self::bit(cx.bus, self.txen);
        // TXREG vacío = nada pendiente; con el registro de desplazamiento ocupado el carácter espera y TXIF baja al segundo ciclo (p.150)
        let held = self.pending.is_some_and(|p| cx.t_end.0 >= p.earliest.0 + tcy);
        Self::set(cx.bus, self.txif, txen && !held);
        let tsr_busy = self.tsr_end.is_some_and(|e| Self::grid_up(cx.t_end, tcy, e) > cx.t_end);
        Self::set(cx.bus, self.trmt, self.pending.is_none() && !tsr_busy);

        // ---- receptor
        let cren = Self::bit(cx.bus, self.cren);
        if self.prev_cren && !cren {
            Self::set(cx.bus, self.oerr, false); // apagar CREN borra OERR (12.1.2.5)
        }
        self.prev_cren = cren;
        let enabled = cren && !Self::bit(cx.bus, self.oerr);
        if !enabled {
            self.rx_busy = None;
            self.rx_scan_from = cx.t_end;
        }
        while enabled {
            match self.rx_busy {
                Some(f) if f.complete_at <= cx.t_end => {
                    self.rx_busy = None;
                    self.rx_scan_from = f.complete_at;
                    let rx9 = Self::bit(cx.bus, self.rx9);
                    if rx9 && Self::bit(cx.bus, self.adden) && !f.bit9 {
                        continue; // con detección de dirección solo pasan los que traen el noveno bit en 1
                    }
                    if self.fifo.len() >= 2 {
                        Self::set(cx.bus, self.oerr, true); // un tercer carácter completo con el FIFO lleno: se pierde
                        break;
                    }
                    self.fifo.push_back((f.byte, f.ferr, f.bit9));
                }
                Some(_) => break,
                None => match cx.lines.rx_next_falling(self.rx_scan_from) {
                    None => break,
                    Some(edge) => match self.start_frame(cx, edge) {
                        Some(f) => self.rx_busy = Some(f),
                        None => self.rx_scan_from = edge,
                    },
                },
            }
        }
        let enabled = cren; // RCIF vale 1 con el receptor encendido y un carácter sin leer, haya o no desbordamiento
        match self.fifo.front().copied() {
            Some((b, ferr, bit9)) => {
                cx.bus.poke(self.rcreg, b);
                Self::set(cx.bus, self.rx9d, bit9 && Self::bit(cx.bus, self.rx9));
                Self::set(cx.bus, self.ferr, ferr);
                Self::set(cx.bus, self.rcif, enabled);
            }
            None => {
                Self::set(cx.bus, self.rx9d, false);
                Self::set(cx.bus, self.ferr, false);
                Self::set(cx.bus, self.rcif, false);
            }
        }
        if let Some(r) = self.rcidl {
            Self::set(cx.bus, r, self.rx_busy.is_none_or(|f| cx.t_end < f.detected));
        }
    }
}

impl Peripheral for Eusart {
    fn on_write(&mut self, addr: u16, old: u8, new: u8, _path: Path, t: SimTime) {
        if addr == self.txreg {
            self.events.push(Ev::Tx(t, new));
        } else if addr == self.spbrg || addr == self.spbrgh {
            self.events.push(Ev::BrgReset(t));
        } else if addr == self.txsta {
            let sendb = new >> 3 & 1 != 0 && old >> 3 & 1 == 0;
            if sendb {
                self.notices.push("SENDB (carácter de ruptura) todavía no se modela".into());
            }
        } else if Some(addr) == self.baudctl && (new & 0x03) != 0 && (old & 0x03) != (new & 0x03) {
            self.notices.push("ABDEN/WUE (autobaudios y despertar por RX) todavía no se modelan".into());
        }
    }

    fn on_read(&mut self, addr: u16, path: Path, _t: SimTime, value: u8) -> u8 {
        if addr == self.rcreg && path != Path::Debugger {
            self.events.push(Ev::Read);
        }
        value
    }

    fn tick(&mut self, cx: &mut TickCx) {
        self.run(cx);
        // con la UART y el transmisor encendidos, TX es del EUSART
        let on = ["SPEN", "TXEN"].iter().all(|n| cx.bus.bit_of(n).is_some_and(|(a, b)| cx.bus.peek(a) >> b & 1 != 0));
        let level = on.then(|| cx.lines.tx_level(cx.t_end));
        cx.lines.own("TX", level);
    }

    fn tick_asleep(&mut self, cx: &mut TickCx) {
        // dormido el reloj está parado: no se recibe y lo que llegue por RX se pierde (WUE sin modelar)
        self.rx_busy = None;
        self.rx_scan_from = cx.t_end;
    }

    fn reset(&mut self, _kind: ResetKind) {
        self.reset_state();
        self.brg_ref = SimTime::ZERO;
    }
}
