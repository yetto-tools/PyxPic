//! El MSSP en modo I2C del PIC16F887 (DS40001291H 13.4), sobre un bus de colector abierto con dispositivos de prueba.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::lines::{Drive, I2cDevice, I2cPin};
use pyxpic_sim::{Fill, SimTime, System};

fn system(program: &[u16]) -> System {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let sim = SimRegisters::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let electrical = ElectricalSpec::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut sys = System::new_with(&pack, &sim, Some(&electrical), Fill::Zero).unwrap_or_else(|e| panic!("{e}"));
    sys.realistic_startup = false;
    // estas pruebas estudian el MSSP y no el bus eléctrico: piden las resistencias de subida ideales de forma explícita (el montaje por omisión no las tiene)
    sys.lines.i2c.set_ideal_pullups();
    sys.load_words(program.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, ((0x3FFF & !0x7) | 0x4) & !0x8)]));
    sys
}

const SSPBUF: u16 = 0x13;
const SSPCON: u16 = 0x14;
const SSPCON2: u16 = 0x91;
const SSPADD: u16 = 0x93;
const SSPSTAT: u16 = 0x94;
const TRISC: u16 = 0x87;
const PIR1: u16 = 0x0C;
const PIR2: u16 = 0x0D;

// ------------------------------------------------------------------ ensamblador mínimo
const RP0_SET: u16 = 0x1683;
const RP0_CLR: u16 = 0x1283;
fn bsf(f: u16, b: u16) -> u16 {
    0x1400 | b << 7 | (f & 0x7F)
}
fn bcf(f: u16, b: u16) -> u16 {
    0x1000 | b << 7 | (f & 0x7F)
}
fn movlw(k: u8) -> u16 {
    0x3000 | k as u16
}
fn movwf(f: u16) -> u16 {
    0x0080 | (f & 0x7F)
}
fn movf_w(f: u16) -> u16 {
    0x0800 | (f & 0x7F)
}

#[derive(Default, Clone)]
struct Prog(Vec<u16>);
impl Prog {
    fn push(&mut self, w: u16) -> &mut Self {
        self.0.push(w);
        self
    }
    /// Espera SSPIF (banco 0) y la borra.
    fn wait_ssp(&mut self) -> &mut Self {
        let here = self.0.len() as u16;
        self.push(0x1C00 | 3 << 7 | 0x0C).push(0x2800 | here).push(bcf(PIR1, 3))
    }
    fn con2(&mut self, bit: u16, on: bool) -> &mut Self {
        self.push(RP0_SET).push(if on { bsf(SSPCON2, bit) } else { bcf(SSPCON2, bit) }).push(RP0_CLR)
    }
    fn start(&mut self) -> &mut Self {
        self.con2(0, true).wait_ssp()
    }
    fn rstart(&mut self) -> &mut Self {
        self.con2(1, true).wait_ssp()
    }
    fn stop(&mut self) -> &mut Self {
        self.con2(2, true).wait_ssp()
    }
    fn send(&mut self, b: u8) -> &mut Self {
        self.push(movlw(b)).push(movwf(SSPBUF)).wait_ssp()
    }
    /// Recibe un byte y lo guarda en RAM `dst`.
    fn recv(&mut self, dst: u16) -> &mut Self {
        self.con2(3, true).wait_ssp().push(movf_w(SSPBUF)).push(movwf(dst))
    }
    fn ack(&mut self, nack: bool) -> &mut Self {
        self.con2(5, nack).con2(4, true).wait_ssp()
    }
    /// Guarda ACKSTAT (SSPCON2<6>) en `dst` (0 o 0x40).
    fn save_ackstat(&mut self, dst: u16) -> &mut Self {
        self.push(RP0_SET).push(movf_w(SSPCON2)).push(RP0_CLR).push(0x3900 | 0x40).push(movwf(dst))
    }
    fn end(&mut self) -> Vec<u16> {
        let here = self.0.len() as u16;
        self.0.push(0x2800 | here);
        self.0.clone()
    }
}

fn run_us(sys: &mut System, us: f64) {
    let t = SimTime(sys.cpu.time.0 + (us * 1e6) as u64);
    while sys.cpu.time < t {
        sys.step();
    }
}

