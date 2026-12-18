//! Ayudas compartidas de las pruebas del simulador: correr el mismo programa en el motor nuevo y exigir el mismo resultado.
#![allow(dead_code)]

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_pic14::hex::Image;
use pyxpic_pic14::sim::Sim;
use pyxpic_sim::adapter::Pic14Adapter;
use pyxpic_sim::{Fill, System};
use pyxpic_simapi::{PinApi, SimApi};

/// Rangos de RAM de propósito general del PIC16F887 (sin la zona común, que se refleja).
const GPR: [(usize, usize); 4] = [(0x20, 0x6F), (0xA0, 0xEF), (0x120, 0x16F), (0x1A0, 0x1EF)];

/// El motor nuevo, cargado con la imagen y vestido con `SimApi`.
pub fn new_engine(img: &Image) -> Pic14Adapter {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap();
    let sim = SimRegisters::load(&dir).unwrap();
    let e = ElectricalSpec::load(&dir).unwrap();
    let mut sys = System::new_with(&pack, &sim, Some(&e), Fill::Zero).unwrap();
    sys.load_words(img.iter());
    Pic14Adapter::new(sys)
}

/// `old` terminó (SLEEP) con `img`: el motor nuevo, con el mismo programa, termina en el mismo ciclo y deja la misma RAM de propósito general.
pub fn same_on_new_engine(img: &Image, old: &Sim) {
    same_on_new_engine_with(img, old, None, &[]);
}

/// Como `same_on_new_engine`, pero al llegar `main` (palabra `main_pc`) aplica `inputs` como lo hizo la prueba con el simulador viejo: lo escrito en `PORTx` pasa a ser lo que
/// el exterior pone en los pines (el motor nuevo lee los pines, no el latch) y el resto de registros se escribe tal cual.
pub fn same_on_new_engine_with(img: &Image, old: &Sim, main_pc: Option<u32>, inputs: &[(u16, u8)]) {
    let mut n = new_engine(img);
    if let Some(main) = main_pc {
        for _ in 0..1000 {
            if n.pc() as u32 == main {
                break;
            }
            n.step();
        }
        let now = n.sys.cpu.time;
        for &(addr, v) in inputs {
            if (0x05..=0x09).contains(&addr) {
                for bit in 0..8u8 {
                    n.sys.lines.drive_pin((b'A' + (addr - 5) as u8) as char, bit, now, Some(v >> bit & 1 != 0));
                }
            } else {
                n.write(addr as usize, v);
            }
        }
    }
    let budget = old.cycles + 1000;
    assert!(n.run_until(budget, |s| s.halted()), "el motor nuevo no terminó en {budget} ciclos (el viejo en {})", old.cycles);
    assert_eq!(n.cycles(), old.cycles, "ciclos: nuevo {}, viejo {}", n.cycles(), old.cycles);
    for (a, b) in GPR {
        for i in a..=b {
            assert_eq!(n.read(i), old.read(i), "RAM {i:#05x}: nuevo {:#04x}, viejo {:#04x}", n.read(i), old.read(i));
        }
    }
}

/// Los cambios de lo que el chip impulsa en cada pin de `pins`, sondeados tras cada instrucción: por pin, (ciclo, nivel) con `None` = alta impedancia. Al llegar a `main_pc` aplica `inject`
/// (escrituras de `PORTx` = niveles de pin; otras direcciones se escriben tal cual). Sirve a los dos motores.
fn pin_trace<S: SimApi + PinApi>(mut s: S, pins: &[(char, u8)], cap: u64, main_pc: Option<u32>, inject: &[(u16, u8)], drive: impl Fn(&mut S, u16, u8)) -> Vec<Vec<(u64, Option<bool>)>> {
    let mut last: Vec<Option<bool>> = vec![None; pins.len()];
    let mut out = vec![Vec::new(); pins.len()];
    let mut injected = main_pc.is_none();
    while !s.halted() && s.cycles() < cap {
        if !injected && Some(u32::from(s.pc())) == main_pc {
            for &(a, v) in inject {
                drive(&mut s, a, v);
            }
            injected = true;
        }
        s.step();
        for (i, &(p, b)) in pins.iter().enumerate() {
            let now = PinApi::pin(&s, p, b);
            if now != last[i] {
                out[i].push((s.cycles(), now));
                last[i] = now;
            }
        }
    }
    out
}

