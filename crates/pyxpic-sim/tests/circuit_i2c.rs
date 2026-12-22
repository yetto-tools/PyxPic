//! M3j: el bus I²C sobre la red física: pull-ups a varias tensiones y en paralelo, VOL, corriente de sumidero, cortocircuitos, módulos apagados y dispositivos de 3,3 V.
use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::circuit::{CircuitBuilder, CircuitSim, Confidence, DevElec, DiagKind, NetId, Param, Part, GND};
use pyxpic_sim::damage::{Health, PinFault, SimMode};
use pyxpic_sim::lines::{Drive, I2cDevice};
use pyxpic_sim::stress::StressKind;
use pyxpic_sim::time::SimTime;

const US: u64 = 1_000_000;
const MS: u64 = 1_000_000_000;

struct Chip {
    pack: DevicePack,
    sim: SimRegisters,
    el: ElectricalSpec,
}

fn chip() -> Chip {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    Chip { pack: DevicePack::load(&dir).unwrap(), sim: SimRegisters::load(&dir).unwrap(), el: ElectricalSpec::load(&dir).unwrap() }
}

fn words(p: &[u16]) -> Vec<(u32, u16)> {
    p.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x3FD4), (0x2008, 0x3FFF)]).collect()
}

/// Un dispositivo que contesta ACK a cualquier byte tras un Start.
struct AckAll {
    prev: (bool, bool),
    clocks: u8,
    active: bool,
    low: bool,
}

impl I2cDevice for AckAll {
    fn on_bus(&mut self, _t: SimTime, sda: bool, scl: bool) -> Drive {
        let (ps, pc) = self.prev;
        self.prev = (sda, scl);
        if pc && scl && ps && !sda {
            (self.active, self.clocks, self.low) = (true, 0, false);
        } else if pc && scl && !ps && sda {
            (self.active, self.low) = (false, false);
        } else if self.active && !pc && scl {
            self.clocks += 1;
        } else if self.active && pc && !scl {
            if self.clocks == 8 {
                self.low = true;
            } else if self.clocks == 9 {
                self.low = false;
                self.clocks = 0;
            }
        }
        Drive { sda_low: self.low, scl_low: false }
    }
}

/// Start; envía 0xA0; ACKSTAT (SSPCON2<6>) en 0x20, PIR2 (BCLIF) en 0x21 y 0x22 = 1 al terminar.
fn program() -> Vec<u16> {
    let wait = |here: u16| [0x1C00 | 3 << 7 | 0x0C, 0x2800 | here, 0x1000 | 3 << 7 | 0x0C];
    let mut p = vec![0x1683, 0x30FF, 0x0087, 0x3009, 0x0093, 0x1283, 0x3028, 0x0094, 0x1683, 0x1411, 0x1283];
    p.extend(wait(p.len() as u16));
    p.extend([0x30A0, 0x0093]);
    p.extend(wait(p.len() as u16));
    p.extend([0x1683, 0x0811, 0x1283, 0x3940, 0x00A0, 0x080D, 0x00A1, 0x3001, 0x00A2]);
    let h = p.len() as u16;
    p.push(0x2800 | h);
    p
}

struct Bus<'a> {
    b: CircuitBuilder<'a>,
    vdd: NetId,
    sda: NetId,
    scl: NetId,
}

fn bus<'a>(ch: &'a Chip) -> Bus<'a> {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let (vdd, sda, scl) = (b.net("VDD"), b.net("SDA"), b.net("SCL"));
    b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.2, ramp: None });
    b.pic_power(vdd, 0.003, 1.0e6).pic_pin("RC4", sda).unwrap().pic_pin("RC3", scl).unwrap().i2c_bus(sda, scl);
    b.i2c_device(AckAll { prev: (true, true), clocks: 0, active: false, low: false });
    Bus { b, vdd, sda, scl }
}

fn r(name: &str, a: NetId, b: NetId, ohms: f64) -> Part {
    Part::Resistor { name: name.into(), a, b, ohms, tol: 0.0 }
}

fn run(mut bus: Bus) -> CircuitSim {
    bus.b.program(words(&program()));
    let mut c = bus.b.build().unwrap();
    c.run_until(20 * MS);
    c
}

fn done(c: &CircuitSim) -> bool {
    c.sys.bus.peek(0x22) == 1
}