// ------------------------------------------------------------------ esclavo reactivo de prueba
#[derive(Default)]
struct SlaveState {
    addr: u8,
    tx: Vec<u8>,
    rx: Vec<u8>,
    /// Cuántos ACK del maestro recibió leyendo.
    acks_seen: Vec<bool>,
    prev: (bool, bool),
    phase: Ph,
    low: bool,
    got_addr: Vec<u8>,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Ph {
    #[default]
    Idle,
    Addr(u8, u8),
    AckAddr(bool),
    Rx(u8, u8),
    AckRx,
    Tx(usize, u8),
    TxAck(usize, bool),
}

struct Slave(Arc<Mutex<SlaveState>>);

fn slave(addr: u8, tx: &[u8]) -> (Slave, Arc<Mutex<SlaveState>>) {
    let s = Arc::new(Mutex::new(SlaveState { addr, tx: tx.to_vec(), prev: (true, true), ..Default::default() }));
    (Slave(s.clone()), s)
}

impl SlaveState {
    fn tx_bit(&mut self, idx: usize, bit: u8) {
        let b = self.tx.get(idx).copied().unwrap_or(0xFF);
        self.low = b >> (7 - bit) & 1 == 0;
    }
}

impl I2cDevice for Slave {
    fn on_bus(&mut self, _t: SimTime, sda: bool, scl: bool) -> Drive {
        let mut s = self.0.lock().unwrap();
        let (ps, pc) = s.prev;
        s.prev = (sda, scl);
        let (start, stop) = (pc && scl && ps && !sda, pc && scl && !ps && sda);
        let (rising, falling) = (!pc && scl, pc && !scl);
        if start {
            s.phase = Ph::Addr(0, 0);
            s.low = false;
        } else if stop {
            s.phase = Ph::Idle;
            s.low = false;
        } else {
            s.phase = match s.phase {
                Ph::Addr(c, sr) if rising && c < 8 => Ph::Addr(c + 1, sr << 1 | sda as u8),
                Ph::Addr(8, sr) if falling => {
                    if sr >> 1 == s.addr >> 1 {
                        s.got_addr.push(sr);
                        s.low = true;
                        Ph::AckAddr(sr & 1 != 0)
                    } else {
                        Ph::Idle
                    }
                }
                Ph::AckAddr(read) if falling => {
                    if read {
                        s.tx_bit(0, 0);
                        Ph::Tx(0, 0)
                    } else {
                        s.low = false;
                        Ph::Rx(0, 0)
                    }
                }
                Ph::Rx(c, sr) if rising && c < 8 => Ph::Rx(c + 1, sr << 1 | sda as u8),
                Ph::Rx(8, sr) if falling => {
                    s.rx.push(sr);
                    s.low = true;
                    Ph::AckRx
                }
                Ph::AckRx if falling => {
                    s.low = false;
                    Ph::Rx(0, 0)
                }
                Ph::Tx(i, b) if falling => {
                    let b = b + 1;
                    if b < 8 {
                        s.tx_bit(i, b);
                        Ph::Tx(i, b)
                    } else {
                        s.low = false;
                        Ph::TxAck(i, false)
                    }
                }
                Ph::TxAck(i, _) if rising => Ph::TxAck(i, !sda),
                Ph::TxAck(i, acked) if falling => {
                    s.acks_seen.push(acked);
                    if acked {
                        s.tx_bit(i + 1, 0);
                        Ph::Tx(i + 1, 0)
                    } else {
                        Ph::Idle
                    }
                }
                other => other,
            };
        }
        Drive { sda_low: s.low, scl_low: false }
    }
}

fn setup_master(sys: &mut System, sspadd: u8) {
    sys.bus.poke(TRISC, 0xFF);
    sys.bus.poke(SSPADD, sspadd);
    sys.bus.poke(SSPCON, 0x28); // SSPEN, SSPM = 1000: maestro I2C
}

#[test]
fn master_writes_a_byte_and_reads_the_ack() {
    let mut p = Prog::default();
    p.start().send(0xA0).save_ackstat(0x20).send(0x3C).save_ackstat(0x21).stop();
    let mut sys = system(&p.end());
    let (dev, st) = slave(0xA0, &[]);
    sys.lines.i2c.add_device(dev);
    setup_master(&mut sys, 9);
    run_us(&mut sys, 2000.0);
    let s = st.lock().unwrap();
    assert_eq!(s.got_addr, vec![0xA0]);
    assert_eq!(s.rx, vec![0x3C]);
    assert_eq!(sys.bus.peek(0x20), 0, "ACKSTAT = 0: el esclavo dio ACK a la dirección");
    assert_eq!(sys.bus.peek(0x21), 0, "y al dato");
    assert_eq!(sys.bus.peek(SSPSTAT) & 0x10, 0x10, "P = 1 tras el Stop");
    assert!(sys.lines.i2c.sda() && sys.lines.i2c.scl(), "el bus quedó libre");
}

#[test]
fn scl_period_follows_sspadd() {
    for add in [9u8, 4, 24] {
        let mut p = Prog::default();
        p.start().send(0xA0).stop();
        let mut sys = system(&p.end());
        let (dev, _st) = slave(0xA0, &[]);
        sys.lines.i2c.add_device(dev);
        setup_master(&mut sys, add);
        run_us(&mut sys, 5000.0);
        let tcy = sys.tcy_ps();
        let rises: Vec<u64> = sys.lines.i2c.scl_hist.iter().filter(|e| e.1).map(|e| e.0 .0).collect();
        // los flancos de subida de los 9 pulsos de la dirección van seguidos: periodo = (SSPADD + 1) · TCY
        let d = rises[2] - rises[1];
        assert_eq!(d, (u64::from(add) + 1) * tcy, "SSPADD {add}: {d} ps");
    }
}

#[test]
fn a_missing_slave_gives_nack_in_ackstat() {
    let mut p = Prog::default();
    p.start().send(0xA0).save_ackstat(0x20).stop();
    let mut sys = system(&p.end());
    setup_master(&mut sys, 9);
    run_us(&mut sys, 2000.0);
    assert_eq!(sys.bus.peek(0x20), 0x40, "ACKSTAT = 1: nadie contestó");
}

#[test]
fn master_reads_two_bytes_acking_the_first_and_nacking_the_last_with_a_repeated_start() {
    let mut p = Prog::default();
    // escribe el puntero 0x10, Start repetido, lee dos bytes
    p.start().send(0xA0).send(0x10).rstart().send(0xA1).recv(0x20).ack(false).recv(0x21).ack(true).stop();
    let mut sys = system(&p.end());
    let (dev, st) = slave(0xA0, &[0x5A, 0xC3, 0x99]);
    sys.lines.i2c.add_device(dev);
    setup_master(&mut sys, 9);
    run_us(&mut sys, 6000.0);
    let s = st.lock().unwrap();
    assert_eq!(s.got_addr, vec![0xA0, 0xA1]);
    assert_eq!(s.rx, vec![0x10]);
    assert_eq!(sys.bus.peek(0x20), 0x5A);
    assert_eq!(sys.bus.peek(0x21), 0xC3);
    assert_eq!(s.acks_seen, vec![true, false], "ACK al primero y NACK al último");
    assert_eq!(sys.bus.peek(SSPSTAT) & 0x10, 0x10);
}

#[test]
fn writing_sspbuf_while_a_start_is_in_progress_sets_wcol_and_is_ignored() {
    // SEN y enseguida SSPBUF: no hay cola
    let mut p = Prog::default();
    p.con2(0, true).push(movlw(0xA0)).push(movwf(SSPBUF)).wait_ssp().push(0x1C00 | 7 << 7 | SSPCON); // BTFSS SSPCON,WCOL
    let mut sys = system(&p.end());
    let (dev, st) = slave(0xA0, &[]);
    sys.lines.i2c.add_device(dev);
    setup_master(&mut sys, 9);
    run_us(&mut sys, 600.0);
    assert_eq!(sys.bus.peek(SSPCON) & 0x80, 0x80, "WCOL");
    assert!(st.lock().unwrap().got_addr.is_empty(), "la dirección no salió");
}

#[test]
fn master_waits_for_a_slave_that_stretches_the_clock() {
    // un esclavo retiene SCL en bajo 300 µs justo después de la subida del primer pulso del dato
    let mut p = Prog::default();
    p.start().send(0xA0).send(0x77).stop();
    let run = |stretch: bool| {
        let mut sys = system(&p.clone().end());
        let (dev, st) = slave(0xA0, &[]);
        sys.lines.i2c.add_device(dev);
        setup_master(&mut sys, 9);
        if stretch {
            // el reloj va a 100 kHz: el primer pulso del segundo byte sube hacia los 190 µs; se retiene entre 100 y 400 µs
            sys.lines.i2c.drive_ext(I2cPin::Scl, [(SimTime(100_000_000), true), (SimTime(400_000_000), false)]);
        }
        run_us(&mut sys, 3000.0);
        let end = sys.lines.i2c.sda_hist.last().unwrap().0 .0;
        let rx = st.lock().unwrap().rx.clone();
        (end, rx)
    };
    let (plain_end, plain_rx) = run(false);
    let (slow_end, slow_rx) = run(true);
    assert_eq!(plain_rx, vec![0x77]);
    assert_eq!(slow_rx, vec![0x77], "el dato llega entero aunque SCL se retenga");
    assert!(slow_end > plain_end + 150_000_000, "con el estiramiento el final se retrasa: {plain_end} -> {slow_end}");
}

#[test]
fn losing_arbitration_while_sending_a_one_sets_bclif_and_releases_the_bus() {
    // otro maestro tira de SDA durante el bit 7 de la dirección (que es un 1 en 0xA0)
    let mut p = Prog::default();
    p.start().send(0xA0).stop();
    let mut sys = system(&p.end());
    let (dev, _st) = slave(0xA0, &[]);
    sys.lines.i2c.add_device(dev);
    setup_master(&mut sys, 9);
    sys.lines.i2c.drive_ext(I2cPin::Sda, [(SimTime(15_000_000), true), (SimTime(400_000_000), false)]);
    run_us(&mut sys, 1500.0);
    assert_eq!(sys.bus.peek(PIR2) & 0x08, 0x08, "BCLIF");
}

// ------------------------------------------------------------------ esclavo
/// Genera las formas de onda de un maestro externo (SDA y SCL en colector abierto).
struct Script {
    sda: Vec<(SimTime, bool)>,
    scl: Vec<(SimTime, bool)>,
    t: u64,
    p: u64,
}

impl Script {
    fn new(t0_us: f64, period_us: f64) -> Script {
        Script { sda: vec![], scl: vec![], t: (t0_us * 1e6) as u64, p: (period_us * 1e6) as u64 }
    }
    fn start(&mut self) {
        self.sda.push((SimTime(self.t), true));
        self.scl.push((SimTime(self.t + self.p / 2), true));
        self.t += self.p;
    }
    /// Un pulso con `bit` en SDA (1 = suelta). Devuelve la hora del medio del pulso.
    fn bit(&mut self, bit: bool) -> SimTime {
        self.sda.push((SimTime(self.t), !bit));
        self.scl.push((SimTime(self.t + self.p / 4), false));
        self.scl.push((SimTime(self.t + 3 * self.p / 4), true));
        let mid = SimTime(self.t + self.p / 2);
        self.t += self.p;
        mid
    }
    /// Un byte y su pulso de ACK (el maestro suelta SDA). Devuelve la hora del medio del pulso de ACK.
    fn byte(&mut self, b: u8) -> SimTime {
        for i in 0..8 {
            self.bit(b >> (7 - i) & 1 != 0);
        }
        self.bit(true)
    }
    /// Lee un byte: 8 pulsos con SDA suelta y el pulso de ACK con `ack`. Devuelve las horas medias de los 8 pulsos.
    fn read_byte(&mut self, ack: bool) -> Vec<SimTime> {
        let v = (0..8).map(|_| self.bit(true)).collect();
        self.bit(!ack);
        v
    }
    fn stop(&mut self) {
        self.sda.push((SimTime(self.t), true));
        self.scl.push((SimTime(self.t + self.p / 4), false));
        self.sda.push((SimTime(self.t + self.p / 2), false));
        self.t += self.p;
    }
    fn apply(&self, sys: &mut System) {
        sys.lines.i2c.drive_ext(I2cPin::Sda, self.sda.iter().copied());
        sys.lines.i2c.drive_ext(I2cPin::Scl, self.scl.iter().copied());
    }
}

fn setup_slave(sys: &mut System, addr: u8, mode: u8) {
    sys.bus.poke(TRISC, 0xFF);
    sys.bus.poke(SSPADD, addr);
    sys.bus.poke(SSPCON, 0x20 | 0x10 | mode); // SSPEN, CKP = 1, SSPM = 0110
}

/// El programa del esclavo que recibe: por cada byte espera SSPIF, lo lee de SSPBUF y lo guarda en RAM 0x20 + i (y el estado en 0x30 + i).
fn rx_program(n: usize) -> Vec<u16> {
    let mut p = Prog::default();
    for i in 0..n as u16 {
        p.wait_ssp().push(movf_w(SSPBUF)).push(movwf(0x20 + i)).push(RP0_SET).push(movf_w(SSPSTAT)).push(RP0_CLR).push(movwf(0x30 + i));
    }
    p.end()
}

#[test]
fn slave_acks_its_address_and_receives_data_bytes() {
    let mut sys = system(&rx_program(3));
    setup_slave(&mut sys, 0x42, 0x06);
    let mut m = Script::new(30.0, 40.0);
    m.start();
    let a_addr = m.byte(0x42); // R/W = 0
    let a_d1 = m.byte(0x11);
    let a_d2 = m.byte(0x22);
    m.stop();
    m.apply(&mut sys);
    run_us(&mut sys, 2500.0);
    assert!(!sys.lines.i2c.sda_at(a_addr), "ACK a la dirección");
    assert!(!sys.lines.i2c.sda_at(a_d1), "ACK al primer dato");
    assert!(!sys.lines.i2c.sda_at(a_d2), "ACK al segundo dato");
    assert_eq!([sys.bus.peek(0x20), sys.bus.peek(0x21), sys.bus.peek(0x22)], [0x42, 0x11, 0x22]);
    // SSPSTAT al leer: S = 1 (bit 3), D/A = 0 con la dirección y 1 con los datos (bit 5), R/W = 0
    assert_eq!(sys.bus.peek(0x30) & 0x28, 0x08, "tras la dirección: S y D/A = 0");
    assert_eq!(sys.bus.peek(0x31) & 0x28, 0x28, "tras un dato: D/A = 1");
    assert_eq!(sys.bus.peek(SSPSTAT) & 0x10, 0x10, "P tras el Stop");
}

#[test]
fn slave_ignores_other_addresses() {
    let mut sys = system(&rx_program(1));
    setup_slave(&mut sys, 0x42, 0x06);
    let mut m = Script::new(30.0, 40.0);
    m.start();
    let ack = m.byte(0x44);
    m.byte(0x55);
    m.stop();
    m.apply(&mut sys);
    run_us(&mut sys, 1500.0);
    assert!(sys.lines.i2c.sda_at(ack), "otra dirección: sin ACK");
    assert_eq!(sys.bus.peek(PIR1) & 0x08, 0, "sin SSPIF");
}

#[test]
fn slave_does_not_ack_and_sets_sspov_when_the_buffer_is_still_full() {
    // el programa no lee SSPBUF: el segundo byte (dato) llega con BF = 1
    let mut p = Prog::default();
    p.wait_ssp(); // espera la dirección y se queda sin leer
    let mut sys = system(&p.end());
    setup_slave(&mut sys, 0x42, 0x06);
    let mut m = Script::new(30.0, 40.0);
    m.start();
    let a1 = m.byte(0x42);
    let a2 = m.byte(0x99);
    m.stop();
    m.apply(&mut sys);
    run_us(&mut sys, 1500.0);
    assert!(!sys.lines.i2c.sda_at(a1), "la dirección sí se reconoce");
    assert!(sys.lines.i2c.sda_at(a2), "el dato con BF = 1 no se reconoce");
    assert_eq!(sys.bus.peek(SSPCON) & 0x40, 0x40, "SSPOV");
}

#[test]
fn general_call_is_acknowledged_only_with_gcen() {
    for gcen in [false, true] {
        let mut sys = system(&rx_program(1));
        setup_slave(&mut sys, 0x42, 0x06);
        sys.bus.poke(SSPCON2, if gcen { 0x80 } else { 0 });
        let mut m = Script::new(30.0, 40.0);
        m.start();
        let ack = m.byte(0x00);
        m.stop();
        m.apply(&mut sys);
        run_us(&mut sys, 1000.0);
        assert_eq!(!sys.lines.i2c.sda_at(ack), gcen, "GCEN {gcen}");
    }
}

#[test]
fn slave_transmits_bytes_holding_scl_until_ckp_is_set() {
    // dirección con R/W = 1; el programa carga 0xA5, sube CKP, espera, carga 0x5A, sube CKP
    let mut p = Prog::default();
    p.wait_ssp().push(movf_w(SSPBUF)).push(movwf(0x20)); // dirección
    p.push(movlw(0xA5)).push(movwf(SSPBUF));
    p.push(RP0_SET).push(movf_w(SSPSTAT)).push(RP0_CLR).push(0x3900 | 1).push(movwf(0x21)); // BF justo tras escribir
    p.push(bsf(SSPCON, 4));
    p.wait_ssp();
    p.push(RP0_SET).push(movf_w(SSPSTAT)).push(RP0_CLR).push(0x3900 | 1).push(movwf(0x22)); // BF tras el octavo pulso
    p.push(movlw(0x5A)).push(movwf(SSPBUF)).push(bsf(SSPCON, 4));
    p.wait_ssp();
    let mut sys = system(&p.end());
    setup_slave(&mut sys, 0x42, 0x06);
    let mut m = Script::new(30.0, 40.0);
    m.start();
    let a_addr = m.byte(0x43); // R/W = 1
    let gap = SimTime(m.t + 40_000_000); // en medio de la espera del maestro
    m.t += (80.0e6) as u64; // el esclavo retiene SCL mientras el programa responde: el maestro espera
    let b1 = m.read_byte(true);
    m.t += (80.0e6) as u64;
    let b2 = m.read_byte(false);
    m.stop();
    m.apply(&mut sys);
    run_us(&mut sys, 3000.0);
    assert!(!sys.lines.i2c.sda_at(a_addr), "ACK a la dirección de lectura");
    assert!(!sys.lines.i2c.scl_at(gap), "el esclavo retiene SCL en bajo hasta que el programa sube CKP");
    let byte = |v: &[SimTime]| v.iter().fold(0u8, |a, &t| a << 1 | sys.lines.i2c.sda_at(t) as u8);
    assert_eq!(byte(&b1), 0xA5);
    assert_eq!(byte(&b2), 0x5A);
    assert_eq!(sys.bus.peek(0x20), 0x43);
    assert_eq!(sys.bus.peek(0x21), 1, "BF = 1 al cargar SSPBUF para transmitir");
    assert_eq!(sys.bus.peek(0x22), 0, "BF = 0 tras salir los 8 bits");
}

#[test]
fn slave_wakes_the_core_from_sleep_on_an_address_match() {
    let mut p = Prog::default();
    p.push(0x0063); // SLEEP
    p.push(0);
    let mut sys = system(&p.end());
    setup_slave(&mut sys, 0x42, 0x06);
    sys.bus.poke(0x8C, 0x08); // PIE1: SSPIE
    sys.bus.poke(0x0B, 0x40); // PEIE
    let mut m = Script::new(60.0, 40.0);
    m.start();
    m.byte(0x42);
    m.stop();
    m.apply(&mut sys);
    run_us(&mut sys, 30.0);
    assert!(sys.cpu.halted);
    run_us(&mut sys, 900.0);
    assert!(!sys.cpu.halted, "la dirección propia despertó al núcleo");
}

#[test]
fn start_and_stop_interrupts_in_mode_1110_raise_sspif() {
    let mut sys = system(&Prog::default().end());
    setup_slave(&mut sys, 0x42, 0x0E);
    let mut m = Script::new(30.0, 40.0);
    m.start();
    m.apply(&mut sys);
    run_us(&mut sys, 100.0);
    assert_eq!(sys.bus.peek(PIR1) & 0x08, 0x08, "SSPIF por el Start");
    assert_eq!(sys.bus.peek(SSPSTAT) & 0x08, 0x08, "S");
}

// ------------------------------------------------------------------ resistencias de subida (laguna L44)
use pyxpic_sim::lines::{I2cBus, I2cPullups};

fn rise_ps(r: f64, c: f64) -> u64 {
    (r * c * (1.0f64 / 0.3).ln() * 1e12).round() as u64
}

fn scl_rise_period(pullups: Option<I2cPullups>) -> u64 {
    let mut p = Prog::default();
    p.start().send(0xA0).stop();
    let mut sys = system(&p.end());
    let (dev, _st) = slave(0xA0, &[]);
    sys.lines.i2c.add_device(dev);
    match pullups {
        Some(p) => sys.lines.i2c.set_pullups(p),
        None => sys.lines.i2c.set_ideal_pullups(),
    }
    setup_master(&mut sys, 9);
    run_us(&mut sys, 5000.0);
    let rises: Vec<u64> = sys.lines.i2c.scl_hist.iter().filter(|e| e.1).map(|e| e.0 .0).collect();
    rises[2] - rises[1]
}

#[test]
fn a_real_pullup_stretches_every_scl_period_by_its_rc_rise_time() {
    let ideal = scl_rise_period(None);
    for (r, c) in [(4700.0, 100e-12), (4700.0, 400e-12), (10_000.0, 100e-12)] {
        let d = scl_rise_period(Some(I2cPullups::both(r, c)));
        assert_eq!(d - ideal, rise_ps(r, c), "R = {r}, C = {c}");
    }
    // 4,7 kΩ y 100 pF: ln(1/0,3) = 1,204: unos 566 ns; con 400 pF, cuatro veces más
    assert!((565_000..567_000).contains(&rise_ps(4700.0, 100e-12)));
    assert_eq!(rise_ps(4700.0, 400e-12) / rise_ps(4700.0, 100e-12), 4);
}

#[test]
fn the_transfer_still_completes_with_the_real_pullups() {
    let mut p = Prog::default();
    p.start().send(0xA0).save_ackstat(0x20).send(0x3C).stop();
    let mut sys = system(&p.end());
    let (dev, st) = slave(0xA0, &[]);
    sys.lines.i2c.add_device(dev);
    sys.lines.i2c.set_pullups(I2cPullups::both(4700.0, 100e-12));
    setup_master(&mut sys, 9);
    run_us(&mut sys, 3000.0);
    let s = st.lock().unwrap();
    assert_eq!((s.got_addr.clone(), s.rx.clone()), (vec![0xA0], vec![0x3C]));
    assert_eq!(sys.bus.peek(0x20), 0, "ACK");
    assert!(sys.lines.i2c.sda() && sys.lines.i2c.scl());
}

#[test]
fn without_a_pullup_on_scl_the_master_never_sees_the_clock_rise_and_the_firmware_hangs() {
    let mut p = Prog::default();
    p.start().send(0xA0).push(movlw(0x55)).push(movwf(0x20)).stop();
    let run = |pu: I2cPullups| {
        let mut sys = system(&p.clone().end());
        let (dev, st) = slave(0xA0, &[]);
        sys.lines.i2c.add_device(dev);
        sys.lines.i2c.set_pullups(pu);
        setup_master(&mut sys, 9);
        run_us(&mut sys, 3000.0);
        let got = st.lock().unwrap().got_addr.clone();
        (sys.bus.peek(0x20), got)
    };
    assert_eq!(run(I2cPullups::both(4700.0, 100e-12)), (0x55, vec![0xA0]), "con pull-ups el programa avanza");
    let no_scl = I2cPullups { ohms: [Some(4700.0), None], farads: [100e-12; 2], vih_frac: 0.7 };
    assert_eq!(run(no_scl), (0, vec![]), "sin pull-up en SCL el firmware se queda esperando la dirección");
}

#[test]
fn without_a_pullup_on_sda_a_one_reads_back_as_zero_and_arbitration_is_lost() {
    let mut p = Prog::default();
    p.start().send(0xA0).push(movlw(0x55)).push(movwf(0x20)).stop();
    let mut sys = system(&p.end());
    let (dev, _st) = slave(0xA0, &[]);
    sys.lines.i2c.add_device(dev);
    sys.lines.i2c.set_pullups(I2cPullups { ohms: [None, Some(4700.0)], farads: [100e-12; 2], vih_frac: 0.7 });
    setup_master(&mut sys, 9);
    run_us(&mut sys, 3000.0);
    assert_eq!(sys.bus.peek(PIR2) & 0x08, 0x08, "BCLIF: el primer bit de 0xA0 es un 1 y SDA no sube");
}

#[test]
fn a_released_line_crosses_vih_after_rc_and_a_new_pull_cancels_the_rise() {
    let d = rise_ps(4700.0, 100e-12);
    let mut b = I2cBus::default();
    b.set_pullups(I2cPullups::both(4700.0, 100e-12));
    assert_eq!(b.set_mcu(SimTime(0), true, false), Some((false, true)), "tirar a masa es instantáneo");
    assert_eq!(b.set_mcu(SimTime(1000), false, false), None, "soltada: todavía baja");
    assert!(!b.sda());
    assert_eq!(b.next_rise(SimTime(1000), SimTime(u64::MAX)), Some(SimTime(1000 + d)));
    assert_eq!(b.next_rise(SimTime(1000 + d), SimTime(u64::MAX)), None, "solo cuenta lo posterior a `after`");
    assert_eq!(b.settle(SimTime(1000 + d - 1)), None, "un ps antes no ha cruzado");
    assert_eq!(b.settle(SimTime(1000 + d)), Some((true, true)));
    assert!(b.sda_at(SimTime(1000 + d)) && !b.sda_at(SimTime(1000 + d - 1)));
    assert_eq!(b.next_rise(SimTime(0), SimTime(u64::MAX)), None);
    // se vuelve a tirar de ella a medio subir: la subida se cancela y empieza de nuevo al soltar
    b.set_mcu(SimTime(10_000_000), true, false);
    b.set_mcu(SimTime(10_001_000), false, false);
    b.set_mcu(SimTime(10_001_000 + d / 2), true, false);
    assert_eq!(b.settle(SimTime(10_001_000 + d)), None);
    assert!(!b.sda());
    b.set_mcu(SimTime(20_000_000), false, false);
    assert_eq!(b.next_rise(SimTime(20_000_000), SimTime(u64::MAX)), Some(SimTime(20_000_000 + d)));
}

#[test]
fn a_line_without_a_pullup_starts_low_and_stays_low_when_released() {
    let mut b = I2cBus::default();
    b.set_pullups(I2cPullups { ohms: [None, None], farads: [100e-12; 2], vih_frac: 0.7 });
    assert!(!b.sda() && !b.scl(), "sin resistencia las líneas flotan: el modelo las toma en 0");
    b.set_mcu(SimTime(0), true, true);
    b.set_mcu(SimTime(1000), false, false);
    assert_eq!(b.next_rise(SimTime(0), SimTime(u64::MAX)), None);
    assert_eq!(b.settle(SimTime(1_000_000_000)), None);
    assert!(!b.sda() && !b.scl(), "sin resistencia nadie la sube");
    // con resistencia solo en SCL, SDA sigue baja y SCL empieza alta
    let mut b = I2cBus::default();
    b.set_pullups(I2cPullups { ohms: [None, Some(4700.0)], farads: [100e-12; 2], vih_frac: 0.7 });
    assert!(!b.sda() && b.scl());
}

#[test]
fn each_line_uses_its_own_capacitance() {
    // SDA con 100 pF y SCL con 400 pF: el periodo de SCL crece con la capacidad de SCL
    let ideal = scl_rise_period(None);
    let pu = I2cPullups { ohms: [Some(4700.0); 2], farads: [100e-12, 400e-12], vih_frac: 0.7 };
    assert_eq!(scl_rise_period(Some(pu)) - ideal, rise_ps(4700.0, 400e-12));
}

// ------------------------------------------------------------------ sin resistencias declaradas: nada implícito
fn undeclared_system(p: &[u16]) -> System {
    let mut sys = system(p);
    // `system` pide el modo ideal para las pruebas del MSSP: aquí se vuelve al bus tal como lo deja un montaje sin declarar nada
    sys.lines.i2c = I2cBus::default();
    sys
}

#[test]
fn a_bus_with_nothing_declared_has_no_implicit_pullups() {
    let b = I2cBus::default();
    assert!(!b.sda() && !b.scl(), "sin resistencias las líneas flotan: el modelo las toma en 0");
    assert!(!b.sda_at(SimTime(5)) && !b.scl_at(SimTime(5)));
    assert!(!b.pullups_declared());
    let mut ideal = I2cBus::default();
    ideal.set_ideal_pullups();
    assert!(ideal.sda() && ideal.scl() && ideal.pullups_declared());
    // una sola línea con resistencia: solo esa empieza en alto
    let mut b = I2cBus::default();
    b.set_pullups(I2cPullups { ohms: [None, Some(4700.0)], farads: [100e-12; 2], vih_frac: 0.7 });
    assert!(!b.sda() && b.scl() && b.pullups_declared());
}

#[test]
fn the_master_cannot_start_on_a_bus_without_pullups_and_the_model_says_so() {
    let mut p = Prog::default();
    p.start().send(0xA0).push(movlw(0x55)).push(movwf(0x20)).stop();
    let mut sys = undeclared_system(&p.end());
    let (dev, st) = slave(0xA0, &[]);
    sys.lines.i2c.add_device(dev);
    setup_master(&mut sys, 9);
    run_us(&mut sys, 2000.0);
    assert_eq!(sys.bus.peek(PIR2) & 0x08, 0x08, "BCLIF: el bus no está libre al empezar el Start");
    assert!(st.lock().unwrap().got_addr.is_empty(), "el esclavo no vio ninguna dirección");
    assert!(sys.warnings.iter().any(|w| w.contains("sin resistencias de subida")), "{:?}", sys.warnings);
}

#[test]
fn declaring_the_pullups_removes_the_warning_and_the_bus_works() {
    let mut p = Prog::default();
    p.start().send(0xA0).stop();
    for declare in [false, true] {
        let mut sys = undeclared_system(&p.clone().end());
        let (dev, st) = slave(0xA0, &[]);
        sys.lines.i2c.add_device(dev);
        if declare {
            sys.lines.i2c.set_pullups(I2cPullups::both(4700.0, 100e-12));
        }
        setup_master(&mut sys, 9);
        run_us(&mut sys, 2000.0);
        assert_eq!(sys.warnings.iter().any(|w| w.contains("sin resistencias de subida")), !declare);
        assert_eq!(st.lock().unwrap().got_addr == vec![0xA0], declare);
    }
}

// ------------------------------------------------------------------ modelo físico de las líneas (LineElec)
mod physical {
    use super::*;
    use pyxpic_sim::lines::LineElec;

