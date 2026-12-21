//! El MSSP en modo I2C (DS40001291H 13.4): maestro de 7 bits y esclavo de 7 bits con llamada general y estiramiento de reloj.
//!
//! Todo ocurre sobre el bus de colector abierto de [`crate::lines::I2cBus`]: el chip solo tira de SDA/SCL a masa o las suelta, y el nivel es lo que resulta con los demás.
//!
//! **Maestro** (`SSPM = 1000`): `TBRG = (SSPADD + 1) · TCY / 2` (el BRG cuenta dos veces por TCY; `FSCL = FOSC / (4 · (SSPADD + 1))`). Una operación a la vez, sin cola: escribir `SSPBUF` o
//! los cinco bits de control de `SSPCON2` con algo en curso sube `WCOL` (`SSPBUF`) o se ignora (`SSPCON2`).
//! - **Start** (`SEN`): con SDA y SCL altas, tras TBRG baja SDA (`S = 1`), tras otro TBRG baja SCL, `SEN = 0` y `SSPIF`.
//! - **Repetido** (`RSEN`): SCL baja, SDA sube, tras TBRG se suelta SCL (se espera a verla alta: arbitraje de reloj), TBRG, baja SDA, TBRG, SCL baja, `RSEN = 0`, `SSPIF`.
//! - **Envío** (escribir `SSPBUF`): `BF = 1`; cada bit: SDA con el dato, SCL baja TBRG, SCL alta TBRG (esperando a que suba de verdad), baja. Tras el octavo se suelta SDA, el noveno
//!   pulso lee el ACK en `ACKSTAT`, `BF = 0` y `SSPIF`. Si se envía un 1 y SDA se lee en 0 con SCL alta: pérdida de arbitraje, `BCLIF`.
//! - **Recepción** (`RCEN`): SDA suelta; en cada pulso se muestrea SDA al final del tiempo alto; tras el octavo bit `RCEN = 0`, `SSPBUF` con el byte, `BF` y `SSPIF`.
//! - **ACK** (`ACKEN`): se presenta `ACKDT` y se da un pulso. **Stop** (`PEN`): SDA baja, SCL sube, TBRG después sube SDA (`P = 1`), TBRG después `PEN = 0` y `SSPIF`.
//!
//! **Esclavo** (`SSPM = 0110/1110`): detecta Start (`S`) y Stop (`P`, con `1110` también `SSPIF`); en el flanco de bajada del octavo pulso compara `SSPSR` con `SSPADD` (o con 0 si
//! `GCEN`): con coincidencia y `BF = SSPOV = 0` carga `SSPBUF`, sube `BF`, da ACK en el noveno pulso y `SSPIF` en su flanco de bajada. `BF` o `SSPOV` en 1 → sin ACK y `SSPOV`.
//! Con `R/W = 1` baja `CKP` (SCL retenida) hasta que el programa escribe `SSPBUF` y sube `CKP`; los datos cambian en los flancos de bajada y el ACK del maestro se lee en la subida del noveno
//! pulso. Con `SEN = 1` también estira en la recepción. Funciona durmiendo.
//!
//! No modelado (se avisa): direccionamiento de 10 bits, modo de maestro controlado por firmware, máscara `SSPMSK`, varios maestros más allá de la pérdida de arbitraje al enviar y la
//! colisión en el Start, el tiempo de retención de SDA (parámetro 106) y de preparación (107).

use std::collections::VecDeque;

use crate::bus::Bus;
use crate::periph::{raise, TickCx};
use crate::time::SimTime;

type BitRef = (u16, u8);