fn acked(c: &CircuitSim) -> bool {
    done(c) && c.sys.bus.peek(0x20) == 0 && c.sys.bus.peek(0x21) & 8 == 0
}

fn kinds(c: &CircuitSim) -> Vec<DiagKind> {
    c.diagnostics.iter().map(|d| d.kind).collect()
}

fn standard(ch: &Chip, ohms: f64) -> Bus<'_> {
    let mut bu = bus(ch);
    bu.b.add(r("RP_SDA", bu.sda, bu.vdd, ohms)).add(r("RP_SCL", bu.scl, bu.vdd, ohms));
    bu
}

/// Cuándo terminó el programa (µs) o `None` si no terminó en 60 ms.
fn finish(mut bus: Bus) -> (CircuitSim, Option<u64>) {
    bus.b.program(words(&program()));
    let mut c = bus.b.build().unwrap();
    while c.sys.cpu.time.ps() < 60 * MS && !done(&c) {
        c.step();
    }
    let t = done(&c).then(|| c.sys.cpu.time.ps() / US);
    (c, t)
}

fn cap(name: &str, a: NetId, farads: f64) -> Part {
    Part::Capacitor { name: name.into(), a, b: GND, farads, esr: 0.0 }
}

fn line(c: &CircuitSim, i: usize) -> pyxpic_sim::lines::LineElec {
    c.i2c_elec.expect("el bus tiene circuito")[i]
}

#[test]
fn two_modules_with_4k7_pullups_give_2k35_and_the_bus_works() {
    let ch = chip();
    let mut bu = standard(&ch, 4700.0);
    bu.b.add(r("M2_SDA", bu.sda, bu.vdd, 4700.0)).add(r("M2_SCL", bu.scl, bu.vdd, 4700.0));
    let (c, t) = finish(bu);
    for i in 0..2 {
        let e = line(&c, i);
        assert!((e.r_up.unwrap() - 2350.0).abs() < 25.0, "{:?}", e.r_up);
        assert!((e.v_up - 5.0).abs() < 0.01, "{}", e.v_up);
    }
    assert!(acked(&c) && t.is_some());
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
}

#[test]
fn pullups_to_different_voltages_settle_at_their_weighted_average() {
    let ch = chip();
    let mut bu = standard(&ch, 4700.0);
    let v33 = bu.b.net("V33");
    bu.b.add(Part::Supply { name: "REG33".into(), net: v33, volts: 3.3, ohms: 0.5, ramp: None }).add(r("M2_SDA", bu.sda, v33, 4700.0));
    let (c, _) = finish(bu);
    let sda = line(&c, 0);
    // 4,7 kΩ a 5 V y 4,7 kΩ a 3,3 V: 4,15 V con 2,35 kΩ; SCL, solo a 5 V
    assert!((sda.v_up - 4.15).abs() < 0.03, "{}", sda.v_up);
    assert!((sda.r_up.unwrap() - 2350.0).abs() < 30.0);
    assert!((line(&c, 1).v_up - 5.0).abs() < 0.01);
    assert!(acked(&c), "4,15 V sigue por encima de VIH = 3,5 V");
}

#[test]
fn a_weak_sda_pullup_gives_slow_edges_then_errors_then_a_hung_bus() {
    let ch = chip();
    let with = |ohms: f64| {
        let mut bu = bus(&ch);
        bu.b.add(r("RP_SDA", bu.sda, bu.vdd, ohms)).add(r("RP_SCL", bu.scl, bu.vdd, 4700.0)).add(cap("C_SDA", bu.sda, 100e-12));
        finish(bu)
    };
    let (good, _) = with(4700.0);
    assert!(acked(&good) && good.diagnostics.is_empty(), "{:?}", good.diagnostics);
    // 22 kΩ: funciona pero el flanco (≈ 3 µs) incumple el modo estándar
    let (slow, _) = with(22e3);
    assert!(acked(&slow));
    let d = slow.diagnostics.iter().find(|d| d.kind == DiagKind::I2cSlowEdge).expect("flanco lento");
    assert_eq!((d.component.as_str(), d.net.as_deref()), ("bus I2C SDA", Some("SDA")));
    // 47 kΩ: el maestro no ve el ACK
    let (nack, t) = with(47e3);
    // el condensador del cable no cambia la resistencia equivalente que ve el bus (solo su constante de tiempo)
    assert!((line(&nack, 0).r_up.unwrap() - 47e3).abs() < 500.0, "{:?}", line(&nack, 0).r_up);
    assert!((line(&nack, 0).farads - 150e-12).abs() < 1e-15, "100 pF del cable + 50 pF del pin");
    assert!(t.is_some() && nack.sys.bus.peek(0x20) == 0x40, "NACK");
    assert!(kinds(&nack).contains(&DiagKind::I2cSlowEdge));
    // 470 kΩ: el firmware se queda esperando
    let (hung, t) = with(470e3);
    assert!(t.is_none());
    assert!(kinds(&hung).contains(&DiagKind::I2cSlowEdge));
}

