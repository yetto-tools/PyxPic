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
//! **Modo síncrono** (12.4, `SYNC = 1`; sin inicio ni parada, medio dúplex por RX/DT con el reloj en TX/CK). Cada bit dura `(n + 1)` ciclos de instrucción (`FOSC / (4 · (n + 1))`, tabla 12-3).
//! - **Maestro** (`CSRC = 1`): CK reposa en `SCKP` y solo se mueve mientras envía o recibe. El dato cambia en el flanco **de salida del reposo** de CK (el principal) y vale hasta el siguiente;
//!   se muestrea en el flanco de vuelta. Enviar: escribir `TXREG`. Recibir: `SREN` genera los reloj de un carácter y se borra solo; `CREN` genera reloj continuo hasta que se apaga (a mitad de
//!   un carácter el reloj se para al instante y el parcial se descarta). RX/DT deja de manejarse al recibir. FIFO de dos, `OERR`, `RX9` y `ADDEN` como en asíncrono (sin `FERR`).
//! - **Esclavo** (`CSRC = 0`): el reloj llega por CK; recibe con `CREN` (siempre activo, `SREN` no cuenta) y envía lo que haya en `TXREG`, un bit en cada flanco principal. Funcionan durmiendo.
//!
//! **Carácter de ruptura** (12.3.3): con `SENDB` y `TXEN`, la siguiente escritura de `TXREG` (su valor se ignora) envía inicio y 12 ceros (13 bits en 0) y la parada; el hardware borra
//! `SENDB` al terminar la parada. `TXIF` y `TRMT` se comportan como en un carácter normal.
//!
//! **Autobaudios** (12.3.1, `ABDEN`): el receptor queda en reposo; tras el primer flanco de bajada (inicio), el contador de 16 bits `SPBRGH:SPBRG` cuenta con el reloj de la tabla 12-6 desde
//! el **primer flanco de subida** hasta el **quinto** (el de un 0x55 llega al final del octavo bit). Al llegar se borra `ABDEN`, sube `RCIF` (con un 0x00 en `RCREG` que se descarta),
//! el valor queda en el par `SPBRGH:SPBRG` (sin restar 1: eso lo hace el usuario) y si el contador desbordó sube `ABDOVF`. No se valida que el carácter sea 0x55.
//!
//! **Despertar por ruptura** (12.3.2, `WUE`, con `CREN`): el receptor no recibe; el primer flanco de bajada de RX sube `RCIF` (con un 0x00 en `RCREG`, también durmiendo, y despierta el
//! chip si las interrupciones lo permiten) y el flanco de subida siguiente borra `WUE`. Con `ABDEN` a la vez, los autobaudios corren sobre el carácter que sigue a la ruptura.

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
    /// La hora de inicio de la trama ya publicada en el pin (se publica en cuanto se conoce, no cuando termina la transferencia a TSR: el pin cambia a su hora, sin retraso)
    /// y el fin del registro de desplazamiento que tenía antes, por si el byte se pierde por una segunda escritura.
    sched: Option<(SimTime, Option<SimTime>)>,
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

/// Un carácter que el maestro síncrono está recibiendo: su reloj ya está publicado; los bits se muestrean al terminar.
#[derive(Clone, Copy, Debug)]
struct SyncRx {
    start: SimTime,
    nbits: u8,
    tb: u64,
}

/// El registro de desplazamiento de un esclavo síncrono: lo que lleva y cuántos bits ya salieron.
#[derive(Clone, Copy, Debug, Default)]
struct SlaveTx {
    active: Option<(u8, bool, bool)>,
    sent: u8,
}

