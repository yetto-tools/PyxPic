//! M3i: desacoplo, transitorios de alimentación, descarga de condensadores, lectura física de los pines y flancos RC. El reinicio nunca se programa: sale de las tensiones calculadas.
use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::circuit::{CircuitBuilder, CircuitSim, DiagKind, NetId, Part, GND};
use pyxpic_sim::lines::{Drive, I2cDevice};
use pyxpic_sim::power::PowerEvent;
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
    // INTOSC, WDT apagado, BOR encendido (4,0 V)
    p.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x3FD4), (0x2008, 0x3FFF)]).collect()
}

/// INCF 0x20,F; GOTO 0.
const COUNTER: [u16; 2] = [0x0AA0, 0x2800];

fn at(us: u64) -> SimTime {
    SimTime::ZERO.plus_ps(us * US)
}

fn supply(name: &str, net: NetId, volts: f64, ohms: f64) -> Part {
    Part::Supply { name: name.into(), net, volts, ohms, ramp: None }
}

fn cap(name: &str, a: NetId, farads: f64) -> Part {
    Part::Capacitor { name: name.into(), a, b: GND, farads, esr: 0.0 }
}

fn cap_esr(name: &str, a: NetId, farads: f64, esr: f64) -> Part {
    Part::Capacitor { name: name.into(), a, b: GND, farads, esr }
}

fn resets(c: &CircuitSim) -> usize {
    c.sys.supply_events.iter().filter(|e| matches!(e.1, PowerEvent::BrownOut | PowerEvent::Lost)).count()
}

/// La fuente de 300 Ω (un regulador de baja corriente o un cable largo) con el chip a 0,5 mA y un pico de `amps` durante `us` microsegundos a los 1000 µs.
fn spike(ch: &Chip, decoupling: f64, amps: f64, us: u64) -> (CircuitSim, f64) {
    spike_esr(ch, decoupling, 0.0, amps, us)
}

fn spike_esr(ch: &Chip, decoupling: f64, esr: f64, amps: f64, us: u64) -> (CircuitSim, f64) {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.add(supply("V1", vdd, 5.0, 300.0)).add(Part::Load { name: "MOTOR".into(), net: vdd, steps: vec![(at(1000), amps), (at(1000 + us), 0.0)] });
    if decoupling > 0.0 {
        b.add(cap_esr("C1", vdd, decoupling, esr));
    }
    b.pic_power(vdd, 0.0005, 1.0e6).program(words(&COUNTER));
    let mut c = b.build().unwrap();
    let mut vmin = 9.0f64;
    while c.sys.cpu.time.ps() < 3000 * US {
        c.step();
        if c.sys.cpu.time.ps() > 900 * US {
            vmin = vmin.min(c.vdd_volts);
        }
    }
    (c, vmin)
}

#[test]
fn a_100nf_decoupling_capacitor_rides_through_a_current_spike_that_resets_the_chip_without_it() {
    let ch = chip();
    let (bare, v_bare) = spike(&ch, 0.0, 0.015, 20);
    let (dec, v_dec) = spike(&ch, 100e-9, 0.015, 20);
    assert!(v_bare < 1.6, "sin condensador VDD se hunde a {v_bare}");
    assert!(v_bare > -0.01, "una carga y un chip que se apagan no hunden VDD por debajo de masa: {v_bare}");
    assert!(resets(&bare) >= 1 && bare.diagnostics.iter().any(|d| d.kind == DiagKind::PowerLost), "el chip se reinicia: {:?}", bare.diagnostics);
    // con 100 nF el pico (15 mA·20 µs = 300 nC) baja VDD unos 2,5 V como mucho, y por debajo de VBOR menos de TBOR (100 µs)
    assert!(v_dec > 1.8 && v_dec < 4.0, "con condensador baja pero se sostiene: {v_dec}");
    assert_eq!(resets(&dec), 0, "{:?}", dec.diagnostics);
    assert!(dec.sys.bus.peek(0x20) > 0);
}

#[test]
fn without_decoupling_a_gentle_load_does_not_reset_the_chip() {
    // la falta de condensador no reinicia nada por sí sola: hace falta que el circuito lo provoque
    let ch = chip();
    let (c, v) = spike(&ch, 0.0, 0.0005, 30);
    assert!(v > 3.9, "{v}");
    assert_eq!(resets(&c), 0, "{:?}", c.diagnostics);
}