#[test]
fn too_strong_a_pullup_raises_vol_and_the_sink_current_and_finally_blocks_the_bus() {
    let ch = chip();
    let strong = |ohms: f64| finish(standard(&ch, ohms));
    let (ok, _) = strong(4700.0);
    assert!(ok.diagnostics.is_empty(), "{:?}", ok.diagnostics);
    // 1 kΩ: 4,7 mA, por encima de los 3 mA del bus, aunque el nivel bajo es válido
    let (c1k, _) = strong(1000.0);
    assert!(acked(&c1k));
    let d = c1k.diagnostics.iter().find(|d| d.kind == DiagKind::I2cSink).expect("sumidero");
    assert!(d.cause.contains("mA") && d.component.starts_with("bus I2C"));
    assert!(!kinds(&c1k).contains(&DiagKind::I2cVol));
    // 220 Ω: el nivel bajo queda por encima de los 0,4 V del bus
    let (c220, _) = strong(220.0);
    let vol = c220.diagnostics.iter().find(|d| d.kind == DiagKind::I2cVol).expect("VOL");
    assert!(vol.cause.contains("UM10204"), "{}", vol.cause);
    // 47 Ω: el nivel bajo supera VIL: el chip no consigue bajar la línea y el pin se sobrecarga
    let (c47, _) = strong(47.0);
    assert!(!acked(&c47));
    assert!(kinds(&c47).contains(&DiagKind::I2cStuckHigh));
    assert!(c47.diagnostics.iter().any(|d| d.kind == DiagKind::Stress(StressKind::PinSink) && d.component.starts_with("PIC RC")), "{:?}", c47.diagnostics);
}

#[test]
fn sda_shorted_to_ground_blocks_the_bus() {
    let ch = chip();
    let mut bu = standard(&ch, 4700.0);
    bu.b.add(r("SHORT", bu.sda, GND, 0.05));
    let (c, t) = finish(bu);
    assert!(!acked(&c), "t = {t:?}");
    let d = c.diagnostics.iter().find(|d| d.kind == DiagKind::I2cNoHigh).expect("la línea no sube");
    assert_eq!((d.component.as_str(), d.net.as_deref()), ("bus I2C SDA", Some("SDA")));
    assert!(line(&c, 0).v_up < 0.05);
}

#[test]
fn scl_shorted_to_vdd_is_a_contention_when_the_chip_tries_to_send_a_zero() {
    let ch = chip();
    let mut bu = standard(&ch, 4700.0);
    bu.b.add(r("SHORT", bu.scl, bu.vdd, 0.05));
    let (c, _) = finish(bu);
    assert!(!acked(&c));
    let d = c.diagnostics.iter().find(|d| d.kind == DiagKind::I2cStuckHigh).expect("no baja");
    assert_eq!((d.component.as_str(), d.net.as_deref()), ("bus I2C SCL", Some("SCL")));
    // el transistor del chip pelea con el cortocircuito: unos 80 mA contra el máximo del pin
    let p = c.diagnostics.iter().find(|d| d.kind == DiagKind::Stress(StressKind::PinSink)).expect("sobrecorriente");
    assert_eq!(p.component, "PIC RC3");
}