pub struct Eusart {
    txreg: u16,
    rcreg: u16,
    spbrg: u16,
    spbrgh: u16,
    txen: BitRef,
    sendb: Option<BitRef>,
    wue: Option<BitRef>,
    abden: Option<BitRef>,
    abdovf: Option<BitRef>,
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
    csrc: BitRef,
    sren: BitRef,
    sckp: Option<BitRef>,
    sync_rx: Option<SyncRx>,
    /// El siguiente carácter de recepción continua empieza aquí (el maestro sigue sin pausa).
    rx_next: SimTime,
    slave: SlaveTx,
    slave_rx: (u8, u16),
    slave_t: SimTime,
    events: Vec<Ev>,
    brg_ref: SimTime,
    pending: Option<Pending>,
    tsr_end: Option<SimTime>,
    rx_scan_from: SimTime,
    rx_busy: Option<RxFrame>,
    fifo: VecDeque<(u8, bool, bool)>,
    prev_cren: bool,
    /// Fin de la parada del carácter de ruptura en curso: entonces el hardware borra `SENDB`.
    brk_end: Option<SimTime>,
    /// Desde cuándo vigila los autobaudios.
    abd_from: Option<SimTime>,
    /// Hay una secuencia de autobaudios en marcha (ya vio el inicio).
    abd_busy: bool,
    /// Desde cuándo espera el despertar y, si ya cayó RX, cuándo.
    wue_from: Option<SimTime>,
    wue_fell: Option<SimTime>,
    /// ¿Se publicó ya el nivel de reposo de TX (alto) en el pin? Con SPEN y TXEN el EUSART asíncrono maneja la línea a 1 aunque no transmita.
    tx_idle_out: bool,
    /// Un flanco de bajada de RX ya detectado cuyo carácter aún no ha terminado (solo con entradas en vivo): el receptor sigue ocupado hasta su final.
    rx_wait: Option<SimTime>,
    /// Fin del tick anterior.
    prev_t: SimTime,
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
            txen: b("TXEN")?,
            sendb: b("SENDB"),
            wue: b("WUE"),
            abden: b("ABDEN"),
            abdovf: b("ABDOVF"),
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
            csrc: b("CSRC")?,
            sren: b("SREN")?,
            sckp: b("SCKP"),
            sync_rx: None,
            rx_next: SimTime::ZERO,
            slave: SlaveTx::default(),
            slave_rx: (0, 0),
            slave_t: SimTime::ZERO,
            events: Vec::new(),
            brg_ref: SimTime::ZERO,
            pending: None,
            tsr_end: None,
            rx_scan_from: SimTime::ZERO,
            rx_busy: None,
            fifo: VecDeque::new(),
            prev_cren: false,
            brk_end: None,
            abd_from: None,
            abd_busy: false,
            wue_from: None,
            wue_fell: None,
            tx_idle_out: false,
            rx_wait: None,
            prev_t: SimTime::ZERO,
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
        self.sync_rx = None;
        self.slave = SlaveTx::default();
        self.slave_rx = (0, 0);
        self.brk_end = None;
        self.abd_from = None;
        self.abd_busy = false;
        self.wue_from = None;
        self.wue_fell = None;
    }

    fn schedule_tx(&mut self, cx: &mut TickCx, start: SimTime, p: Pending) {
        let bit_ps = self.bit_ps(cx);
        // (con una ruptura ya en marcha SENDB lo mantiene el hardware hasta su parada: el carácter siguiente, aunque se publique antes, no es otra ruptura)
        if self.brk_end.is_none() && self.sendb.is_some_and(|b| Self::bit(cx.bus, b)) {
            // carácter de ruptura: inicio y 12 ceros (13 bits en 0), y la parada; el valor de TXREG se ignora
            let rise = SimTime(start.0 + (13.0 * bit_ps).round() as u64);
            for (t, l) in [(start, false), (rise, true)] {
                cx.lines.emit("TX", t, Some(l));
                cx.lines.tx_edges.push((t, l));
            }
            let end = SimTime(start.0 + (14.0 * bit_ps).round() as u64);
            self.tsr_end = Some(end);
            self.brk_end = Some(end);
            return;
        }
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
        if cx.lines.live_inputs {
            let nb = if Self::bit(cx.bus, self.rx9) { 9.0 } else { 8.0 };
            if t_at(8.0 + 16.0 * (nb + 1.0)).0 + t > cx.t_end.0 {
                self.rx_wait = Some(detected);
                return None;
            }
        }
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

    /// Presenta el FIFO en `RCREG`, `RX9D`, `FERR` y `RCIF` (común a los dos modos).
    fn present_rx(&mut self, cx: &mut TickCx, enabled: bool) {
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
    }

    /// Un carácter completo al FIFO con las reglas de 12.1.2.5 (dos posiciones, `OERR`, `ADDEN`). Devuelve `false` si se perdió por desbordamiento.
    fn push_char(&mut self, cx: &mut TickCx, byte: u8, bit9: bool) -> bool {
        if Self::bit(cx.bus, self.rx9) && Self::bit(cx.bus, self.adden) && !bit9 {
            return true; // con detección de dirección solo pasan los que traen el noveno bit en 1
        }
        if self.fifo.len() >= 2 {
            Self::set(cx.bus, self.oerr, true);
            return false;
        }
        self.fifo.push_back((byte, false, bit9));
        true
    }

    /// El modo síncrono (12.4).
    fn run_sync(&mut self, cx: &mut TickCx) {
        let tcy = cx.tcy_ps;
        let master = Self::bit(cx.bus, self.csrc);
        let idle = self.sckp.is_some_and(|b| Self::bit(cx.bus, b));
        let lo = u64::from(cx.bus.peek(self.spbrg));
        let n = if self.brg16.is_some_and(|b| Self::bit(cx.bus, b)) && self.spbrgh != u16::MAX { u64::from(cx.bus.peek(self.spbrgh)) << 8 | lo } else { lo };
        let tb = (n + 1) * tcy; // un bit = n + 1 ciclos de instrucción
        let txen = Self::bit(cx.bus, self.txen);
        let cren = Self::bit(cx.bus, self.cren);
        let sren = Self::bit(cx.bus, self.sren);
        let t_end = cx.t_end;

        // ---- transmisor
        if let Some(p) = self.pending {
            if master {
                let free = self.tsr_end.map(|e| Self::grid_up(t_end, tcy, e)).unwrap_or(p.earliest);
                let start = if free > p.earliest { free } else { p.earliest };
                if start.0 + tcy <= t_end.0 {
                    self.pending = None;
                    let nbits = if p.nine { 9u64 } else { 8 };
                    for i in 0..nbits {
                        let bit = if i < 8 { p.byte >> i & 1 != 0 } else { p.bit9 };
                        let lead = SimTime(start.0 + i * tb);
                        cx.lines.emit("DT", lead, Some(bit));
                        cx.lines.emit("CK", lead, Some(!idle));
                        cx.lines.emit("CK", SimTime(lead.0 + tb / 2), Some(idle));
                    }
                    cx.lines.tx_log.push((p.byte, p.nine && p.bit9, start));
                    self.tsr_end = Some(SimTime(start.0 + nbits * tb));
                }
            } else if self.slave.active.is_none() && p.earliest.0 + tcy <= t_end.0 {
                self.pending = None;
                self.slave = SlaveTx { active: Some((p.byte, p.nine, p.bit9)), sent: 0 };
                cx.lines.tx_log.push((p.byte, p.nine && p.bit9, t_end));
            }
        }
        let held = self.pending.is_some_and(|p| t_end.0 >= p.earliest.0 + tcy);
        Self::set(cx.bus, self.txif, txen && !held);
        let tsr_busy = if master { self.tsr_end.is_some_and(|e| Self::grid_up(t_end, tcy, e) > t_end) } else { self.slave.active.is_some() };
        Self::set(cx.bus, self.trmt, self.pending.is_none() && !tsr_busy);

        // el maestro mantiene CK en su nivel de reposo mientras no haya reloj programado
        if master && self.sync_rx.is_none() && self.tsr_end.is_none_or(|e| e <= t_end) {
            cx.lines.emit("CK", t_end, Some(idle));
        }

        // ---- receptor
        if self.prev_cren && !cren {
            Self::set(cx.bus, self.oerr, false);
        }
        self.prev_cren = cren;
        let rx_on = cren || sren; // solo lo usa el maestro: el esclavo recibe con CREN y no mira SREN
        let blocked = Self::bit(cx.bus, self.oerr);
        if master {
            if !rx_on || blocked {
                // el reloj se para al instante y el carácter parcial se descarta
                if self.sync_rx.take().is_some() {
                    cx.lines.retract_after("CK", t_end);
                    cx.lines.emit("CK", t_end, Some(idle));
                }
            }
            if let Some(r) = self.sync_rx {
                let done = SimTime(r.start.0 + (u64::from(r.nbits) - 1) * r.tb + r.tb / 2);
                if done <= t_end {
                    self.sync_rx = None;
                    let (mut byte, mut bit9) = (0u8, false);
                    for i in 0..u64::from(r.nbits) {
                        // se muestrea en el flanco de vuelta de cada pulso
                        let level = cx.lines.rx_level(SimTime(r.start.0 + i * r.tb + r.tb / 2));
                        if i < 8 {
                            byte |= (level as u8) << i;
                        } else {
                            bit9 = level;
                        }
                    }
                    self.push_char(cx, byte, bit9);
                    if sren && !cren {
                        Self::set(cx.bus, self.sren, false); // SREN se borra al terminar un carácter
                    }
                }
            }
            let sren_now = Self::bit(cx.bus, self.sren);
            if self.sync_rx.is_none() && (cren || sren_now) && !Self::bit(cx.bus, self.oerr) {
                let nbits = if Self::bit(cx.bus, self.rx9) { 9u8 } else { 8 };
                // sin pausa tras un carácter de recepción continua; si no, en el siguiente ciclo
                let start = if self.rx_next >= t_end && cren { self.rx_next } else { SimTime(t_end.0) };
                for i in 0..u64::from(nbits) {
                    let lead = SimTime(start.0 + i * tb);
                    cx.lines.emit("CK", lead, Some(!idle));
                    cx.lines.emit("CK", SimTime(lead.0 + tb / 2), Some(idle));
                }
                self.sync_rx = Some(SyncRx { start, nbits, tb });
                self.rx_next = SimTime(start.0 + u64::from(nbits) * tb);
            }
        } else {
            self.slave_clock(cx, idle, cren);
        }
        // RCIF vale 1 mientras haya un carácter sin leer, también después de que SREN se borre solo
        self.present_rx(cx, true);

        // ---- dueños de los pines
        let receiving = cren || (master && Self::bit(cx.bus, self.sren));
        if master {
            let ck = cx.lines.out_level("CK", t_end).or(Some(idle));
            cx.lines.own("CK", ck);
        } else {
            cx.lines.own("CK", None);
        }
        let dt_driven = (master && txen && !receiving) || (!master && txen && !cren);
        let dt = cx.lines.out_level("DT", t_end).or(Some(true));
        cx.lines.own("DT", if dt_driven { dt } else { None });
        if let Some(r) = self.rcidl {
            Self::set(cx.bus, r, self.sync_rx.is_none());
        }
    }

    /// Despertar por ruptura (`WUE`) y autobaudios (`ABDEN`): devuelve `true` si el receptor normal queda en reposo en este ciclo.
    fn wake_and_baud(&mut self, cx: &mut TickCx) -> bool {
        let wue_on = self.wue.is_some_and(|b| Self::bit(cx.bus, b));
        let abd_on = self.abden.is_some_and(|b| Self::bit(cx.bus, b));
        if !wue_on {
            self.wue_from = None;
            self.wue_fell = None;
        }
        if !abd_on {
            self.abd_from = None;
            self.abd_busy = false;
        }
        let mut finished_wue_at = None;
        if wue_on {
            let from = *self.wue_from.get_or_insert(self.prev_t);
            match self.wue_fell {
                None => {
                    if let Some(tf) = cx.lines.rx_next_falling(from).filter(|&t| t <= cx.t_end) {
                        self.wue_fell = Some(tf);
                        // el despertar sube RCIF con un 0x00 que el usuario descarta
                        if self.fifo.len() >= 2 {
                            Self::set(cx.bus, self.oerr, true);
                        } else {
                            self.fifo.push_back((0, false, false));
                        }
                    }
                }
                Some(tf) => {
                    if let Some(&(tr, _)) = cx.lines.rx_edges_after(tf).iter().find(|e| e.1).filter(|e| e.0 <= cx.t_end) {
                        if let Some(b) = self.wue {
                            Self::set(cx.bus, b, false);
                        }
                        self.wue_from = None;
                        self.wue_fell = None;
                        self.rx_scan_from = tr;
                        finished_wue_at = Some(tr);
                    }
                }
            }
        }
        if abd_on {
            if let Some(tr) = finished_wue_at {
                self.abd_from = Some(tr); // con WUE, los autobaudios miden el carácter que sigue a la ruptura
            }
            if !(wue_on && finished_wue_at.is_none()) && !self.wue.is_some_and(|b| Self::bit(cx.bus, b)) {
                self.run_abd(cx);
            }
        }
        // el receptor sigue en reposo solo mientras WUE o ABDEN sigan puestos tras este ciclo
        self.wue.is_some_and(|b| Self::bit(cx.bus, b)) || self.abden.is_some_and(|b| Self::bit(cx.bus, b))
    }

    /// Autobaudios: mide del primer al quinto flanco de subida tras el inicio con el reloj de la tabla 12-6.
    fn run_abd(&mut self, cx: &mut TickCx) {
        let from = *self.abd_from.get_or_insert(self.prev_t);
        let edges = cx.lines.rx_edges_after(from);
        let Some(fall) = edges.iter().position(|e| !e.1) else {
            self.abd_busy = false;
            return;
        };
        if edges[fall].0 > cx.t_end {
            self.abd_busy = false;
            return;
        }
        self.abd_busy = true;
        let rises: Vec<SimTime> = edges[fall..].iter().filter(|e| e.1).map(|e| e.0).collect();
        let brg16 = self.brg16.is_some_and(|b| Self::bit(cx.bus, b));
        let brgh = Self::bit(cx.bus, self.brgh);
        let div: u64 = match (brg16, brgh) {
            (false, false) => 512,
            (false, true) | (true, false) => 128,
            (true, true) => 32,
        };
        let tick = (div * cx.tcy_ps) as f64 / 4.0;
        let Some(&r1) = rises.first() else { return };
        if r1 > cx.t_end {
            return;
        }
        let overflow_at = r1.0 as f64 + 65536.0 * tick;
        if let Some(b) = self.abdovf {
            if cx.t_end.0 as f64 >= overflow_at && rises.get(4).is_none_or(|r| r.0 as f64 >= overflow_at) {
                Self::set(cx.bus, b, true);
            }
        }
        let Some(&r5) = rises.get(4).filter(|&&r| r <= cx.t_end) else { return };
        let ticks = ((r5.0 - r1.0) as f64 / tick + 1e-3).floor() as u64;
        cx.bus.poke(self.spbrg, ticks as u8);
        if self.spbrgh != u16::MAX {
            cx.bus.poke(self.spbrgh, (ticks >> 8) as u8);
        }
        if ticks > 0xFFFF {
            if let Some(b) = self.abdovf {
                Self::set(cx.bus, b, true);
            }
        }
        if let Some(b) = self.abden {
            Self::set(cx.bus, b, false);
        }
        if self.fifo.len() < 2 {
            self.fifo.push_back((0, false, false));
        }
        self.brg_ref = r5;
        self.rx_scan_from = r5;
        self.abd_from = None;
        self.abd_busy = false;
    }

    /// El esclavo síncrono: procesa los flancos del reloj externo que llegaron en este ciclo.
    fn slave_clock(&mut self, cx: &mut TickCx, idle: bool, cren: bool) {
        let from = self.slave_t;
        self.slave_t = cx.t_end;
        let Some((port, bit)) = cx.lines.pin_of("CK") else { return };
        for t in cx.lines.pin_ext_edge_times(port, bit, from, cx.t_end) {
            let level = cx.lines.pin_ext_at(port, bit, t).unwrap_or(idle);
            if level != idle {
                // flanco principal: sale el siguiente bit del carácter
                if let Some((byte, nine, bit9)) = self.slave.active {
                    let k = self.slave.sent;
                    let nbits = if nine { 9 } else { 8 };
                    if k < nbits {
                        let b = if k < 8 { byte >> k & 1 != 0 } else { bit9 };
                        cx.lines.emit("DT", t, Some(b));
                        self.slave.sent += 1;
                    }
                }
            } else {
                // flanco de vuelta: se muestrea RX/DT y, si ya salieron todos los bits, el registro queda libre
                if let Some((_, nine, _)) = self.slave.active {
                    if self.slave.sent == if nine { 9 } else { 8 } {
                        self.slave = SlaveTx::default();
                    }
                }
                if cren && !Self::bit(cx.bus, self.oerr) {
                    let nbits = if Self::bit(cx.bus, self.rx9) { 9 } else { 8 };
                    let d = cx.lines.rx_level(t);
                    self.slave_rx.1 |= (d as u16) << self.slave_rx.0;
                    self.slave_rx.0 += 1;
                    if self.slave_rx.0 == nbits {
                        let (byte, bit9) = (self.slave_rx.1 as u8, nbits == 9 && self.slave_rx.1 >> 8 & 1 != 0);
                        self.slave_rx = (0, 0);
                        self.push_char(cx, byte, bit9);
                    }
                } else {
                    self.slave_rx = (0, 0);
                }
            }
        }
    }

    fn run(&mut self, cx: &mut TickCx) {
        let tcy = cx.tcy_ps;
        let spen = Self::bit(cx.bus, self.spen);
        // ---- línea TX en reposo: el pin la saca a 1 mientras SPEN y TXEN estén activos (asíncrono)
        let async_tx = spen && Self::bit(cx.bus, self.txen) && !Self::bit(cx.bus, self.sync);
        if async_tx && !self.tx_idle_out {
            cx.lines.emit("TX", SimTime(cx.t_end.0.saturating_sub(tcy)), Some(true));
            self.tx_idle_out = true;
        } else if !async_tx && self.tx_idle_out && self.pending.is_none() && self.tsr_end.is_none_or(|e| e <= cx.t_end) {
            // el puerto publica la suelta (`None`) por su cuenta cuando el pin deja de tener dueño: aquí solo se apaga la bandera
            self.tx_idle_out = false;
        }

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
                    if let Some(old) = self.pending {
                        self.warn_once(cx, "TXREG escrito antes de que el byte anterior pasara al registro de desplazamiento: se pierde un byte (TXIF aún no era válido)".into());
                        // la trama del byte perdido ya estaba publicada: se retira
                        if let Some((start, prev)) = old.sched {
                            cx.lines.retract_tx(start);
                            self.tsr_end = prev;
                        }
                    }
                    let nine = Self::bit(cx.bus, self.tx9);
                    self.pending = Some(Pending { byte, nine, bit9: Self::bit(cx.bus, self.tx9d), earliest: Self::grid_up(cx.t_end, tcy, t), sched: None });
                }
            }
        }
        if !spen {
            // lo que aún no había empezado a salir por el pin no sale
            if let Some((start, _)) = self.pending.and_then(|p| p.sched).filter(|s| s.0 > cx.t_end) {
                cx.lines.retract_tx(start);
            }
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
            self.run_sync(cx);
            return;
        }
        self.sync_rx = None;

        // ---- transmisor
        if self.brk_end.is_some_and(|e| e <= cx.t_end) {
            self.brk_end = None;
            if let Some(b) = self.sendb {
                Self::set(cx.bus, b, false); // el hardware borra SENDB al enviar la parada
            }
        }
        if let Some(mut p) = self.pending {
            if p.sched.is_none() {
                let free = self.tsr_end.map(|e| Self::grid_up(cx.t_end, tcy, e)).unwrap_or(p.earliest);
                let start = if free > p.earliest { free } else { p.earliest };
                // el pin cambia a la hora de inicio de la trama aunque el periférico lo sepa un ciclo antes: se publica ya, para que el circuito lo vea a su hora
                p.sched = Some((start, self.tsr_end));
                self.pending = Some(p);
                self.schedule_tx(cx, start, p);
            }
            // la transferencia de TXREG al registro de desplazamiento dura un TCY (12.1.1.2): TXREG queda vacío (y TXIF sube) un ciclo después de que empieza la trama
            if p.sched.is_some_and(|s| s.0 .0 + tcy <= cx.t_end.0) {
                self.pending = None;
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
        let held = self.wake_and_baud(cx);
        let enabled = cren && !Self::bit(cx.bus, self.oerr) && !held;
        if !enabled {
            self.rx_busy = None;
            self.rx_scan_from = cx.t_end;
        }
        loop {
            if !enabled {
                break;
            }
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
                    None => {
                        self.rx_wait = None;
                        break;
                    }
                    Some(edge) => {
                        self.rx_wait = None;
                        match self.start_frame(cx, edge) {
                            Some(f) => self.rx_busy = Some(f),
                            None if self.rx_wait.is_some() => break,
                            None => self.rx_scan_from = edge,
                        }
                    }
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
            Self::set(cx.bus, r, self.rx_busy.is_none_or(|f| cx.t_end < f.detected) && self.rx_wait.is_none() && !self.abd_busy);
        }
    }
}

