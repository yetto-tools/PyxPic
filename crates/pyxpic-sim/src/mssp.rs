//! El MSSP (DS40001291H capítulo 13): **modo SPI** aquí y **modo I2C** en [`crate::i2c`].
//!
//! - **Maestro** (`SSPM = 0000..0011`): escribir `SSPBUF` empieza el intercambio. Un bit dura 1, 4 o 16 TCY (FOSC/4, /16, /64) o dos periodos de Timer2 (`TMR2/2`). La forma de
//!   onda sigue la figura 13-2: con `CKE = 0` SCK pasa a activo al empezar el bit y `SDO` cambia con ese flanco; con `CKE = 1` el dato ya está antes y SCK se activa a mitad del bit.
//!   `SMP = 0` muestrea SDI a mitad del bit y `SMP = 1` al final. Al terminar el octavo bit el byte pasa a `SSPBUF`, suben `BF` y `SSPIF`. Escribir `SSPBUF` durante un
//!   intercambio sube `WCOL` y se ignora. SCK y SDO solo salen si su TRIS es salida. Durmiendo, el reloj del módulo se para y el intercambio sigue al despertar (13.3.6).
//! - **Esclavo** (`SSPM = 0100/0101`): el reloj lo pone el pin SCK; se muestrea en el flanco de entrada al estado activo y se cambia SDO en el de salida (`CKE = 1`), o se cambia en el
//!   de entrada y se muestrea en el de salida (`CKE = 0`). Con `SSPM = 0100` SS en alto reinicia el contador de bits y deja SDO flotante. Un byte nuevo con `BF = 1` sube `SSPOV`
//!   y el byte nuevo se pierde. Funciona durmiendo y despierta con `SSPIF`.
//! - `SSPBUF` leído devuelve siempre el último byte recibido (el que se escribe va a otro registro); leerlo baja `BF`.
//!
//! No modelado (se avisa): SS como control del maestro SPI, y el latch de la escritura a `SSPBUF` en el primer flanco (lo que cuesta de la escritura al primer flanco se
//! toma como 0; laguna L24). Qué hace un maestro con `BF = 1` al terminar y si el esclavo levanta `SSPIF` con `SSPOV` son lagunas del datasheet (L25).

use crate::bus::{Bus, Path, ResetKind};
use crate::i2c::{I2c, Kind, Wr};
use crate::lines::SpiPin;
use crate::periph::{raise, Peripheral, TickCx};
use crate::time::SimTime;

type BitRef = (u16, u8);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Off,
    Master,
    Slave { ss_control: bool },
    I2c(Kind),
}