fn powered_off_module(ch: &Chip, protection: bool) -> (CircuitSim, Option<u64>) {
    let mut bu = standard(ch, 4700.0);
    let m = bu.b.net("M2_VDD");
    bu.b.add(Part::Supply { name: "MOD2".into(), net: m, volts: 0.0, ohms: 1.0e6, ramp: None }).add(r("M2_LOAD", m, GND, 2000.0));
    if protection {
        bu.b.add(Part::Led { name: "D_M2_SDA".into(), anode: bu.sda, cathode: m, vf: 0.7, if_a: 1e-3, max_a: 20e-3 });
        bu.b.add(Part::Led { name: "D_M2_SCL".into(), anode: bu.scl, cathode: m, vf: 0.7, if_a: 1e-3, max_a: 20e-3 });
    }
    finish(bu)
}

#[test]
fn a_module_that_is_off_is_powered_backwards_through_its_protection_diodes() {
    let ch = chip();
    let (c, _) = powered_off_module(&ch, true);
    let d = c.diagnostics.iter().find(|d| d.kind == DiagKind::ReversePower).expect("alimentación inversa");
    assert_eq!((d.component.as_str(), d.net.as_deref()), ("MOD2", Some("M2_VDD")));
    let v = c.net_volts("M2_VDD").unwrap();
    assert!((1.5..3.0).contains(&v), "el módulo apagado se alimenta a {v} V");
    // y arrastra el bus: SDA ya no sube a VIH
    assert!(line(&c, 0).v_up < 3.5, "{}", line(&c, 0).v_up);
    assert!(kinds(&c).contains(&DiagKind::I2cNoHigh));
    assert!(!acked(&c));
    // sin diodos de protección el módulo no recibe nada ni molesta
    let (clean, _) = powered_off_module(&ch, false);
    assert!(!kinds(&clean).contains(&DiagKind::ReversePower));
    assert!(clean.net_volts("M2_VDD").unwrap() < 0.05);
    assert!(acked(&clean));
}

#[test]
fn a_3v3_pullup_cannot_be_read_by_a_5v_chip_and_5v_pullups_exceed_a_3v3_devices_maximum() {
    let ch = chip();
    // los pull-ups a 3,3 V: 3,3 V < 0,7·5 V = 3,5 V
    let mut bu = bus(&ch);
    let v33 = bu.b.net("V33");
    bu.b.add(Part::Supply { name: "REG33".into(), net: v33, volts: 3.3, ohms: 0.5, ramp: None }).add(r("RP_SDA", bu.sda, v33, 4700.0)).add(r("RP_SCL", bu.scl, v33, 4700.0));
    let (c, _) = finish(bu);
    assert!(!acked(&c));
    assert!(c.diagnostics.iter().any(|d| d.kind == DiagKind::I2cNoHigh && d.cause.contains("VIH")), "{:?}", c.diagnostics);
    // los pull-ups a 5 V con un dispositivo de 3,3 V cuyos diodos de protección van a su alimentación: el bus funciona (4 V ≥ 3,5 V) pero supera VDD + 0,3 V
    let mut bu = standard(&ch, 4700.0);
    let v33 = bu.b.net("V33");
    bu.b.add(Part::Supply { name: "REG33".into(), net: v33, volts: 3.3, ohms: 0.5, ramp: None });
    for (n, net) in [("SDA", bu.sda), ("SCL", bu.scl)] {
        bu.b.add(Part::Led { name: format!("D_U2_{n}"), anode: net, cathode: v33, vf: 0.7, if_a: 1e-3, max_a: 20e-3 });
        bu.b.add(Part::RailLimit { name: format!("U2 {n}"), net, rail: v33, margin: 0.3 });
    }
    let (c, _) = finish(bu);
    let d = c.diagnostics.iter().find(|d| d.kind == DiagKind::AbsMax).expect("máximo absoluto");
    assert!(d.component.starts_with("U2"), "{}", d.component);
    assert!(acked(&c), "con el diodo la línea queda a 4 V y el chip aún la lee");
}

#[test]
fn a_pullup_that_is_strong_but_still_lets_the_transistor_reach_a_valid_low_works_with_a_vol_warning() {
    // 5 V · rol / (R + rol) < VIL: el nivel bajo es válido aunque incumple el VOL de 0,4 V
    let ch = chip();
    let (c, _) = finish(standard(&ch, 170.0));
    assert!(acked(&c), "{:?}", c.diagnostics);
    assert!(kinds(&c).contains(&DiagKind::I2cVol) && !kinds(&c).contains(&DiagKind::I2cStuckHigh), "{:?}", kinds(&c));
}