impl Peripheral for Eusart {
    fn on_write(&mut self, addr: u16, _old: u8, new: u8, _path: Path, t: SimTime) {
        if addr == self.txreg {
            self.events.push(Ev::Tx(t, new));
        } else if addr == self.spbrg || addr == self.spbrgh {
            self.events.push(Ev::BrgReset(t));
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
        self.prev_t = cx.t_end;
        // con la UART y el transmisor encendidos, TX es del EUSART (en modo síncrono, CK y DT los fija `run_sync`)
        if !Self::bit(cx.bus, self.sync) {
            let on = ["SPEN", "TXEN"].iter().all(|n| cx.bus.bit_of(n).is_some_and(|(a, b)| cx.bus.peek(a) >> b & 1 != 0));
            let level = on.then(|| cx.lines.tx_level(cx.t_end));
            cx.lines.own("TX", level);
        }
    }

    fn tick_asleep(&mut self, cx: &mut TickCx) {
        // el esclavo síncrono sigue el reloj externo durmiendo (12.4.2); en los demás casos el reloj está parado: no se recibe y lo que llegue por RX se pierde (WUE sin modelar)
        if Self::bit(cx.bus, self.spen) && Self::bit(cx.bus, self.sync) && !Self::bit(cx.bus, self.csrc) {
            self.run_sync(cx);
            return;
        }
        if Self::bit(cx.bus, self.spen) && !Self::bit(cx.bus, self.sync) && Self::bit(cx.bus, self.cren) && self.wue.is_some_and(|b| Self::bit(cx.bus, b)) {
            // despertar por ruptura: sin reloj del EUSART, RX sigue vigilado y RCIF despierta al chip
            self.wake_and_baud(cx);
            self.present_rx(cx, true);
        } else {
            self.rx_busy = None;
            self.rx_scan_from = cx.t_end;
        }
        self.prev_t = cx.t_end;
    }

    fn reset(&mut self, _kind: ResetKind) {
        self.reset_state();
        self.brg_ref = SimTime::ZERO;
    }
}