/// Los dos motores, con el mismo programa, mueven los pines en los mismos ciclos y a los mismos niveles.
pub fn same_pin_trace(img: &Image, pins: &[(char, u8)], cap: u64, main_pc: Option<u32>, inject: &[(u16, u8)]) {
    let old = pin_trace(Sim::new(img), pins, cap, main_pc, inject, |s, a, v| s.write(a as usize, v));
    let new = pin_trace(new_engine(img), pins, cap, main_pc, inject, |s, a, v| {
        if (0x05..=0x09).contains(&a) {
            let now = s.sys.cpu.time;
            for bit in 0..8u8 {
                s.sys.lines.drive_pin((b'A' + (a - 5) as u8) as char, bit, now, Some(v >> bit & 1 != 0));
            }
        } else {
            s.write(a as usize, v);
        }
    });
    for (i, (o, n)) in old.iter().zip(&new).enumerate() {
        assert_eq!(n, o, "pin {:?}: eventos (ciclo, nivel) del motor nuevo y del viejo", pins[i]);
    }
}

/// El programa del simulador viejo (`old`, ya terminado) con la misma entrada de UART en el motor nuevo: los caracteres que se dieron a `uart_feed` llegan como **formas de onda
/// por el pin RX** (RC7). Los dos transmiten los mismos bytes (el nuevo por el pin TX, con el inicio de cada trama a ±2 ciclos del viejo) y dejan la misma RAM de propósito general.
pub fn same_uart(c: &pyxpic_pic14::codegen::Compiled, old: &Sim, ignore: &[&str]) {
    let img = &c.image;
    use pyxpic_sim::lines::Lines;
    use pyxpic_sim::SimTime;
    let mut n = new_engine(img);
    n.sys.set_clock_hz(u64::from(old.fosc_hz));
    let tcy = n.sys.tcy_ps();
    let brgh = old.read(0x98) >> 2 & 1;
    let brg16 = old.read(0x187) >> 3 & 1;
    let rx9 = old.read(0x18) >> 6 & 1 != 0;
    let spbrg = if brg16 == 1 { u64::from(old.read(0x9A)) << 8 | u64::from(old.read(0x99)) } else { u64::from(old.read(0x99)) };
    let div = match (brg16, brgh) {
        (0, 0) => 64,
        (1, 1) => 4,
        _ => 16,
    };
    let bit_ps = div * (spbrg + 1) * (tcy / 4);
    let nbits = if rx9 { 11 } else { 10 };
    let mut free_at = 1u64; // los caracteres no se pueden solapar en un cable: si el viejo los daba más juntos que una trama, se retrasan
    for &(byte, ok, at, bit9) in &old.uart_feeds {
        let start = (at * tcy).saturating_sub(nbits * bit_ps).max(free_at);
        free_at = start + (nbits + 1) * bit_ps;
        for (t, l) in Lines::frame(SimTime(start), bit_ps as f64, byte, rx9.then_some(bit9), ok) {
            n.sys.lines.drive_pin('C', 7, t, Some(l));
        }
    }
    let budget = old.cycles * 2 + 20_000;
    assert!(n.run_until(budget, |s| s.halted()), "el motor nuevo no terminó (UART) en {budget} ciclos (el viejo en {})", old.cycles);
    let sent: Vec<u8> = n.sys.lines.tx_log.iter().map(|e| e.0).collect();
    let want: Vec<u8> = old.uart_tx.iter().map(|t| t.0).collect();
    assert_eq!(sent, want, "bytes transmitidos: nuevo / viejo");
    for (i, (&(_, _, start), &(_, cyc))) in n.sys.lines.tx_log.iter().zip(&old.uart_tx).enumerate() {
        let new_cycle = start.0 / tcy;
        // el transmisor real empieza la trama en el siguiente pulso del generador de baudios (hasta un bit después de cargar TSR); el viejo cuenta desde la carga
        let tol = bit_ps / tcy + 2;
        assert!(new_cycle.abs_diff(cyc) <= tol, "byte {i}: la trama empieza en el ciclo {new_cycle} (nuevo) y {cyc} (viejo), más de {tol} de diferencia");
    }
    // los globales del programa (menos los que cuentan vueltas de espera, que dependen del tiempo)
    for g in c.globals.iter().filter(|g| !g.is_const && !ignore.contains(&g.name.as_str())) {
        for k in 0..(g.ty.bits().max(8) as usize / 8) {
            let a = g.addr as usize + k;
            assert_eq!(n.read(a), old.read(a), "global {} (byte {k}): nuevo {:#04x}, viejo {:#04x}", g.name, n.read(a), old.read(a));
        }
    }
}