#[test]
fn a_longer_spike_resets_the_chip_even_with_decoupling() {
    // 400 µs de pico: el condensador no puede sostener 100 µs por debajo de VBOR
    let ch = chip();
    let (c, _) = spike(&ch, 100e-9, 0.015, 400);
    assert!(resets(&c) >= 1, "{:?}", c.diagnostics);
    assert!(c.diagnostics.iter().any(|d| d.kind == DiagKind::BrownOut || d.kind == DiagKind::PowerLost));
}

#[test]
fn a_capacitor_discharges_through_the_resistance_around_it_when_the_supply_is_disconnected() {
    let ch = chip();
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let (src, vdd) = (b.net("SRC"), b.net("VDD"));
    // 10 µF y una resistencia de 1 kΩ a masa: τ = 10 ms (con el chip apagado)
    b.add(supply("V1", src, 5.0, 0.5)).add(Part::Button { name: "SW1".into(), a: src, b: vdd, on_ohms: 0.05 }).add(cap("C1", vdd, 10e-6));
    b.add(Part::Resistor { name: "BLEED".into(), a: vdd, b: GND, ohms: 1000.0, tol: 0.0 });
    b.pic_power(vdd, 0.0005, 1.0e9).program(words(&COUNTER));
    let mut c = b.build().unwrap();
    c.press("SW1", true);
    c.run_until(20 * MS);
    assert!(c.vdd_volts > 4.7, "{}", c.vdd_volts);
    assert!(!c.sys.in_reset() && c.sys.bus.peek(0x20) > 0);
    c.press("SW1", false);
    let t0 = c.sys.cpu.time.ps();
    // el chip se apaga en cuanto VDD baja de VBOR; desde ahí la caída es la del RC de 10 ms
    c.run_until(t0 + 12 * MS);
    let v1 = c.vdd_volts;
    c.run_until(t0 + 22 * MS);
    let v2 = c.vdd_volts;
    assert!(c.sys.in_reset(), "el chip cayó");
    assert!(resets(&c) >= 1, "se avisa del brown-out");
    let tau = 1000.0 * 10e-6;
    let ratio = v2 / v1;
    let expected = (-10e-3f64 / tau).exp();
    assert!((ratio - expected).abs() < 0.03, "caída exponencial con τ = 10 ms: {ratio} contra {expected}");
    c.run_until(t0 + 100 * MS);
    assert!(c.vdd_volts < 0.02, "{}", c.vdd_volts);
}

#[test]
fn a_larger_bulk_capacitor_keeps_the_chip_alive_longer_after_losing_the_supply() {
    let ch = chip();
    let run = |farads: f64| {
        let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
        let (src, vdd) = (b.net("SRC"), b.net("VDD"));
        b.add(supply("V1", src, 5.0, 0.5)).add(Part::Button { name: "SW1".into(), a: src, b: vdd, on_ohms: 0.05 }).add(cap("C1", vdd, farads));
        b.pic_power(vdd, 0.003, 1.0e9).program(words(&COUNTER));
        let mut c = b.build().unwrap();
        c.press("SW1", true);
        c.run_until(5 * MS);
        c.press("SW1", false);
        let t0 = c.sys.cpu.time.ps();
        while !c.sys.in_reset() && c.sys.cpu.time.ps() < t0 + 100 * MS {
            c.step();
        }
        (c.sys.cpu.time.ps() - t0) as f64 / 1e9
    };
    // la caída de 1 V (de 5 a 4 V) a 3 mA: C·ΔV/I
    let (small, big) = (run(1e-6), run(10e-6));
    // más los 100 µs (TBOR) que el brown-out tarda en confirmarse
    assert!((small - 0.43).abs() < 0.06, "1 µF: {small} ms");
    assert!((big - 3.43).abs() < 0.3, "10 µF: {big} ms");
}