#[test]
fn a_resistor_to_ground_is_not_a_pullup() {
    let ch = chip();
    let mut bu = bus(&ch);
    bu.b.add(r("R_SCL", bu.scl, bu.vdd, 4700.0)).add(r("R_DOWN", bu.sda, GND, 10_000.0));
    let (c, _) = finish(bu);
    let m: Vec<_> = c.diagnostics.iter().filter(|d| d.kind == DiagKind::MissingPullup).collect();
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].net.as_deref(), Some("SDA"));
    assert!(c.i2c_pullups.unwrap().ohms[0].is_none() && c.i2c_pullups.unwrap().ohms[1].is_some());
}

// ---------------------------------------------------------------------------------------- parámetros eléctricos por dispositivo (M3l)

fn elec(r_ol: f64, v_ih: f64, v_il: f64) -> DevElec {
    DevElec {
        r_ol: Param::documented(r_ol, "prueba: datasheet del dispositivo"),
        v_ih: Param::documented(v_ih, "prueba: datasheet del dispositivo"),
        v_il: Param::documented(v_il, "prueba: datasheet del dispositivo"),
        t_hd_dat_min_s: None,
    }
}

/// El bus de las pruebas con el dispositivo de prueba declarado con sus propios parámetros (sin el genérico de `bus`).
fn bus_with<'a>(ch: &'a Chip, ohms: f64, e: DevElec) -> Bus<'a> {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let (vdd, sda, scl) = (b.net("VDD"), b.net("SDA"), b.net("SCL"));
    b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.2, ramp: None });
    b.pic_power(vdd, 0.003, 1.0e6).pic_pin("RC4", sda).unwrap().pic_pin("RC3", scl).unwrap().i2c_bus(sda, scl);
    b.i2c_device_with("EEPROM", AckAll { prev: (true, true), clocks: 0, active: false, low: false }, e);
    b.add(r("RP_SDA", sda, vdd, ohms)).add(r("RP_SCL", scl, vdd, ohms));
    Bus { b, vdd, sda, scl }
}

#[test]
fn a_device_with_a_weak_output_transistor_works_by_luck_and_is_still_flagged() {
    let ch = chip();
    // 60 Ω contra 1 kΩ: 0,28 V, un cero limpio
    let good = run(bus_with(&ch, 1000.0, elec(60.0, 3.5, 1.5)));
    assert!(acked(&good), "{:?}", good.diagnostics);
    // 1,5 kΩ contra 1 kΩ: el ACK solo baja SDA a 3 V, entre VIL y VIH del chip: es una zona indeterminada y el chip conserva el nivel anterior (el último bit enviado era 0), así que
    // el ACK **llega** y la transferencia termina bien, pero el montaje es incorrecto y los diagnósticos tienen que seguir ahí
    let weak = run(bus_with(&ch, 1000.0, elec(1500.0, 3.5, 1.5)));
    assert!(acked(&weak), "la comunicación funciona por la zona indeterminada");
    let d = weak.diagnostics.iter().find(|d| d.kind == DiagKind::I2cDeviceLevel).expect("el dispositivo no baja a su propio VIL");
    assert!(d.cause.contains("3.00 V"), "{}", d.cause);
    assert!(kinds(&weak).contains(&DiagKind::I2cStuckHigh), "{:?}", weak.diagnostics);
}