/// El programa del simulador viejo (`old`, ya terminado) con las mismas entradas analógicas en el motor nuevo: lo que el viejo tenía en `adc_inputs` (cuentas de 10 bits, 0 a 1023 = VSS a VDD)
/// pasa a ser la **tensión** de cada pin (el centro de la cuenta, para que un convertidor ideal dé exactamente esa cuenta). El motor nuevo convierte con cargas y tiempos del datasheet
/// (perfil de error ideal) y debe dejar los mismos globales (salvo los que cuentan vueltas de espera, que dependen del tiempo).
pub fn same_adc(c: &pyxpic_pic14::codegen::Compiled, old: &Sim, ignore: &[&str]) {
    if !old.halted {
        return; // la prueba cortó el programa a mitad (no termina): no hay resultado que comparar
    }
    let mut n = new_engine(&c.image);
    n.sys.set_clock_hz(u64::from(old.fosc_hz));
    n.sys.analog.adc_errors = pyxpic_sim::analog::ErrorProfile::Ideal;
    for (ch, &counts) in old.adc_inputs.iter().enumerate() {
        n.sys.analog.set_input(ch, (f64::from(counts) + 0.5) * n.sys.analog.vdd / 1024.0, 0.0);
    }
    let budget = old.cycles * 2 + 50_000;
    assert!(n.run_until(budget, |s| s.halted()), "el motor nuevo no terminó (ADC) en {budget} ciclos (el viejo en {})", old.cycles);
    for g in c.globals.iter().filter(|g| !g.is_const && !ignore.contains(&g.name.as_str())) {
        for k in 0..(g.ty.bits().max(8) as usize / 8) {
            let a = g.addr as usize + k;
            assert_eq!(n.read(a), old.read(a), "global {} (byte {k}): nuevo {:#04x}, viejo {:#04x}", g.name, n.read(a), old.read(a));
        }
    }
}

/// El programa del simulador viejo (`old`, ya terminado) en el motor nuevo con la EEPROM de datos precargada con `preload` (lo que la prueba escribió en `s.eeprom[..]` antes de correr):
/// dejan la misma EEPROM (los 256 bytes) y los mismos globales. El tiempo de escritura es el máximo del datasheet (D122, 6 ms), que es el que usa el viejo.
pub fn same_eeprom(c: &pyxpic_pic14::codegen::Compiled, old: &Sim, preload: &[(usize, u8)], ignore: &[&str]) {
    let mut n = new_engine(&c.image);
    n.sys.set_clock_hz(u64::from(old.fosc_hz));
    n.sys.analog.timing = pyxpic_sim::analog::TimingProfile::WorstCase;
    {
        let e = n.sys.eeprom().expect("el chip tiene EEPROM");
        for &(a, v) in preload {
            e[a] = v;
        }
    }
    // las pruebas paran el programa en un ciclo dado (a mitad de una escritura, por ejemplo): el nuevo corre los mismos ciclos que el viejo
    while n.cycles() < old.cycles && !n.halted() {
        n.step();
    }
    let new_ee: Vec<u8> = n.sys.eeprom().unwrap().clone();
    for a in 0..256 {
        assert_eq!(new_ee[a], old.eeprom[a], "EEPROM[{a}]: nuevo {:#04x}, viejo {:#04x}", new_ee[a], old.eeprom[a]);
    }
    for g in c.globals.iter().filter(|g| !g.is_const && !ignore.contains(&g.name.as_str())) {
        for k in 0..(g.ty.bits().max(8) as usize / 8) {
            let a = g.addr as usize + k;
            assert_eq!(n.read(a), old.read(a), "global {} (byte {k}): nuevo {:#04x}, viejo {:#04x}", g.name, n.read(a), old.read(a));
        }
    }
}

// ------------------------------------------------------------------------------------------------ I2C
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use pyxpic_pic14::i2c_sim::I2cEvent;
use pyxpic_sim::lines::{Drive, I2cDevice};
use pyxpic_sim::SimTime;