/// BSF RP0; BSF RP1; CLRF ANSELH; BCF RP1; MOVLW 0xFC; MOVWF TRISB; BCF RP0; BSF PORTB,0; (8) MOVF PORTB,W; MOVWF 0x22; BTFSS 0x21,0; GOTO 8; BSF PORTB,1;
/// (13) MOVF PORTB,W; MOVWF 0x23; GOTO 13.
const LOADED_OUTPUT: [u16; 16] = [0x1683, 0x1703, 0x0189, 0x1303, 0x30FC, 0x0086, 0x1283, 0x1406, 0x0806, 0x00A2, 0x1C21, 0x2808, 0x1486, 0x0806, 0x00A3, 0x280D];

fn loaded_output(ch: &Chip, load_ohms: f64) -> CircuitSim {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let (vdd, pin) = (b.net("VDD"), b.net("LOAD_NET"));
    b.add(supply("V1", vdd, 5.0, 0.2)).add(Part::Resistor { name: "RLOAD".into(), a: pin, b: GND, ohms: load_ohms, tol: 0.0 });
    b.pic_power(vdd, 0.003, 1.0e6).pic_pin("RB0", pin).unwrap().program(words(&LOADED_OUTPUT));
    b.build().unwrap()
}

#[test]
fn an_overloaded_output_reads_low_although_the_latch_is_high() {
    let ch = chip();
    // 10 Ω: el pin (≈ 60 Ω de salida en alto) no sube de 0,9 V: PORTB<0> lee 0
    let mut heavy = loaded_output(&ch, 10.0);
    heavy.run_until(300 * US);
    assert_eq!(heavy.sys.bus.peek(0x22) & 1, 0, "lee la tensión del pin y no el latch");
    assert!(heavy.net_volts("LOAD_NET").unwrap() < 1.0);
    assert!(heavy.diagnostics.iter().any(|d| d.component == "PIC RB0"), "{:?}", heavy.diagnostics);
    let mut light = loaded_output(&ch, 100_000.0);
    light.run_until(300 * US);
    assert_eq!(light.sys.bus.peek(0x22) & 1, 1);
    assert!(light.diagnostics.is_empty(), "{:?}", light.diagnostics);
}

#[test]
fn a_read_modify_write_on_another_pin_copies_the_overloaded_level_into_the_latch() {
    // BSF PORTB,1 lee PORTB entero (RB0 aparece como 0 por la carga), escribe el latch con ese 0 y deja RB0 apagada aunque el firmware la había puesto
    let ch = chip();
    let mut c = loaded_output(&ch, 10.0);
    c.run_until(200 * US);
    c.sys.bus.poke(0x21, 1); // el firmware sale del bucle y ejecuta BSF PORTB,1
    c.run_until(300 * US);
    // quita la carga: RB0 debería volver a 1 si el latch siguiera valiendo 1
    let mut free = loaded_output(&ch, 100_000.0);
    free.run_until(200 * US);
    free.sys.bus.poke(0x21, 1);
    free.run_until(300 * US);
    assert_eq!(free.sys.bus.peek(0x23) & 3, 3, "sin carga el BSF no pierde RB0");
    assert_eq!(c.sys.bus.peek(0x23) & 3, 2, "RB1 sí se puso y RB0 leyó 0");
    // el latch de RB0 se perdió: se ve en el nivel que saca el chip, que es bajo
    assert_eq!(c.sys.lines.pin_out[8].last().and_then(|e| e.1), Some(false), "el latch de RB0 quedó en 0");
    assert_eq!(free.sys.lines.pin_out[8].last().and_then(|e| e.1), Some(true));
}

/// BSF RP0; BSF RP1; CLRF ANSELH; BCF RP1; MOVLW 0xFE; MOVWF TRISB; BCF RP0; BSF PORTB,0; (8) INCF 0x21,F; BTFSS PORTB,1; GOTO 8; GOTO 11.
const EDGE: [u16; 12] = [0x1683, 0x1703, 0x0189, 0x1303, 0x30FE, 0x0086, 0x1283, 0x1406, 0x0AA1, 0x1C86, 0x2808, 0x2800 | 11];