#[test]
fn a_device_with_its_own_vih_never_reads_a_one_the_chip_reads_fine() {
    let ch = chip();
    // el bus sube a 4 V (pull-up a un riel de 4 V): el chip (VIH = 3,5 V) lo lee, un dispositivo con VIH = 4,5 V no
    let mk = |v_ih: f64| {
        let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
        let (vdd, sda, scl, rail) = (b.net("VDD"), b.net("SDA"), b.net("SCL"), b.net("RAIL4"));
        b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.2, ramp: None }).add(Part::Supply { name: "V4".into(), net: rail, volts: 4.0, ohms: 0.2, ramp: None });
        b.pic_power(vdd, 0.003, 1.0e6).pic_pin("RC4", sda).unwrap().pic_pin("RC3", scl).unwrap().i2c_bus(sda, scl);
        b.i2c_device_with("EEPROM", AckAll { prev: (true, true), clocks: 0, active: false, low: false }, elec(60.0, v_ih, 1.5));
        b.add(r("RP_SDA", sda, rail, 2200.0)).add(r("RP_SCL", scl, rail, 2200.0));
        Bus { b, vdd, sda, scl }
    };
    let fine = run(mk(3.0));
    assert!(acked(&fine) && fine.diagnostics.is_empty(), "{:?}", fine.diagnostics);
    let blind = run(mk(4.5));
    assert!(!acked(&blind), "el dispositivo no ve ni un Start");
    let d = blind.diagnostics.iter().find(|d| d.kind == DiagKind::I2cDeviceLevel).expect("diagnóstico del dispositivo");
    assert_eq!(d.component, "I2C EEPROM");
    assert!(d.cause.contains("Documented"), "la procedencia del parámetro va en el aviso: {}", d.cause);
    assert!(!kinds(&blind).contains(&DiagKind::I2cNoHigh), "el chip sí lo ve");
}

#[test]
fn the_sda_hold_time_is_configurable_and_a_device_that_needs_more_is_flagged_even_if_the_transfer_works() {
    let ch = chip();
    let mut e = elec(60.0, 3.5, 1.5);
    e.t_hd_dat_min_s = Some(Param::documented(300e-9, "prueba: tHD;DAT del dispositivo"));
    let short = run(bus_with(&ch, 4700.0, e));
    assert!(acked(&short), "con 100 ns la transferencia termina bien");
    let d = short.diagnostics.iter().find(|d| d.kind == DiagKind::I2cHoldTime).expect("la retención de 100 ns no llega a los 300 ns");
    assert!(d.cause.contains("Estimated") || d.cause.contains("100 ns"), "{}", d.cause);
    let mut long = bus_with(&ch, 4700.0, e);
    long.b.i2c_data_hold(400_000, Confidence::Measured);
    let long = run(long);
    assert!(acked(&long));
    assert!(!kinds(&long).contains(&DiagKind::I2cHoldTime), "{:?}", long.diagnostics);
}

#[test]
fn what_the_chip_sinks_on_an_i2c_line_is_heat_in_its_output_transistor() {
    // la corriente que el chip hunde en SDA o SCL se disipa dentro de él (corriente por la tensión de la línea, M3q); sin ninguna salida más en marcha, ese es todo el calor
    // que hay además del del núcleo (3 mA · VDD)
    let ch = chip();
    let mut bu = standard(&ch, 2_200.0);
    bu.b.pic_thermal("PDIP40");
    bu.b.program(words(&program()));
    let mut c = bu.b.build().unwrap();
    let mut most: f64 = 0.0;
    let mut most_vss: f64 = 0.0;
    while c.sys.cpu.time.ps() < 20 * MS && !done(&c) {
        c.step();
        let d = c.chip_heat_w() - c.vdd_volts * 0.003;
        most = most.max(d);
        // lo que el chip hunde en las líneas sale por VSS: la corriente de VSS es el núcleo más la de cada línea baja
        let (_, vss) = c.supply_amps();
        most_vss = most_vss.max(vss - 0.003);
    }
    // el chip baja la línea con su transistor (r) contra el pull-up de 2,2 kΩ: VOL = 5·r/(2200 + r) y se disipan VOL²/r
    let r = c.pin_driver_ohms(false, 5.0);
    let vol = 5.0 * r / (2_200.0 + r);
    // con SDA y SCL en bajo a la vez salen por VSS 2·VOL/r (la corriente del transistor del chip, no la de todo el bus)
    near_abs(most_vss, 2.0 * vol / r, 0.1);
    // en la trama hay un tramo con SDA y SCL en bajo a la vez: el doble
    assert!((most - 2.0 * vol * vol / r).abs() < 0.1 * 2.0 * vol * vol / r, "{most} W contra {} W", 2.0 * vol * vol / r);
}

fn near_abs(got: f64, want: f64, tol: f64) {
    assert!((got - want).abs() <= want * tol, "{got} A contra {want} A");
}

/// Un dispositivo que, tras un Start, retiene SCL en bajo cuando el maestro ya la bajó tras el Start (estira el reloj): con el maestro también bajándola, los dos transistores conducen a la vez.
struct HoldScl {
    prev: (bool, bool),
    armed: bool,
    hold: bool,
}