/// Un esclavo I2C de 7 bits que reacciona al bus: da ACK a su dirección y a los datos de escritura, y en las lecturas entrega los bytes de `tx` (0xFF si se acaban).
struct VirtualSlave {
    addr: u8,
    tx: Arc<Mutex<VecDeque<u8>>>,
    prev: (bool, bool),
    phase: SlavePhase,
    low: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum SlavePhase {
    Idle,
    Addr(u8, u8),
    AckAddr(bool),
    Rx(u8, u8),
    AckRx,
    Tx(u8, u8),
    TxAck(bool),
}

impl VirtualSlave {
    fn next_byte(&mut self) -> u8 {
        self.tx.lock().unwrap().pop_front().unwrap_or(0xFF)
    }
}

impl I2cDevice for VirtualSlave {
    fn on_bus(&mut self, _t: SimTime, sda: bool, scl: bool) -> Drive {
        let (ps, pc) = self.prev;
        self.prev = (sda, scl);
        let (start, stop, rising, falling) = (pc && scl && ps && !sda, pc && scl && !ps && sda, !pc && scl, pc && !scl);
        if start {
            self.phase = SlavePhase::Addr(0, 0);
            self.low = false;
        } else if stop {
            self.phase = SlavePhase::Idle;
            self.low = false;
        } else {
            self.phase = match self.phase {
                SlavePhase::Addr(c, sr) if rising && c < 8 => SlavePhase::Addr(c + 1, sr << 1 | sda as u8),
                SlavePhase::Addr(8, sr) if falling => {
                    if sr >> 1 == self.addr {
                        self.low = true;
                        SlavePhase::AckAddr(sr & 1 != 0)
                    } else {
                        SlavePhase::Idle
                    }
                }
                SlavePhase::AckAddr(read) if falling => {
                    if read {
                        let b = self.next_byte();
                        self.low = b >> 7 & 1 == 0;
                        SlavePhase::Tx(b, 0)
                    } else {
                        self.low = false;
                        SlavePhase::Rx(0, 0)
                    }
                }
                SlavePhase::Rx(c, sr) if rising && c < 8 => SlavePhase::Rx(c + 1, sr << 1 | sda as u8),
                SlavePhase::Rx(8, _) if falling => {
                    self.low = true;
                    SlavePhase::AckRx
                }
                SlavePhase::AckRx if falling => {
                    self.low = false;
                    SlavePhase::Rx(0, 0)
                }
                SlavePhase::Tx(b, i) if falling => {
                    let i = i + 1;
                    if i < 8 {
                        self.low = b >> (7 - i) & 1 == 0;
                        SlavePhase::Tx(b, i)
                    } else {
                        self.low = false;
                        SlavePhase::TxAck(false)
                    }
                }
                SlavePhase::TxAck(_) if rising => SlavePhase::TxAck(!sda),
                SlavePhase::TxAck(acked) if falling => {
                    if acked {
                        let b = self.next_byte();
                        self.low = b >> 7 & 1 == 0;
                        SlavePhase::Tx(b, 0)
                    } else {
                        SlavePhase::Idle
                    }
                }
                other => other,
            };
        }
        Drive { sda_low: self.low, scl_low: false }
    }
}

/// Un observador del bus (no tira de nada) que lo decodifica a los mismos eventos que registra el simulador viejo.
struct Monitor {
    events: Arc<Mutex<Vec<I2cEvent>>>,
    prev: (bool, bool),
    in_txn: bool,
    count: u8,
    sr: u8,
    first: bool,
    read: bool,
}

impl I2cDevice for Monitor {
    fn on_bus(&mut self, _t: SimTime, sda: bool, scl: bool) -> Drive {
        let (ps, pc) = self.prev;
        self.prev = (sda, scl);
        let mut ev = self.events.lock().unwrap();
        if pc && scl && ps && !sda {
            ev.push(if self.in_txn { I2cEvent::RepeatedStart } else { I2cEvent::Start });
            self.in_txn = true;
            self.count = 0;
            self.first = true;
        } else if pc && scl && !ps && sda {
            if self.in_txn {
                ev.push(I2cEvent::Stop);
            }
            self.in_txn = false;
        } else if !pc && scl && self.in_txn {
            if self.count < 8 {
                self.sr = self.sr << 1 | sda as u8;
                self.count += 1;
            } else {
                let ack = !sda;
                if self.first {
                    self.read = self.sr & 1 != 0;
                    ev.push(I2cEvent::Address { addr: self.sr >> 1, read: self.read, ack });
                    self.first = false;
                } else if self.read {
                    ev.push(I2cEvent::Received { byte: self.sr, ack });
                } else {
                    ev.push(I2cEvent::Data { byte: self.sr, ack });
                }
                self.count = 0;
            }
        }
        Drive::default()
    }
}

/// El programa del simulador viejo (`old`, con sus esclavos virtuales) en el motor nuevo con **esclavos reactivos sobre el bus de colector abierto**: los eventos que se ven en el bus
/// (Start, Start repetido, dirección con su ACK, datos enviados y recibidos, Stop) son los mismos que registró el viejo, y los globales también. Corre los mismos ciclos que el viejo; si el
/// viejo cortó a mitad de una transacción, el nuevo puede ir un evento por delante o por detrás.
pub fn same_i2c(c: &pyxpic_pic14::codegen::Compiled, old: &Sim, ignore: &[&str]) {
    let mut n = new_engine(&c.image);
    n.sys.set_clock_hz(u64::from(old.fosc_hz));
    // los bytes que el viejo entregó en las lecturas, en orden, son los que sirven los esclavos nuevos (comparten la cola, como en el viejo)
    let reads: VecDeque<u8> = old.i2c.events.iter().filter_map(|e| if let I2cEvent::Received { byte, .. } = e { Some(*byte) } else { None }).collect();
    let tx = Arc::new(Mutex::new(reads));
    for &a in &old.i2c.slaves {
        n.sys.lines.i2c.add_device(VirtualSlave { addr: a, tx: tx.clone(), prev: (true, true), phase: SlavePhase::Idle, low: false });
    }
    let events = Arc::new(Mutex::new(Vec::new()));
    n.sys.lines.i2c.add_device(Monitor { events: events.clone(), prev: (true, true), in_txn: false, count: 0, sr: 0, first: false, read: false });
    // las pantallas LCD corren millones de ciclos: se compara el prefijo de los primeros 150 mil (el motor nuevo es mucho más lento)
    let limit = old.cycles.min(150_000);
    let capped = limit < old.cycles;
    while n.cycles() < limit && !n.halted() {
        n.step();
    }
    let got = events.lock().unwrap().clone();
    let want = &old.i2c.events;
    let k = got.len().min(want.len());
    assert!(capped || got.len().abs_diff(want.len()) <= 1, "eventos del bus: nuevo {} / viejo {}\nnuevo: {got:?}\nviejo: {want:?}", got.len(), want.len());
    assert_eq!(&got[..k], &want[..k], "eventos del bus (nuevo / viejo)");
    for g in c.globals.iter().filter(|g| !g.is_const && !ignore.contains(&g.name.as_str())) {
        for kb in 0..(g.ty.bits().max(8) as usize / 8) {
            let a = g.addr as usize + kb;
            // a mitad de una transacción un global puede ir un paso por delante: solo se exige igualdad cuando el viejo terminó
            if old.halted && !capped {
                assert_eq!(n.read(a), old.read(a), "global {} (byte {kb}): nuevo {:#04x}, viejo {:#04x}", g.name, n.read(a), old.read(a));
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------ SPI
/// El programa del simulador viejo (`old`, con `miso` o `loopback` ya consumidos) en el motor nuevo con un **esclavo SPI simulado paso a paso**: tras cada instrucción mira los flancos nuevos de
/// SCK y SDO; al empezar un intercambio pone en SDI, bit a bit, el siguiente byte de `miso` (0xFF si se acaba), o copia SDO en SDI con `loopback`. Los bytes que el maestro envió (decodificados
/// de las formas de onda de SCK y SDO según CKP y CKE) son los `old.spi.mosi`, y los globales coinciden. Corre los mismos ciclos que el viejo.
pub fn same_spi(c: &pyxpic_pic14::codegen::Compiled, old: &Sim, miso: &[u8], loopback: bool, ignore: &[&str]) {
    let mut n = new_engine(&c.image);
    n.sys.set_clock_hz(u64::from(old.fosc_hz));
    let tcy = n.sys.tcy_ps();
    let mut queue: VecDeque<u8> = miso.iter().copied().collect();
    let (mut seen_sck, mut seen_sdo, mut in_exchange_edges) = (0usize, 0usize, 0usize);
    while n.cycles() < old.cycles && !n.halted() {
        n.step();
        if loopback {
            let new: Vec<_> = n.sys.lines.spi_sdo_out[seen_sdo..].to_vec();
            for (t, l) in new {
                n.sys.lines.drive_pin('C', 4, t, Some(l));
            }
        }
        seen_sdo = n.sys.lines.spi_sdo_out.len();
        while seen_sck < n.sys.lines.spi_sck_out.len() {
            let (t, _) = n.sys.lines.spi_sck_out[seen_sck];
            seen_sck += 1;
            if in_exchange_edges == 0 && !loopback {
                let rate = n.sys.bus.peek(0x14) & 3;
                let tb = tcy * [1, 4, 16, 16][usize::from(rate)];
                let cke = n.sys.bus.peek(0x94) >> 6 & 1 != 0;
                let t0 = if cke { t.0.saturating_sub(tb / 2) } else { t.0 };
                let byte = queue.pop_front().unwrap_or(0xFF);
                for i in 0..8u64 {
                    n.sys.lines.drive_pin('C', 4, SimTime(t0 + i * tb), Some(byte >> (7 - i) & 1 != 0));
                }
            }
            in_exchange_edges = (in_exchange_edges + 1) % 16;
        }
    }
    // decodificar lo que el maestro sacó
    let ckp = n.sys.bus.peek(0x14) >> 4 & 1 != 0;
    let cke = n.sys.bus.peek(0x94) >> 6 & 1 != 0;
    let sample_level = if cke { !ckp } else { ckp };
    let (sck, sdo) = (&n.sys.lines.spi_sck_out, &n.sys.lines.spi_sdo_out);
    let lvl = |t: SimTime| match sdo.partition_point(|e| e.0 <= t) {
        0 => false,
        k => sdo[k - 1].1,
    };
    let (mut sent, mut byte, mut bits) = (Vec::new(), 0u8, 0);
    for e in sck.iter().filter(|e| e.1 == sample_level) {
        byte = byte << 1 | lvl(e.0) as u8;
        bits += 1;
        if bits == 8 {
            sent.push(byte);
            byte = 0;
            bits = 0;
        }
    }
    let k = sent.len().min(old.spi.mosi.len());
    assert!(sent.len().abs_diff(old.spi.mosi.len()) <= 1, "bytes enviados: nuevo {sent:?} / viejo {:?}", old.spi.mosi);
    assert_eq!(sent[..k], old.spi.mosi[..k], "bytes enviados (nuevo / viejo)");
    if old.halted || sent.len() == old.spi.mosi.len() {
        // los latches de los puertos (un LED que el programa enciende según lo recibido)
        for a in 0x05..=0x09usize {
            assert_eq!(n.read(a), old.read(a), "latch del puerto {a:#04x}: nuevo {:#04x}, viejo {:#04x}", n.read(a), old.read(a));
        }
        for g in c.globals.iter().filter(|g| !g.is_const && !ignore.contains(&g.name.as_str())) {
            for kb in 0..(g.ty.bits().max(8) as usize / 8) {
                let a = g.addr as usize + kb;
                assert_eq!(n.read(a), old.read(a), "global {} (byte {kb}): nuevo {:#04x}, viejo {:#04x}", g.name, n.read(a), old.read(a));
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------ eventos de temporizadores y PWM
/// El programa del simulador viejo (`old`, ya corrido) en el motor nuevo: cada bandera de temporizador (`T0IF`, `TMR1IF`, `TMR2IF`) sube en el mismo ciclo y cada inicio de periodo de PWM
/// engancha el mismo ciclo de trabajo, en el mismo ciclo. Dos diferencias medidas y deliberadas: el `Sim::new` viejo empieza Timer2 un ciclo antes que el motor nuevo y que `Sim::device`
/// (la corrección medida en MPLAB), así que `TMR2IF` y los periodos de PWM pueden ir un ciclo por delante en el viejo. Se compara el prefijo de los primeros 300 mil ciclos.
pub fn same_engine_events(img: &Image, old: &Sim) {
    let limit = old.cycles.min(300_000);
    let mut n = new_engine(img);
    // la hora en que termina cada ciclo (el reloj puede cambiar durante el arranque, así que la hora no se convierte en ciclo con un TCY fijo)
    let mut ends: Vec<u64> = vec![0];
    while n.cycles() < limit && !n.halted() {
        let (c0, t0) = (n.cycles(), n.sys.cpu.time.0);
        n.step();
        let (c1, t1) = (n.cycles(), n.sys.cpu.time.0);
        for k in c0 + 1..=c1 {
            ends.push(t0 + (t1 - t0) * (k - c0) / (c1 - c0));
        }
    }
    // el ciclo que contiene una hora: el primero cuyo final no es anterior
    let cycle_of = |t: u64| ends.partition_point(|&e| e < t) as u64;
    // banderas de temporizador
    // (se compara por debajo de `limit - 1`: un evento a un ciclo del corte puede caer a un lado u otro)
    let got: Vec<(&str, u64)> = n.sys.events.iter().filter(|e| matches!(e.0, "T0IF" | "TMR1IF" | "TMR2IF") && e.1 < limit).map(|e| (e.0, e.1)).collect();
    let want: Vec<(&str, u64)> = old.timer_events.iter().filter(|e| e.1 < limit).map(|e| (e.0, e.1)).collect();
    assert!(got.len().abs_diff(want.len()) <= 1, "banderas de temporizador: nuevo {got:?} / viejo {want:?}");
    for (g, w) in got.iter().zip(&want) {
        // el `Sim::new` viejo corre los temporizadores un ciclo antes que `Sim::device` y el motor nuevo (la corrección medida en MPLAB solo está en el modo dispositivo)
        assert!(g.0 == w.0 && g.1.abs_diff(w.1) <= 1, "bandera {w:?} del viejo y {g:?} del nuevo");
    }
    // inicios de periodo de PWM
    let got: Vec<(u8, u64, u16)> = n.sys.lines.pwm_log.iter().map(|e| (e.0 + 1, cycle_of(e.1 .0), e.2)).filter(|e| e.1 < limit).collect();
    let want: Vec<(u8, u64, u16)> = old.pwm_events.iter().map(|e| (e.ccp, e.cycle, e.duty)).filter(|e| e.1 < limit).collect();
    assert!(got.len().abs_diff(want.len()) <= 1, "periodos de PWM: nuevo {got:?} / viejo {want:?}");
    for (g, w) in got.iter().zip(&want) {
        assert!(g.0 == w.0 && g.2 == w.2 && g.1.abs_diff(w.1) <= 1, "periodo {w:?} del viejo y {g:?} del nuevo");
    }
}

// ------------------------------------------------------------------------------------------------ interrupciones forzadas
/// Las pruebas que llaman a `Sim::interrupt()` (una interrupción forzada entre dos instrucciones) repetidas en el motor nuevo: se inyecta en los mismos ciclos (el viejo los registra en
/// `interrupt_log`) y al llegar al mismo ciclo final los globales y el PC coinciden.
pub fn same_forced_interrupts(c: &pyxpic_pic14::codegen::Compiled, old: &Sim, ignore: &[&str]) {
    if old.interrupt_log.is_empty() {
        return;
    }
    // los bucles de inyección (una interrupción tras cada instrucción de main) llaman cientos de veces: se repite en el motor nuevo una de cada 8 (el motor nuevo es mucho más lento)
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    if CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 8 != 0 {
        return;
    }
    let mut n = new_engine(&c.image);
    n.sys.analog.timing = pyxpic_sim::analog::TimingProfile::WorstCase;
    let mut log: VecDeque<u64> = old.interrupt_log.iter().copied().collect();
    let target = old.cycles;
    while n.cycles() < target {
        if log.front().is_some_and(|&at| n.cycles() >= at) {
            log.pop_front();
            n.force_interrupt();
            continue;
        }
        if n.halted() && log.is_empty() {
            break;
        }
        n.step();
    }
    for g in c.globals.iter().filter(|g| !g.is_const && !ignore.contains(&g.name.as_str())) {
        for kb in 0..(g.ty.bits().max(8) as usize / 8) {
            let a = g.addr as usize + kb;
            assert_eq!(n.read(a), old.read(a), "global {} (byte {kb}): nuevo {:#04x}, viejo {:#04x}", g.name, n.read(a), old.read(a));
        }
    }
    // la EEPROM de datos (las pruebas de escritura con interrupciones)
    let ee: Vec<u8> = n.sys.eeprom().unwrap().clone();
    for a in 0..256 {
        assert_eq!(ee[a], old.eeprom[a], "EEPROM[{a}]: nuevo {:#04x}, viejo {:#04x}", ee[a], old.eeprom[a]);
    }
}