    fn elec(r_up: Option<f64>, v_up: f64) -> [LineElec; 2] {
        [LineElec { v_up, r_up, r_low_mcu: 100.0, r_low_dev: 300.0, farads: 1e-9, v_ih: 3.5, v_il: 1.5 }; 2]
    }

    #[test]
    fn the_first_circuit_starts_the_lines_at_their_open_circuit_voltage() {
        let mut bus = I2cBus::default();
        bus.set_electrical(SimTime::ZERO, elec(Some(2000.0), 4.2));
        assert!((bus.v_at(0, SimTime::ZERO) - 4.2).abs() < 1e-9);
        assert!(bus.sda() && bus.scl(), "arranca en alto");
        let mut open = I2cBus::default();
        open.set_electrical(SimTime::ZERO, elec(None, 4.2));
        assert!(open.v_at(0, SimTime::ZERO).abs() < 1e-9 && !open.sda(), "sin resistencia de subida la línea arranca baja");
    }

    #[test]
    fn a_line_pulled_by_the_chip_and_a_device_goes_to_the_divider_of_their_parallel_transistors() {
        let mut bus = I2cBus::default();
        bus.set_electrical(SimTime::ZERO, elec(Some(2000.0), 5.0));
        // el chip y un guion externo (resistencia de dispositivo) tiran de SDA a la vez: 100 Ω || 300 Ω = 75 Ω
        bus.drive_ext(I2cPin::Sda, [(SimTime::ZERO, true)]);
        bus.apply_ext(SimTime::ZERO);
        bus.set_mcu(SimTime::ZERO, true, false);
        let v = bus.v_at(0, SimTime(1_000_000_000)); // 1 ms: régimen permanente
        let expected = 5.0 * 75.0 / (2000.0 + 75.0);
        assert!((v - expected).abs() < 1e-3, "{v} contra {expected}");
        bus.settle(SimTime(1_000_000_000));
        assert!(!bus.sda());
        // solo el dispositivo: 300 Ω
        let mut dev = I2cBus::default();
        dev.set_electrical(SimTime::ZERO, elec(Some(2000.0), 5.0));
        dev.drive_ext(I2cPin::Sda, [(SimTime::ZERO, true)]);
        dev.apply_ext(SimTime::ZERO);
        let v = dev.v_at(0, SimTime(1_000_000_000));
        assert!((v - 5.0 * 300.0 / 2300.0).abs() < 1e-3, "{v}");
    }