#[derive(Clone, Copy, Debug)]
pub enum Wr {
    Buf(u8),
    Con2(u8, u8),
    Con(u8, u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    StartCheck,
    StartFinish,
    RsRelease,
    RsSdaLow,
    RsFinish,
    StopRelScl,
    StopRelSda,
    StopFinish,
    BitRelScl,
    BitEnd,
    AckRelScl,
    AckFinish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Esperando un Start.
    Idle,
    /// Recibiendo bits: cuántos pulsos de subida llevamos, el registro y si es la dirección.
    Rx { count: u8, sr: u8, addr: bool },
    /// El noveno pulso: el esclavo tira de SDA (ACK) y al bajar SCL pasa a `next`.
    Ack { read: bool, addr: bool },
    /// SCL retenida esperando que el programa escriba `SSPBUF` y suba `CKP` (transmisión).
    TxWait,
    /// Enviando bits: cuántos ya salieron.
    Tx { sent: u8 },
    /// El noveno pulso de una transmisión: se lee el ACK del maestro en la subida.
    TxAck { acked: bool },
    /// Estirando SCL tras recibir con `SEN = 1`.
    RxWait,
    /// Ignorando todo hasta el siguiente Start o Stop (dirección que no es la nuestra).
    Ignore,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Master,
    Slave {
        start_stop_ints: bool,
    },
    /// 10 bits, firmware o reservado: solo se detectan Start y Stop.
    Detect {
        start_stop_ints: bool,
    },
}

pub struct I2c {
    pub rx_buf: u8,
    sspadd: u16,
    bf: BitRef,
    wcol: BitRef,
    sspov: BitRef,
    ckp: BitRef,
    s: BitRef,
    p: BitRef,
    rw: BitRef,
    da: BitRef,
    sen: BitRef,
    rsen: BitRef,
    pen: BitRef,
    rcen: BitRef,
    acken: BitRef,
    ackdt: BitRef,
    ackstat: BitRef,
    gcen: BitRef,
    pub tris: [Option<BitRef>; 2],
    pub events: Vec<(SimTime, Wr)>,
    changes: VecDeque<(SimTime, bool, bool)>,
    mcu: (bool, bool),
    prev: (bool, bool),
    last: SimTime,
    // maestro
    act: Option<Act>,
    deadline: Option<SimTime>,
    wait_high: Option<Act>,
    busy: bool,
    tbrg: u64,
    bit: u8,
    sr: u8,
    sent_one: bool,
    rx_mode: bool,
    // esclavo
    phase: Phase,
    tx_sr: u8,
    said: Vec<String>,
}

impl I2c {
    pub fn new(bus: &Bus) -> Option<I2c> {
        let b = |n: &str| bus.bit_of(n);
        Some(I2c {
            rx_buf: 0,
            sspadd: bus.addr_of("SSPADD")?,
            bf: b("BF")?,
            wcol: b("WCOL")?,
            sspov: b("SSPOV")?,
            ckp: b("CKP")?,
            s: b("S")?,
            p: b("P")?,
            rw: b("R_W")?,
            da: b("D_A")?,
            sen: b("SEN")?,
            rsen: b("RSEN")?,
            pen: b("PEN")?,
            rcen: b("RCEN")?,
            acken: b("ACKEN")?,
            ackdt: b("ACKDT")?,
            ackstat: b("ACKSTAT")?,
            gcen: b("GCEN")?,
            tris: [b("TRISC3"), b("TRISC4")],
            events: Vec::new(),
            changes: VecDeque::new(),
            mcu: (false, false),
            prev: (true, true),
            last: SimTime::ZERO,
            act: None,
            deadline: None,
            wait_high: None,
            busy: false,
            tbrg: 0,
            bit: 0,
            sr: 0,
            sent_one: false,
            rx_mode: false,
            phase: Phase::Idle,
            tx_sr: 0xFF,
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

    pub fn reset(&mut self) {
        self.events.clear();
        self.changes.clear();
        self.mcu = (false, false);
        self.prev = (true, true);
        self.act = None;
        self.deadline = None;
        self.wait_high = None;
        self.busy = false;
        self.phase = Phase::Idle;
        self.rx_buf = 0;
    }

    /// El módulo cambió de modo (o se apagó): suelta el bus y empieza de cero.
    pub fn restart(&mut self, cx: &mut TickCx) {
        self.act = None;
        self.deadline = None;
        self.wait_high = None;
        self.busy = false;
        self.phase = Phase::Idle;
        self.events.clear();
        self.changes.clear();
        self.mcu = (false, false);
        cx.lines.emit("SDA", cx.t_end, None);
        cx.lines.emit("SCL", cx.t_end, None);
        if let Some(l) = cx.lines.i2c.set_mcu(cx.t_end, false, false) {
            self.prev = l;
        } else {
            self.prev = (cx.lines.i2c.sda(), cx.lines.i2c.scl());
        }
        self.last = cx.t_end;
        Self::set(cx.bus, self.s, false);
        Self::set(cx.bus, self.p, false);
    }

    /// El chip pasa a tirar de SDA/SCL (`Some(true)`), a soltarlas (`Some(false)`) o las deja como están (`None`).
    fn drive(&mut self, cx: &mut TickCx, t: SimTime, sda: Option<bool>, scl: Option<bool>) {
        self.mcu = (sda.unwrap_or(self.mcu.0), scl.unwrap_or(self.mcu.1));
        // en el pin el chip solo tira a masa (colector abierto): `Some(false)` mientras tira, alta impedancia (`None`) cuando suelta
        cx.lines.emit("SDA", t, self.mcu.0.then_some(false));
        cx.lines.emit("SCL", t, self.mcu.1.then_some(false));
        if let Some((a, b)) = cx.lines.i2c.set_mcu(t, self.mcu.0, self.mcu.1) {
            self.changes.push_back((t, a, b));
        }
    }

    fn tbrg_ps(&self, cx: &TickCx) -> u64 {
        (u64::from(cx.bus.peek(self.sspadd) & 0x7F) + 1) * cx.tcy_ps / 2
    }

    fn raise_ssp(&self, cx: &mut TickCx) {
        raise(cx, "SSPIF");
    }

    // ------------------------------------------------------------------ maestro
    fn start_op(&mut self, cx: &mut TickCx, t: SimTime, act: Act) {
        self.tbrg = self.tbrg_ps(cx);
        self.busy = true;
        match act {
            Act::StartCheck => {
                if !(cx.lines.i2c.sda() && cx.lines.i2c.scl()) {
                    // el bus no está libre al empezar el Start: colisión
                    raise(cx, "BCLIF");
                    Self::set(cx.bus, self.sen, false);
                    self.busy = false;
                    return;
                }
                self.act = Some(Act::StartCheck);
                self.deadline = Some(t.plus_ps(self.tbrg));
            }
            Act::RsRelease => {
                self.drive(cx, t, Some(false), Some(true));
                self.act = Some(Act::RsRelease);
                self.deadline = Some(t.plus_ps(self.tbrg));
            }
            Act::StopRelScl => {
                self.drive(cx, t, Some(true), Some(true));
                self.act = Some(Act::StopRelScl);
                self.deadline = Some(t.plus_ps(self.tbrg));
            }
            _ => unreachable!(),
        }
    }

    fn begin_tx(&mut self, cx: &mut TickCx, t: SimTime, byte: u8) {
        self.tbrg = self.tbrg_ps(cx);
        self.busy = true;
        self.sr = byte;
        self.bit = 0;
        Self::set(cx.bus, self.bf, true);
        Self::set(cx.bus, self.rw, true);
        self.tx_bit(cx, t);
    }

    /// Pone en SDA el bit actual (o la suelta para el ACK) con SCL baja y arma el tiempo bajo.
    fn tx_bit(&mut self, cx: &mut TickCx, t: SimTime) {
        if self.bit < 8 {
            let one = self.sr >> (7 - self.bit) & 1 != 0;
            self.sent_one = one;
            self.drive(cx, t, Some(!one), Some(true));
        } else {
            self.sent_one = true;
            self.drive(cx, t, Some(false), Some(true));
        }
        self.act = Some(Act::BitRelScl);
        self.deadline = Some(t.plus_ps(self.tbrg));
    }

    fn begin_rx(&mut self, cx: &mut TickCx, t: SimTime) {
        self.tbrg = self.tbrg_ps(cx);
        self.busy = true;
        self.bit = 0;
        self.sr = 0;
        self.sent_one = true;
        self.drive(cx, t, Some(false), Some(true));
        self.act = Some(Act::BitRelScl);
        self.deadline = Some(t.plus_ps(self.tbrg));
        self.rx_mode = true;
    }

    fn begin_ack(&mut self, cx: &mut TickCx, t: SimTime) {
        self.tbrg = self.tbrg_ps(cx);
        self.busy = true;
        let nack = Self::bit(cx.bus, self.ackdt);
        self.drive(cx, t, Some(!nack), Some(true));
        self.act = Some(Act::AckRelScl);
        self.deadline = Some(t.plus_ps(self.tbrg));
    }

    fn release_scl_and_wait(&mut self, cx: &mut TickCx, t: SimTime, next_when_high: Act) {
        self.drive(cx, t, None, Some(false));
        self.deadline = None;
        self.act = None;
        if cx.lines.i2c.scl() {
            self.scl_high(cx, t, next_when_high);
        } else {
            self.wait_high = Some(next_when_high);
        }
    }

    /// SCL ya se ve alta: empieza el tiempo alto (TBRG) y después viene `next`.
    fn scl_high(&mut self, cx: &mut TickCx, t: SimTime, next: Act) {
        self.wait_high = None;
        self.act = Some(next);
        self.deadline = Some(t.plus_ps(self.tbrg));
        let _ = cx;
    }

    fn fire(&mut self, cx: &mut TickCx, t: SimTime) {
        let Some(act) = self.act.take() else { return };
        self.deadline = None;
        let tb = self.tbrg;
        match act {
            Act::StartCheck => {
                if cx.lines.i2c.sda() && cx.lines.i2c.scl() {
                    self.drive(cx, t, Some(true), None);
                    self.act = Some(Act::StartFinish);
                    self.deadline = Some(t.plus_ps(tb));
                } else {
                    raise(cx, "BCLIF");
                    Self::set(cx.bus, self.sen, false);
                    self.busy = false;
                }
            }
            Act::StartFinish => {
                self.drive(cx, t, None, Some(true));
                Self::set(cx.bus, self.sen, false);
                self.busy = false;
                self.raise_ssp(cx);
            }
            Act::RsRelease => {
                // SCL ya está baja y SDA suelta: tras TBRG se suelta SCL
                self.release_scl_and_wait(cx, t, Act::RsSdaLow);
            }
            Act::RsSdaLow => {
                self.drive(cx, t, Some(true), None);
                self.act = Some(Act::RsFinish);
                self.deadline = Some(t.plus_ps(tb));
            }
            Act::RsFinish => {
                self.drive(cx, t, None, Some(true));
                Self::set(cx.bus, self.rsen, false);
                self.busy = false;
                self.raise_ssp(cx);
            }
            Act::StopRelScl => {
                self.release_scl_and_wait(cx, t, Act::StopRelSda);
            }
            Act::StopRelSda => {
                self.drive(cx, t, Some(false), None);
                self.act = Some(Act::StopFinish);
                self.deadline = Some(t.plus_ps(tb));
            }
            Act::StopFinish => {
                Self::set(cx.bus, self.pen, false);
                self.busy = false;
                self.raise_ssp(cx);
            }
            Act::BitRelScl => {
                self.release_scl_and_wait(cx, t, Act::BitEnd);
            }
            Act::BitEnd => {
                // fin del tiempo alto: se muestrea SDA
                let sda = cx.lines.i2c.sda();
                if self.rx_mode {
                    if self.bit < 8 {
                        self.sr = self.sr << 1 | sda as u8;
                    }
                } else if self.bit < 8 && self.sent_one && !sda {
                    // se envió un 1 y el bus está en 0: otro maestro tiene el bus
                    self.drive(cx, t, Some(false), Some(false));
                    raise(cx, "BCLIF");
                    Self::set(cx.bus, self.bf, false);
                    Self::set(cx.bus, self.rw, false);
                    self.busy = false;
                    return;
                } else if self.bit == 8 {
                    Self::set(cx.bus, self.ackstat, sda);
                }
                self.drive(cx, t, None, Some(true)); // SCL baja
                self.bit += 1;
                if self.rx_mode {
                    if self.bit == 8 {
                        self.rx_buf = self.sr;
                        Self::set(cx.bus, self.rcen, false);
                        Self::set(cx.bus, self.bf, true);
                        self.rx_mode = false;
                        self.busy = false;
                        self.raise_ssp(cx);
                    } else {
                        self.act = Some(Act::BitRelScl);
                        self.deadline = Some(t.plus_ps(tb));
                    }
                } else if self.bit == 9 {
                    Self::set(cx.bus, self.rw, false);
                    self.busy = false;
                    self.raise_ssp(cx);
                } else {
                    if self.bit == 8 {
                        Self::set(cx.bus, self.bf, false);
                    }
                    self.tx_bit(cx, t);
                }
            }
            Act::AckRelScl => {
                self.release_scl_and_wait(cx, t, Act::AckFinish);
            }
            Act::AckFinish => {
                self.drive(cx, t, None, Some(true));
                Self::set(cx.bus, self.acken, false);
                self.busy = false;
                self.raise_ssp(cx);
            }
        }
    }

    fn master_write(&mut self, cx: &mut TickCx, t: SimTime, w: Wr) {
        match w {
            Wr::Buf(v) => {
                if self.busy {
                    Self::set(cx.bus, self.wcol, true);
                } else {
                    self.rx_mode = false;
                    self.begin_tx(cx, t, v);
                }
            }
            Wr::Con2(old, new) => {
                let (sen, rsen, pen, rcen, acken) = (self.sen, self.rsen, self.pen, self.rcen, self.acken);
                let newly = |b: BitRef| new >> b.1 & 1 != 0 && old >> b.1 & 1 == 0;
                if self.busy {
                    // no hay cola: se ignoran los cinco bits de control
                    for b in [sen, rsen, pen, rcen, acken] {
                        if newly(b) {
                            Self::set(cx.bus, b, false);
                        }
                    }
                    return;
                }
                if newly(sen) {
                    self.start_op(cx, t, Act::StartCheck);
                } else if newly(rsen) {
                    self.start_op(cx, t, Act::RsRelease);
                } else if newly(pen) {
                    self.start_op(cx, t, Act::StopRelScl);
                } else if newly(rcen) {
                    self.rx_mode = true;
                    self.begin_rx(cx, t);
                } else if newly(acken) {
                    self.begin_ack(cx, t);
                }
            }
            Wr::Con(..) => {}
        }
    }

    // ------------------------------------------------------------------ detectores y esclavo
    fn on_change(&mut self, cx: &mut TickCx, t: SimTime, sda: bool, scl: bool, kind: Kind) {
        let (psda, pscl) = self.prev;
        self.prev = (sda, scl);
        let start = pscl && scl && psda && !sda;
        let stop = pscl && scl && !psda && sda;
        let rising = !pscl && scl;
        let falling = pscl && !scl;
        if start {
            Self::set(cx.bus, self.s, true);
            Self::set(cx.bus, self.p, false);
        }
        if stop {
            Self::set(cx.bus, self.p, true);
            Self::set(cx.bus, self.s, false);
        }
        // el maestro espera ver SCL alta
        if rising {
            if let Some(next) = self.wait_high.take() {
                self.scl_high(cx, t, next);
            }
        }
        match kind {
            Kind::Master => {}
            Kind::Detect { start_stop_ints } => {
                if (start || stop) && start_stop_ints {
                    self.raise_ssp(cx);
                }
            }
            Kind::Slave { start_stop_ints } => {
                if start {
                    self.phase = Phase::Rx { count: 0, sr: 0, addr: true };
                    self.drive(cx, t, Some(false), None);
                    if start_stop_ints {
                        self.raise_ssp(cx);
                    }
                    return;
                }
                if stop {
                    self.phase = Phase::Idle;
                    self.drive(cx, t, Some(false), None);
                    Self::set(cx.bus, self.ckp, true);
                    self.drive(cx, t, None, Some(false));
                    if start_stop_ints {
                        self.raise_ssp(cx);
                    }
                    return;
                }
                self.slave_edge(cx, t, sda, rising, falling);
            }
        }
    }

    fn slave_edge(&mut self, cx: &mut TickCx, t: SimTime, sda: bool, rising: bool, falling: bool) {
        match self.phase {
            Phase::Rx { count, sr, addr } => {
                if rising && count < 8 {
                    self.phase = Phase::Rx { count: count + 1, sr: sr << 1 | sda as u8, addr };
                } else if falling && count == 8 {
                    self.rx_byte_done(cx, t, sr, addr);
                }
            }
            Phase::Ack { read, addr } => {
                if falling {
                    // fin del noveno pulso: se suelta SDA y se avisa
                    self.drive(cx, t, Some(false), None);
                    self.raise_ssp(cx);
                    let stretch = read || Self::bit(cx.bus, self.sen);
                    let _ = addr;
                    if read {
                        Self::set(cx.bus, self.ckp, false);
                        self.drive(cx, t, None, Some(true));
                        self.phase = Phase::TxWait;
                    } else if stretch {
                        Self::set(cx.bus, self.ckp, false);
                        self.drive(cx, t, None, Some(true));
                        self.phase = Phase::RxWait;
                    } else {
                        self.phase = Phase::Rx { count: 0, sr: 0, addr: false };
                    }
                }
            }
            Phase::Tx { sent } => {
                if falling {
                    let sent = sent + 1;
                    if sent < 8 {
                        let one = self.tx_sr >> (7 - sent) & 1 != 0;
                        self.drive(cx, t, Some(!one), None);
                        self.phase = Phase::Tx { sent };
                    } else {
                        self.drive(cx, t, Some(false), None);
                        Self::set(cx.bus, self.bf, false);
                        self.phase = Phase::TxAck { acked: false };
                    }
                }
            }
            Phase::TxAck { acked } => {
                if rising {
                    self.phase = Phase::TxAck { acked: !sda };
                } else if falling {
                    self.raise_ssp(cx);
                    if acked {
                        Self::set(cx.bus, self.ckp, false);
                        self.drive(cx, t, None, Some(true));
                        self.phase = Phase::TxWait;
                    } else {
                        self.phase = Phase::Idle;
                    }
                }
            }
            _ => {}
        }
    }

    fn rx_byte_done(&mut self, cx: &mut TickCx, t: SimTime, sr: u8, addr: bool) {
        let overflow = Self::bit(cx.bus, self.bf) || Self::bit(cx.bus, self.sspov);
        if addr {
            let me = cx.bus.peek(self.sspadd);
            let matches = sr >> 1 == me >> 1;
            let general = sr == 0 && Self::bit(cx.bus, self.gcen);
            if !(matches || general) {
                self.phase = Phase::Ignore;
                return;
            }
            if overflow {
                Self::set(cx.bus, self.sspov, true);
                self.phase = Phase::Ignore;
                return;
            }
            let read = sr & 1 != 0 && !general;
            self.rx_buf = sr;
            Self::set(cx.bus, self.bf, true);
            Self::set(cx.bus, self.da, false);
            Self::set(cx.bus, self.rw, read);
            self.drive(cx, t, Some(true), None); // ACK
            self.phase = Phase::Ack { read, addr: true };
        } else {
            if overflow {
                Self::set(cx.bus, self.sspov, true);
                self.phase = Phase::Ignore;
                return;
            }
            self.rx_buf = sr;
            Self::set(cx.bus, self.bf, true);
            Self::set(cx.bus, self.da, true);
            self.drive(cx, t, Some(true), None);
            self.phase = Phase::Ack { read: false, addr: false };
        }
    }

    fn slave_write(&mut self, cx: &mut TickCx, t: SimTime, w: Wr) {
        match w {
            Wr::Buf(v) => {
                if matches!(self.phase, Phase::Tx { .. } | Phase::TxAck { .. }) {
                    Self::set(cx.bus, self.wcol, true);
                } else {
                    self.tx_sr = v;
                    if self.phase == Phase::TxWait {
                        Self::set(cx.bus, self.bf, true);
                    }
                }
            }
            Wr::Con(old, new) => {
                let ck = self.ckp.1;
                let up = new >> ck & 1 != 0 && old >> ck & 1 == 0;
                let down = new >> ck & 1 == 0 && old >> ck & 1 != 0;
                if down {
                    self.drive(cx, t, None, Some(true));
                }
                if up {
                    self.drive(cx, t, None, Some(false));
                    match self.phase {
                        Phase::TxWait => {
                            // el primer bit ya debe estar en SDA antes de que SCL suba
                            let one = self.tx_sr >> 7 & 1 != 0;
                            self.drive(cx, t, Some(!one), None);
                            self.phase = Phase::Tx { sent: 0 };
                        }
                        Phase::RxWait => self.phase = Phase::Rx { count: 0, sr: 0, addr: false },
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ bucle de eventos
    pub fn run(&mut self, cx: &mut TickCx, kind: Kind, asleep: bool) {
        let t_end = cx.t_end;
        let mut writes = std::mem::take(&mut self.events);
        writes.sort_by_key(|w| w.0);
        let mut writes: VecDeque<_> = writes.into();
        // el bus en este instante: lo que haya a la hora de la última pasada
        if self.last == SimTime::ZERO {
            self.last = SimTime(t_end.0.saturating_sub(cx.tcy_ps));
        }
        if asleep && kind == Kind::Master {
            if let Some(d) = self.deadline.as_mut() {
                *d = SimTime(d.0 + cx.tcy_ps);
            }
        }
        // sin resistencias de subida declaradas el bus no sube solo: SDA y SCL flotan (el modelo los toma en 0 hasta que algo los tire y los suelte)
        if !cx.lines.i2c.pullups_declared() {
            self.warn_once(cx, "bus I2C sin resistencias de subida declaradas: las líneas sueltas no suben (I2cBus::set_pullups, o set_ideal_pullups solo en pruebas)".into());
        }
        // dos tirones al TRIS: los pines deben ser entradas
        if self.tris.iter().flatten().any(|&t| !Self::bit(cx.bus, t)) {
            self.warn_once(cx, "MSSP en modo I2C con SCL (RC3) o SDA (RC4) como salida: deben ser entradas (colector abierto, 13.4)".into());
        }
        loop {
            // primero los cambios del bus que ya ocurrieron (a la hora en que ocurrieron)
            if let Some((t, sda, scl)) = self.changes.pop_front() {
                self.on_change(cx, t, sda, scl, kind);
                continue;
            }
            let next_w = writes.front().map(|w| w.0);
            let next_e = [cx.lines.i2c.next_ext_edge(self.last, t_end), cx.lines.i2c.next_rise(self.last, t_end)].into_iter().flatten().min();
            let next_d = self.deadline.filter(|&d| d <= t_end && !(asleep && kind == Kind::Master));
            let t = [next_w, next_e, next_d].into_iter().flatten().min();
            let Some(t) = t else { break };
            self.last = self.last.max(t);
            if next_e == Some(t) {
                // `apply_ext` también aplica los cruces de umbral de subida que caen a esa hora
                if let Some((a, b)) = cx.lines.i2c.apply_ext(t) {
                    self.changes.push_back((t, a, b));
                }
                continue;
            }
            if next_w == Some(t) {
                let (_, w) = writes.pop_front().expect("hay escritura");
                match kind {
                    Kind::Master => self.master_write(cx, t, w),
                    Kind::Slave { .. } => self.slave_write(cx, t, w),
                    Kind::Detect { .. } => {}
                }
                continue;
            }
            if next_d == Some(t) {
                self.fire(cx, t);
            }
        }
        self.last = t_end;
        // el nivel real del bus en los pines (lo lee el puerto)
        cx.lines.set_bus_level("SDA", Some(cx.lines.i2c.sda()));
        cx.lines.set_bus_level("SCL", Some(cx.lines.i2c.scl()));
    }

    /// El módulo dejó el modo I2C: los pines vuelven al puerto.
    pub fn release_pins(&mut self, cx: &mut TickCx) {
        cx.lines.set_bus_level("SDA", None);
        cx.lines.set_bus_level("SCL", None);
    }
}