fn edge(ch: &Chip, farads: f64) -> u8 {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let (vdd, a, n) = (b.net("VDD"), b.net("A"), b.net("N"));
    b.add(supply("V1", vdd, 5.0, 0.2)).add(Part::Resistor { name: "R1".into(), a, b: n, ohms: 10_000.0, tol: 0.0 });
    if farads > 0.0 {
        b.add(cap("C1", n, farads));
    }
    b.pic_power(vdd, 0.003, 1.0e6).pic_pin("RB0", a).unwrap().pic_pin("RB1", n).unwrap().program(words(&EDGE));
    let mut c = b.build().unwrap();
    c.run_until(2 * MS);
    c.sys.bus.peek(0x21)
}

#[test]
fn a_capacitor_on_a_pin_delays_the_edge_the_firmware_sees() {
    let ch = chip();
    let fast = edge(&ch, 0.0);
    let slow = edge(&ch, 10e-9);
    let slower = edge(&ch, 30e-9);
    assert!(fast <= 2, "sin condensador el flanco llega enseguida: {fast} vueltas");
    // 10 kΩ·10 nF = 100 µs; el nivel alto TTL (0,25·VDD + 0,8 = 2,05 V) se cruza a 0,53·τ ≈ 53 µs = unas 18 vueltas de 3 µs
    assert!((11..=24).contains(&slow), "{slow} vueltas con 10 nF");
    assert!(((slower as f64) / (slow as f64) - 3.0).abs() < 0.4, "3 veces la capacidad, 3 veces el retraso: {slow} y {slower}");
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

/// Start; envía 0xA0; guarda ACKSTAT (SSPCON2<6>) en 0x20, PIR2 (BCLIF) en 0x21 y marca 0x22 = 1 al terminar.
fn i2c_address_program() -> Vec<u16> {
    let wait = |here: u16| [0x1C00 | 3 << 7 | 0x0C, 0x2800 | here, 0x1000 | 3 << 7 | 0x0C];
    let mut p = vec![0x1683, 0x30FF, 0x0087, 0x3009, 0x0093, 0x1283, 0x3028, 0x0094, 0x1683, 0x1411, 0x1283];
    p.extend(wait(p.len() as u16)); // Start
    p.extend([0x30A0, 0x0093]); // MOVLW 0xA0; MOVWF SSPBUF
    p.extend(wait(p.len() as u16));
    p.extend([0x1683, 0x0811, 0x1283, 0x3940, 0x00A0]); // ACKSTAT -> 0x20
    p.push(0x0000 | 0x0D | 0x0800); // MOVF PIR2,W
    p.extend([0x00A1, 0x3001, 0x00A2]); // MOVWF 0x21; MOVLW 1; MOVWF 0x22 (terminó)
    let h = p.len() as u16;
    p.push(0x2800 | h);
    p
}

fn i2c_with(ch: &Chip, farads: f64) -> CircuitSim {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let (vdd, sda, scl) = (b.net("VDD"), b.net("SDA"), b.net("SCL"));
    b.add(supply("V1", vdd, 5.0, 0.2)).pic_power(vdd, 0.003, 1.0e6).pic_pin("RC4", sda).unwrap().pic_pin("RC3", scl).unwrap().i2c_bus(sda, scl);
    b.add(Part::Resistor { name: "R_SDA".into(), a: sda, b: vdd, ohms: 4700.0, tol: 0.0 }).add(Part::Resistor { name: "R_SCL".into(), a: scl, b: vdd, ohms: 4700.0, tol: 0.0 });
    b.add(cap("C_SDA", sda, farads));
    b.i2c_device(AckAll { prev: (true, true), clocks: 0, active: false, low: false });
    b.program(words(&i2c_address_program()));
    let mut c = b.build().unwrap();
    c.run_until(20 * MS);
    c
}

#[test]
fn an_excessive_capacitive_load_on_sda_breaks_the_i2c_transfer() {
    let ch = chip();
    let done = |c: &CircuitSim| c.sys.bus.peek(0x22) == 1;
    let ok = i2c_with(&ch, 100e-12);
    assert!(done(&ok) && ok.sys.bus.peek(0x20) == 0, "con 100 pF el dispositivo contesta ACK");
    assert_eq!(ok.sys.bus.peek(0x21) & 8, 0, "sin colisión");
    // 4,7 kΩ · 1 nF = 4,7 µs: SDA llega tarde al nivel alto y el maestro ya no ve el ACK
    let slow = i2c_with(&ch, 1e-9);
    assert!(done(&slow) && slow.sys.bus.peek(0x20) == 0x40, "NACK por el flanco lento");
    // 4,7 kΩ · 47 nF = 220 µs: la transferencia ni termina (el firmware espera para siempre a SSPIF)
    let bad = i2c_with(&ch, 47e-9);
    assert!(!done(&bad), "el bus se cuelga");
}

/// El mínimo de VDD en los primeros microsegundos del pico (cuando el ESR todavía pesa: la corriente sale del condensador a través de él).
fn early_dip(ch: &Chip, esr: f64) -> f64 {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.add(supply("V1", vdd, 5.0, 300.0)).add(Part::Load { name: "M".into(), net: vdd, steps: vec![(at(1000), 0.015), (at(1020), 0.0)] }).add(cap_esr("C1", vdd, 100e-9, esr));
    b.pic_power(vdd, 0.0005, 1.0e6).program(words(&COUNTER));
    let mut c = b.build().unwrap();
    let mut vmin = 9.0f64;
    while c.sys.cpu.time.ps() < 1005 * US {
        c.step();
        if c.sys.cpu.time.ps() > 1000 * US {
            vmin = vmin.min(c.vdd_volts);
        }
    }
    vmin
}

#[test]
fn the_capacitor_esr_lets_the_spike_through() {
    // la caída de ESR · corriente (50 Ω · unos 15 mA) se suma a la del condensador en los primeros microsegundos
    let ch = chip();
    let (ideal, esr) = (early_dip(&ch, 0.0), early_dip(&ch, 50.0));
    assert!(ideal - esr > 0.25 && ideal - esr < 1.0, "{ideal} contra {esr}");
    assert!(esr > 0.0);
}

#[test]
fn a_capacitor_between_two_nets_couples_a_step_and_decays_with_its_rc() {
    // 1 µF en serie desde una fuente de 5 V a una red con 1 kΩ a masa: al empezar la red salta a 5 V y decae con τ = 1 ms
    let ch = chip();
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let (vdd, a, mid) = (b.net("VDD"), b.net("A"), b.net("MID"));
    b.add(supply("V1", vdd, 5.0, 0.2)).add(supply("V2", a, 5.0, 0.0001));
    b.add(Part::Capacitor { name: "C1".into(), a, b: mid, farads: 1e-6, esr: 0.0 }).add(Part::Resistor { name: "R1".into(), a: mid, b: GND, ohms: 1000.0, tol: 0.0 });
    b.pic_power(vdd, 0.001, 1.0e6).program(words(&COUNTER));
    let mut c = b.build().unwrap();
    c.run_until(10 * US);
    assert!(c.net_volts("MID").unwrap() > 4.5, "{:?}", c.net_volts("MID"));
    c.run_until(1000 * US);
    let v = c.net_volts("MID").unwrap();
    assert!((v - 5.0 * (-1.0f64).exp()).abs() < 0.1, "5·e⁻¹ = 1,84 V: {v}");
    c.run_until(5 * MS);
    assert!(c.net_volts("MID").unwrap() < 0.1);
}

#[test]
fn a_load_that_outweighs_the_supply_pulls_vdd_to_ground_but_not_below() {
    // 30 mA por 300 Ω de fuente: sin límite saldrían -4 V; una carga real deja de consumir cuando su red se hunde
    let ch = chip();
    let (c, v) = spike(&ch, 0.0, 0.030, 200);
    assert!((0.0..0.8).contains(&v), "{v}");
    assert!(c.diagnostics.iter().all(|d| d.kind != DiagKind::Stress(pyxpic_sim::stress::StressKind::UnderVss) || d.cause.len() > 0));
}

#[test]
fn a_constant_current_load_below_one_volt_behaves_as_a_resistor() {
    // 17 mA por 300 Ω darían -0,1 V; como resistencia de 1 V / 17 mA = 58,8 Ω frente a los 300 Ω de la fuente: 5 · 58,8 / 358,8 = 0,82 V
    let ch = chip();
    let (_, v) = spike(&ch, 0.0, 0.017, 200);
    assert!((v - 0.82).abs() < 0.04, "{v}");
}