/// Un intercambio de maestro en curso, con las horas relativas a `t0`.
struct Xfer {
    t0: SimTime,
    tb: u64,
    tx: u8,
    cke: bool,
    smp: bool,
    ckp: bool,
    /// Eventos de SCK y SDO ya publicados (índice en la lista).
    emitted: usize,
    events: Vec<(u64, Pin, bool)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pin {
    Sck,
    Sdo,
}

pub struct Mssp {
    sspbuf: u16,
    sspcon: u16,
    sspcon2: Option<u16>,
    pr2: u16,
    t2con: u16,
    en: BitRef,
    ckp: BitRef,
    m: [BitRef; 4],
    smp: BitRef,
    cke: BitRef,
    bf: BitRef,
    wcol: BitRef,
    sspov: BitRef,
    tris_sck: Option<BitRef>,
    tris_sdo: Option<BitRef>,
    i2c: Option<I2c>,
    mode: Mode,
    xfer: Option<Xfer>,
    /// Último byte recibido (lo que lee el programa).
    rx_buf: u8,
    sdo: Option<bool>,
    sck: Option<bool>,
    // esclavo
    tx: u8,
    rx: u8,
    count: u8,
    tail: bool,
    scanned: SimTime,
    sdo_z: Option<bool>,
    writes: Vec<(SimTime, u8, u8)>,
    reads: usize,
    said: Vec<String>,
}

impl Mssp {
    pub fn new(bus: &Bus) -> Option<Mssp> {
        let b = |n: &str| bus.bit_of(n);
        Some(Mssp {
            sspbuf: bus.addr_of("SSPBUF")?,
            sspcon: bus.addr_of("SSPCON")?,
            sspcon2: bus.addr_of("SSPCON2"),
            pr2: bus.addr_of("PR2")?,
            t2con: bus.addr_of("T2CON")?,
            en: b("SSPEN")?,
            ckp: b("CKP")?,
            m: [b("SSPM0")?, b("SSPM1")?, b("SSPM2")?, b("SSPM3")?],
            smp: b("SMP")?,
            cke: b("CKE")?,
            bf: b("BF")?,
            wcol: b("WCOL")?,
            sspov: b("SSPOV")?,
            tris_sck: b("TRISC3"),
            tris_sdo: b("TRISC5"),
            i2c: I2c::new(bus),
            mode: Mode::Off,
            xfer: None,
            rx_buf: 0,
            sdo: None,
            sck: None,
            tx: 0,
            rx: 0,
            count: 0,
            tail: false,
            scanned: SimTime::ZERO,
            sdo_z: None,
            writes: Vec::new(),
            reads: 0,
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

    fn current_mode(&self, bus: &Bus) -> Mode {
        if !Self::bit(bus, self.en) {
            return Mode::Off;
        }
        let m = self.m.iter().enumerate().fold(0u8, |a, (i, &b)| a | (Self::bit(bus, b) as u8) << i);
        match m {
            0..=3 => Mode::Master,
            4 => Mode::Slave { ss_control: true },
            5 => Mode::Slave { ss_control: false },
            6 => Mode::I2c(Kind::Slave { start_stop_ints: false }),
            14 => Mode::I2c(Kind::Slave { start_stop_ints: true }),
            8 => Mode::I2c(Kind::Master),
            7 | 15 | 11 | 9 => Mode::I2c(Kind::Detect { start_stop_ints: m == 15 || m == 11 }),
            _ => Mode::Off,
        }
    }

    fn is_output(&self, bus: &Bus, tris: Option<BitRef>) -> bool {
        tris.is_none_or(|t| !Self::bit(bus, t))
    }

    fn drive(&mut self, cx: &mut TickCx, pin: Pin, at: SimTime, level: bool) {
        let (state, out_ok, ok) = match pin {
            Pin::Sck => (&mut self.sck, self.tris_sck, cx.lines.spi_sck_out.last().map(|e| e.1)),
            Pin::Sdo => (&mut self.sdo, self.tris_sdo, cx.lines.spi_sdo_out.last().map(|e| e.1)),
        };
        let _ = ok;
        *state = Some(level);
        let enabled = out_ok.is_none_or(|t| !Self::bit(cx.bus, t));
        if !enabled {
            return;
        }
        let list = if pin == Pin::Sck { &mut cx.lines.spi_sck_out } else { &mut cx.lines.spi_sdo_out };
        if list.last().is_none_or(|e| e.1 != level) {
            list.push((at, level));
            cx.lines.emit(if pin == Pin::Sck { "SCK" } else { "SDO" }, at, Some(level));
        }
    }

    fn bit_ps(&self, cx: &TickCx, m: u8) -> u64 {
        match m {
            0 => cx.tcy_ps,
            1 => cx.tcy_ps * 4,
            2 => cx.tcy_ps * 16,
            _ => {
                // TMR2/2: dos periodos de Timer2 por bit; periodo = (PR2 + 1) · 4 · Tosc · prescaler
                let pre = match cx.bus.peek(self.t2con) & 3 {
                    0 => 1u64,
                    1 => 4,
                    _ => 16,
                };
                2 * (u64::from(cx.bus.peek(self.pr2)) + 1) * cx.tcy_ps * pre
            }
        }
    }

    fn start_master(&mut self, cx: &mut TickCx, t: SimTime, byte: u8) {
        let m = self.m.iter().enumerate().fold(0u8, |a, (i, &b)| a | (Self::bit(cx.bus, b) as u8) << i);
        let tb = self.bit_ps(cx, m);
        let (ckp, cke, smp) = (Self::bit(cx.bus, self.ckp), Self::bit(cx.bus, self.cke), Self::bit(cx.bus, self.smp));
        let active = !ckp;
        let mut events = Vec::new();
        for i in 0..8u64 {
            let bit = byte >> (7 - i) & 1 != 0;
            events.push((i * tb, Pin::Sdo, bit));
            let (on, off) = if cke { (i * tb + tb / 2, (i + 1) * tb) } else { (i * tb, i * tb + tb / 2) };
            events.push((on, Pin::Sck, active));
            events.push((off, Pin::Sck, ckp));
        }
        events.sort_by_key(|e| e.0);
        if !self.is_output(cx.bus, self.tris_sck) || !self.is_output(cx.bus, self.tris_sdo) {
            self.warn_once(cx, "SPI maestro con SCK (RC3) o SDO (RC5) como entrada: ese pin no saca la señal (13.3.2)".into());
        }
        self.xfer = Some(Xfer { t0: t, tb, tx: byte, cke, smp, ckp, emitted: 0, events });
    }

    fn sample_rx(&self, cx: &TickCx, x: &Xfer) -> u8 {
        let mut b = 0u8;
        for i in 0..8u64 {
            // al final del bit el dato anterior todavía es válido (tiempo de retención): se muestrea un instante antes del flanco que cambia el dato
            let at = x.t0.0 + i * x.tb + if x.smp { x.tb - 1 } else { x.tb / 2 };
            b = b << 1 | cx.lines.spi_in_level(SpiPin::Sdi, SimTime(at)) as u8;
        }
        let _ = (x.cke, x.ckp, x.tx);
        b
    }

    fn deliver(&mut self, cx: &mut TickCx, byte: u8, slave: bool) {
        if Self::bit(cx.bus, self.bf) && slave {
            Self::set(cx.bus, self.sspov, true); // el byte nuevo se pierde
        } else {
            self.rx_buf = byte;
            Self::set(cx.bus, self.bf, true);
        }
        raise(cx, "SSPIF");
    }

    fn run_master(&mut self, cx: &mut TickCx, asleep: bool) {
        for (t, new, old) in std::mem::take(&mut self.writes) {
            let _ = old;
            if self.xfer.is_some() {
                Self::set(cx.bus, self.wcol, true);
            } else {
                self.start_master(cx, t, new);
            }
        }
        let Some(mut x) = self.xfer.take() else { return };
        // en TMR2/2 el reloj de bit es la salida de Timer2: con TMR2ON = 0 no hay reloj y el intercambio queda detenido donde estaba (§13.3.2; la errata
        // DS80000302K punto 2 recomienda por eso parar Timer2 antes de cargar SSPBUF)
        let m = self.m.iter().enumerate().fold(0u8, |a, (i, &b)| a | (Self::bit(cx.bus, b) as u8) << i);
        let timer2_stopped = m == 3 && cx.bus.peek(self.t2con) & 0x04 == 0;
        if asleep || timer2_stopped {
            // el reloj del módulo está parado: el intercambio no avanza
            x.t0 = SimTime(x.t0.0 + cx.tcy_ps);
            self.xfer = Some(x);
            return;
        }
        while x.emitted < x.events.len() {
            let (off, pin, lvl) = x.events[x.emitted];
            let at = SimTime(x.t0.0 + off);
            if at > cx.t_end {
                break;
            }
            self.drive(cx, pin, at, lvl);
            x.emitted += 1;
        }
        if cx.t_end.0 >= x.t0.0 + 8 * x.tb {
            let byte = self.sample_rx(cx, &x);
            self.deliver(cx, byte, false);
        } else {
            self.xfer = Some(x);
        }
    }

    fn run_slave(&mut self, cx: &mut TickCx, ss_control: bool) {
        let from = self.scanned;
        self.scanned = cx.t_end;
        // SS
        let ss_high = ss_control && cx.lines.spi_in_level(SpiPin::Ss, cx.t_end);
        if ss_control {
            let edges = cx.lines.spi_in_edges(SpiPin::Ss, from, cx.t_end);
            if ss_high || edges.iter().any(|e| e.1) {
                self.count = 0;
                self.tail = false;
            }
            let z = ss_high;
            if self.sdo_z != Some(z) {
                self.sdo_z = Some(z);
                cx.lines.spi_sdo_z.push((cx.t_end, z));
            }
        }
        if !self.is_output(cx.bus, self.tris_sdo) {
            self.warn_once(cx, "SPI esclavo con SDO (RC5) como entrada: no saca datos (13.3.2)".into());
        }
        if self.tris_sck.is_some_and(|t| !Self::bit(cx.bus, t)) {
            self.warn_once(cx, "SPI esclavo con SCK (RC3) como salida: debe ser entrada (13.3.2)".into());
        }
        if Self::bit(cx.bus, self.smp) {
            self.warn_once(cx, "SPI esclavo con SMP = 1: debe estar en 0 (13.3.4)".into());
        }
        let cke = Self::bit(cx.bus, self.cke);
        let ckp = Self::bit(cx.bus, self.ckp);
        let active = !ckp;
        for (t, new, _old) in std::mem::take(&mut self.writes) {
            if self.count > 0 {
                Self::set(cx.bus, self.wcol, true);
            } else {
                self.tx = new;
                if cke && self.sdo.is_some() && !ss_high {
                    self.drive(cx, Pin::Sdo, t, new >> 7 & 1 != 0);
                }
            }
        }
        if ss_high {
            return;
        }
        // SS acaba de bajar con CKE = 1: el primer bit ya está en SDO antes del primer flanco
        if cke && self.sdo.is_none() {
            let b = self.tx >> 7 & 1 != 0;
            self.drive(cx, Pin::Sdo, from, b);
        }
        for (t, lvl) in cx.lines.spi_in_edges(SpiPin::Sck, from, cx.t_end) {
            let leading = lvl == active;
            let bit = 7 - self.count.min(7);
            if leading {
                if cke {
                    self.sample(cx, t);
                } else {
                    self.drive(cx, Pin::Sdo, t, self.tx >> bit & 1 != 0);
                }
            } else if cke {
                if self.tail {
                    self.tail = false;
                }
                let b = 7 - self.count.min(7);
                self.drive(cx, Pin::Sdo, t, self.tx >> b & 1 != 0);
            } else {
                self.sample(cx, t);
            }
        }
    }

    fn sample(&mut self, cx: &mut TickCx, t: SimTime) {
        let sdi = cx.lines.spi_in_level(SpiPin::Sdi, t);
        self.rx = self.rx << 1 | sdi as u8;
        self.count += 1;
        if self.count == 8 {
            self.count = 0;
            self.tail = true;
            let r = self.rx;
            // lo que queda en SSPSR se vuelve a sacar si el programa no escribe otro byte
            self.tx = r;
            self.deliver(cx, r, true);
        }
    }

    fn run(&mut self, cx: &mut TickCx, asleep: bool) {
        let mode = self.current_mode(cx.bus);
        if mode != self.mode {
            self.xfer = None;
            self.count = 0;
            self.tail = false;
            self.sdo = None;
            self.sck = None;
            self.sdo_z = None;
            self.scanned = cx.t_end;
            if let Some(i) = self.i2c.as_mut() {
                // al entrar o salir del modo I2C el bus se suelta y se empieza de cero
                if matches!(mode, Mode::I2c(_)) || matches!(self.mode, Mode::I2c(_)) {
                    i.restart(cx);
                }
                if !matches!(mode, Mode::I2c(_)) {
                    i.release_pins(cx);
                }
            }
            if let Mode::I2c(Kind::Detect { .. }) = mode {
                self.warn_once(cx, "MSSP en modo I2C de 10 bits, de maestro por firmware o con máscara: no se modela; solo se detectan Start y Stop".into());
            }
            self.mode = mode;
        }
        for _ in 0..std::mem::take(&mut self.reads) {
            Self::set(cx.bus, self.bf, false);
        }
        match mode {
            Mode::Master => self.run_master(cx, asleep),
            Mode::Slave { ss_control } => self.run_slave(cx, ss_control),
            Mode::I2c(kind) => {
                self.writes.clear();
                if let Some(i) = self.i2c.as_mut() {
                    i.run(cx, kind, asleep);
                    self.rx_buf = i.rx_buf;
                }
            }
            Mode::Off => {
                self.writes.clear();
                if let Some(i) = self.i2c.as_mut() {
                    i.events.clear();
                }
            }
        }
        // SCK y SDO son del módulo mientras es maestro (o esclavo para SDO) y su TRIS los deja salir
        let sck_on = mode == Mode::Master && self.is_output(cx.bus, self.tris_sck);
        let sdo_on = matches!(mode, Mode::Master | Mode::Slave { .. }) && self.is_output(cx.bus, self.tris_sdo) && self.sdo_z != Some(true);
        cx.lines.own("SCK", if sck_on { self.sck } else { None });
        cx.lines.own("SDO", if sdo_on { self.sdo } else { None });
        // el registro lee siempre lo recibido
        cx.bus.poke(self.sspbuf, self.rx_buf);
    }
}

impl Peripheral for Mssp {
    fn on_read(&mut self, addr: u16, path: Path, _t: SimTime, value: u8) -> u8 {
        if addr == self.sspbuf && path != Path::Debugger {
            self.reads += 1;
        }
        value
    }

    fn on_write(&mut self, addr: u16, old: u8, new: u8, _path: Path, t: SimTime) {
        if addr == self.sspbuf {
            self.writes.push((t, new, old));
        }
        if let Some(i) = self.i2c.as_mut() {
            if addr == self.sspbuf {
                i.events.push((t, Wr::Buf(new)));
            } else if addr == self.sspcon {
                i.events.push((t, Wr::Con(old, new)));
            } else if Some(addr) == self.sspcon2 {
                i.events.push((t, Wr::Con2(old, new)));
            }
        }
    }

    fn tick(&mut self, cx: &mut TickCx) {
        self.run(cx, false);
    }

    fn tick_asleep(&mut self, cx: &mut TickCx) {
        self.run(cx, true);
    }

    fn reset(&mut self, _kind: ResetKind) {
        self.mode = Mode::Off;
        self.xfer = None;
        self.count = 0;
        self.tail = false;
        self.sdo = None;
        self.sck = None;
        self.sdo_z = None;
        self.writes.clear();
        self.reads = 0;
        self.rx_buf = 0;
        if let Some(i) = self.i2c.as_mut() {
            i.reset();
        }
    }
}