    #[test]
    fn the_configured_hold_time_keeps_sda_behind_the_scl_fall() {
        use pyxpic_sim::lines::Confidence;
        // SCL cae despacio (10 nF) y SDA sube deprisa: sin retención SDA se adelantaría a SCL
        let line = |r_up: f64, farads: f64| LineElec { v_up: 5.0, r_up: Some(r_up), r_low_mcu: 100.0, r_low_dev: 300.0, farads, v_ih: 3.5, v_il: 1.5 };
        let edge = |hold_ps: u64| {
            let mut bus = I2cBus::default();
            bus.set_data_hold(hold_ps, Confidence::Measured);
            bus.set_electrical(SimTime::ZERO, [line(500.0, 100e-12), line(20_000.0, 10e-9)]);
            bus.set_mcu(SimTime::ZERO, true, false);
            let mut now = SimTime::ZERO;
            while let Some(t) = bus.next_rise(now, SimTime(1_000_000_000)) {
                now = t;
                bus.settle(t);
            }
            // SDA queda baja; ahora SDA se suelta y SCL se baja en el mismo instante
            let t0 = SimTime(100_000_000);
            bus.set_electrical(t0, [line(500.0, 100e-12), line(20_000.0, 10e-9)]);
            bus.set_mcu(t0, false, true);
            let mut now = t0;
            while let Some(t) = bus.next_rise(now, SimTime(1_000_000_000)) {
                now = t;
                bus.settle(t);
            }
            let fall = bus.scl_hist.iter().rev().find(|e| !e.1).unwrap().0;
            let rise = bus.sda_hist.iter().rev().find(|e| e.1).unwrap().0;
            (rise.ps() as i64 - fall.ps() as i64, bus.data_hold())
        };
        let (gap_short, h) = edge(100_000);
        assert_eq!(h, (100_000, Confidence::Measured));
        assert!(gap_short >= 100_000, "SDA cambia al menos 100 ns después de SCL: {gap_short}");
        let (gap_long, _) = edge(5_000_000);
        assert!(gap_long >= 5_000_000, "{gap_long}");
        assert!(gap_long > gap_short + 4_000_000, "{gap_short} contra {gap_long}");
    }
}