impl I2cDevice for HoldScl {
    fn on_bus(&mut self, _t: SimTime, sda: bool, scl: bool) -> Drive {
        let (ps, pc) = self.prev;
        self.prev = (sda, scl);
        if pc && scl && ps && !sda {
            self.armed = true;
        } else if self.armed && pc && !scl {
            // el maestro ya bajó SCL tras el Start: el dispositivo la retiene también
            self.hold = true;
        }
        Drive { sda_low: false, scl_low: self.hold }
    }
}

#[test]
fn with_two_transistors_pulling_the_same_line_the_chip_carries_only_its_own_share() {
    let ch = chip();
    let mut bu = standard(&ch, 2_200.0);
    bu.b.i2c_device(HoldScl { prev: (true, true), armed: false, hold: false });
    bu.b.pic_thermal("PDIP40");
    bu.b.program(words(&program()));
    let mut c = bu.b.build().unwrap();
    // se busca el instante en que el chip y el dispositivo bajan SCL a la vez
    // (la red se resuelve antes de que el chip viva el ciclo: se toma una medida cuando el estado es el mismo en dos pasos seguidos)
    let mut seen = None;
    let mut before = None;
    while c.sys.cpu.time.ps() < 3 * MS && seen.is_none() {
        c.step();
        let now = (c.sys.lines.i2c.pulled_by(0), c.sys.lines.i2c.pulled_by(1));
        if before == Some(now) && now.1 == (true, true) {
            seen = Some((c.supply_amps().1, c.chip_heat_w() - c.vdd_volts * 0.003, now.0));
        }
        before = Some(now);
    }
    let (vss, heat, sda_pulled) = seen.expect("los dos transistores conducen a la vez en algún momento");
    let e = c.i2c_elec.expect("el bus tiene su modelo eléctrico");
    let (r_mcu, r_dev) = (e[1].r_low_mcu, e[1].r_low_dev);
    let r_par = r_mcu * r_dev / (r_mcu + r_dev);
    let v_scl = 5.0 * r_par / (2_200.0 + r_par);
    // SDA la baja solo el chip (el Start) y SCL el chip y el dispositivo
    assert_eq!(sda_pulled, (true, false));
    let v_sda = 5.0 * r_mcu / (2_200.0 + r_mcu);
    // lo que sale por VSS por el chip es VOL/R_mcu (la parte del dispositivo no pasa por el chip), no la corriente total de la línea
    let chip_amps = (v_sda + v_scl) / r_mcu;
    let total = v_scl / r_par;
    assert!(total > 1.2 * v_scl / r_mcu, "el caso de dos transistores distingue la parte del chip de la total");
    assert!((vss - 0.003 - chip_amps).abs() < 0.05 * chip_amps, "{} A contra {chip_amps} A (total {total} A)", vss - 0.003);
    // y el calor del chip es VOL²/R_mcu
    let want = (v_sda * v_sda + v_scl * v_scl) / r_mcu;
    assert!((heat - want).abs() < 0.05 * want, "{heat} W contra {want} W");
}

fn faulty_bus(ch: &Chip, pin: &str, fault: PinFault) -> CircuitSim {
    let mut bu = standard(ch, 2_200.0);
    bu.b.sim_mode(SimMode::FaultInjection);
    bu.b.program(words(&program()));
    let mut c = bu.b.build().unwrap();
    c.inject_pin_fault(pin, fault).unwrap();
    c
}

#[test]
fn an_open_driver_on_sda_leaves_the_chip_unable_to_pull_the_line_down() {
    let ch = chip();
    let mut healthy = standard(&ch, 2_200.0);
    healthy.b.program(words(&program()));
    let mut h = healthy.b.build().unwrap();
    h.run_until(20 * MS);
    assert!(acked(&h) && h.sys.lines.i2c.sda_hist.iter().any(|e| !e.1), "el chip sano baja SDA");
    let mut c = faulty_bus(&ch, "RC4", PinFault::DriverOpen);
    c.run_until(20 * MS);
    assert!(!acked(&c));
    assert!(c.sys.lines.i2c.sda_hist.iter().all(|e| e.1), "SDA nunca baja: {:?}", c.sys.lines.i2c.sda_hist);
    assert_eq!(c.health("PIC RC4"), Health::DamagedOpen);
    assert_eq!(c.health("PIC RC3"), Health::Normal);
    // SDA no baja y no calienta; SCL, sana, sí: solo su transistor disipa (VOL²/r de una línea)
    let r = c.pin_driver_ohms(false, 5.0);
    let vol = 5.0 * r / (2_200.0 + r);
    let heat = c.chip_heat_w() - c.vdd_volts * 0.003;
    assert!(heat < 1.1 * vol * vol / r, "{heat} W: solo una línea");
}

#[test]
fn a_degraded_driver_on_scl_changes_the_low_level_and_the_current_the_chip_carries() {
    let ch = chip();
    let r_nom = {
        let b = standard(&ch, 2_200.0);
        let mut b = b;
        b.b.program(words(&program()));
        b.b.build().unwrap().pin_driver_ohms(false, 5.0)
    };
    let sink_peak = |fault: Option<PinFault>| {
        let mut bu = standard(&ch, 2_200.0);
        bu.b.sim_mode(SimMode::FaultInjection);
        bu.b.program(words(&program()));
        let mut c = bu.b.build().unwrap();
        if let Some(f) = fault {
            c.inject_pin_fault("RC3", f).unwrap();
        }
        let mut most: f64 = 0.0;
        let mut heat: f64 = 0.0;
        while c.sys.cpu.time.ps() < 20 * MS && !done(&c) {
            c.step();
            most = most.max(c.supply_amps().1 - 0.003);
            heat = heat.max(c.chip_heat_w() - c.vdd_volts * 0.003);
        }
        let e = c.i2c_elec.unwrap();
        (most, heat, e[0].r_low_mcu, e[1].r_low_mcu)
    };
    let (i0, h0, sda0, scl0) = sink_peak(None);
    let (i1, h1, sda1, scl1) = sink_peak(Some(PinFault::DriverDegraded { factor: 3.0 }));
    near_abs2(sda0, r_nom, 1e-3, "SDA sana");
    near_abs2(scl0, r_nom, 1e-3, "SCL sana");
    near_abs2(sda1, r_nom, 1e-3, "SDA no cambia");
    near_abs2(scl1, 3.0 * r_nom, 1e-3, "SCL con ×3");
    // con las dos líneas en bajo: sana 2·VOL/r; con SCL ×3: VOL_sda/r + VOL_scl/(3r), con VOL = 5·R/(2200 + R)
    let vol = |r: f64| 5.0 * r / (2_200.0 + r);
    near_abs2(i0, 2.0 * vol(r_nom) / r_nom, 0.1, "corriente sana");
    near_abs2(i1, vol(r_nom) / r_nom + vol(3.0 * r_nom) / (3.0 * r_nom), 0.1, "corriente con SCL degradada");
    near_abs2(h0, 2.0 * vol(r_nom).powi(2) / r_nom, 0.1, "calor sano");
    near_abs2(h1, vol(r_nom).powi(2) / r_nom + vol(3.0 * r_nom).powi(2) / (3.0 * r_nom), 0.1, "calor con SCL degradada");
    assert!(vol(3.0 * r_nom) > 2.5 * vol(r_nom), "VOL sube con la resistencia");
}

fn near_abs2(got: f64, want: f64, tol: f64, what: &str) {
    assert!((got - want).abs() <= want.abs() * tol, "{what}: {got} contra {want}");
}

#[test]
fn a_driver_that_fails_while_the_chip_holds_the_line_releases_it_at_once() {
    let ch = chip();
    let mut bu = standard(&ch, 2_200.0);
    bu.b.sim_mode(SimMode::FaultInjection);
    bu.b.program(words(&program()));
    let mut c = bu.b.build().unwrap();
    while !(c.sys.lines.i2c.pulled_by(0).0 && c.sys.cpu.time.ps() > 10 * US) && c.sys.cpu.time.ps() < 5 * MS {
        c.step();
    }
    assert!(c.sys.lines.i2c.pulled_by(0).0, "el chip llegó a bajar SDA");
    c.inject_pin_fault("RC4", PinFault::DriverOpen).unwrap();
    c.step();
    c.step();
    assert!(!c.sys.lines.i2c.pulled_by(0).0, "el transistor averiado ya no la sujeta");
}
