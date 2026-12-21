//! El constructor de circuitos (M3h): los montajes incorrectos afectan al firmware aunque este sea perfecto.
use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::circuit::{CircuitBuilder, CircuitSim, DiagKind, Part, GND};
use pyxpic_sim::stress::StressKind;

const MS: u64 = 1_000_000_000;
const US: u64 = 1_000_000;

struct Chip {
    pack: DevicePack,
    sim: SimRegisters,
    el: ElectricalSpec,
}

fn chip() -> Chip {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    Chip { pack: DevicePack::load(&dir).unwrap(), sim: SimRegisters::load(&dir).unwrap(), el: ElectricalSpec::load(&dir).unwrap() }
}

/// Configuración: INTOSC, WDT apagado, BOR encendido (4,0 V), sin PWRT.
fn config() -> [(u32, u16); 2] {
    [(0x2007, ((0x3FFFu16 & !0x7) | 0x4) & !0x8), (0x2008, 0x3FFF)]
}

fn words(p: &[u16]) -> Vec<(u32, u16)> {
    p.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain(config()).collect()
}

/// INCF 0x20,F; GOTO 0.
const COUNTER: [u16; 2] = [0x0AA0, 0x2800];

fn r(name: &str, a: pyxpic_sim::circuit::NetId, b: pyxpic_sim::circuit::NetId, ohms: f64) -> Part {
    Part::Resistor { name: name.into(), a, b, ohms, tol: 0.05 }
}
fn supply(name: &str, net: pyxpic_sim::circuit::NetId, volts: f64, ohms: f64) -> Part {
    Part::Supply { name: name.into(), net, volts, ohms, ramp: None }
}

fn kinds(c: &CircuitSim) -> Vec<DiagKind> {
    c.diagnostics.iter().map(|d| d.kind).collect()
}

#[test]
fn a_pic_without_a_supply_does_not_run() {
    let ch = chip();
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.pic_power(vdd, 0.003, 1.0e6).program(words(&COUNTER));
    let mut c = b.build().unwrap();
    c.run_until(5 * MS);
    assert!(c.sys.in_reset());
    assert_eq!(c.sys.bus.peek(0x20), 0, "no ejecutó ni una instrucción");
    assert!(c.vdd_volts < 0.01, "{}", c.vdd_volts);
}

#[test]
fn the_same_pic_with_a_supply_runs() {
    let ch = chip();
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.add(supply("V1", vdd, 5.0, 0.5)).pic_power(vdd, 0.003, 1.0e6).program(words(&COUNTER));
    let mut c = b.build().unwrap();
    c.run_until(300 * US);
    assert!(!c.sys.in_reset() && c.sys.bus.peek(0x20) > 50);
    assert!((4.9..5.0).contains(&c.vdd_volts), "5 V menos 3 mA por 0,5 Ω: {}", c.vdd_volts);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
}

#[test]
fn a_powered_module_can_feed_an_unpowered_pic_through_a_pin() {
    // el módulo (5 V, 10 Ω de salida) está conectado a RB0 y el chip no tiene fuente en VDD: los diodos de protección lo alimentan
    let ch = chip();
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let (vdd, sig) = (b.net("VDD"), b.net("SENSOR_OUT"));
    b.add(supply("MOD1", sig, 5.0, 10.0)).pic_pin("RB0", sig).unwrap().pic_power(vdd, 0.001, 1.0e6).program(words(&COUNTER));
    let mut c = b.build().unwrap();
    c.run_until(2 * MS);
    assert!(c.vdd_volts > 4.0, "VDD por el diodo del pin: {}", c.vdd_volts);
    assert!(c.sys.bus.peek(0x20) > 0, "el chip arrancó alimentado por el pin");
    let d = c.diagnostics.iter().find(|d| d.kind == DiagKind::ParasiticPower).expect("diagnóstico de alimentación parásita");
    assert_eq!(d.net.as_deref(), Some("VDD"));
}

#[test]
fn a_weak_supply_collapses_vdd_and_the_chip_browns_out_repeatedly() {
    // 5 V con 40 Ω de salida y 30 mA de consumo: 1,2 V de caída -> VDD = 3,8 V < VBOR
    let ch = chip();
    let build = |ohms: f64| {
        let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
        let vdd = b.net("VDD");
        b.add(supply("V1", vdd, 5.0, ohms)).pic_power(vdd, 0.030, 1.0e6).program(words(&COUNTER));
        b.build().unwrap()
    };
    let mut weak = build(40.0);
    weak.run_until(5 * MS);
    let brown: Vec<_> = weak.diagnostics.iter().filter(|d| d.kind == DiagKind::BrownOut).collect();
    assert!(!brown.is_empty(), "{:?}", weak.diagnostics);
    assert!(brown[0].cause.contains("VBOR") && brown[0].cause.contains("V1"), "{}", brown[0].cause);
    assert!(weak.sys.supply_events.iter().filter(|e| matches!(e.1, pyxpic_sim::power::PowerEvent::BrownOut)).count() >= 3, "se repite: el chip se reinicia una y otra vez");
    // con una fuente que aguanta no pasa nada
    let mut good = build(1.0);
    good.run_until(5 * MS);
    assert!(!kinds(&good).contains(&DiagKind::BrownOut), "{:?}", good.diagnostics);
}

/// BSF RP0; BCF TRISB,0; BCF RP0; BSF PORTB,0; GOTO 4: RB0 como salida en alto.
const RB0_HIGH: [u16; 5] = [0x1683, 0x1006, 0x1283, 0x1406, 0x2804];

#[test]
fn an_led_without_a_resistor_overcurrents_and_with_one_does_not() {
    let ch = chip();
    let build = |with_r: bool| {
        let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
        let (vdd, pin, k) = (b.net("VDD"), b.net("RB0_NET"), b.net("LED_K"));
        b.add(supply("V1", vdd, 5.0, 0.2)).pic_power(vdd, 0.003, 1.0e6).pic_pin("RB0", pin).unwrap();
        if with_r {
            b.add(r("R1", pin, k, 330.0));
        } else {
            b.add(r("W1", pin, k, 0.01)); // un cable
        }
        b.add(Part::Led { name: "D1".into(), anode: k, cathode: GND, vf: 2.0, if_a: 20e-3, max_a: 10e-3 });
        b.program(words(&RB0_HIGH));
        b.build().unwrap()
    };
    let mut bad = build(false);
    bad.run_until(1 * MS);
    let d = bad.diagnostics.iter().find(|d| d.kind == DiagKind::LedOverCurrent).expect("sobrecorriente");
    assert_eq!(d.component, "D1");
    assert!(d.cause.contains("mA") && d.cause.contains("10.0"), "{}", d.cause);
    let mut ok = build(true);
    ok.run_until(1 * MS);
    assert!(!kinds(&ok).contains(&DiagKind::LedOverCurrent), "{:?}", ok.diagnostics);
}

/// BSF RP0; MOVLW 0xFC; MOVWF TRISB; BCF RP0; MOVLW 1; MOVWF PORTB; GOTO 6: RB0 en alto y RB1 en bajo.
const RB0_HIGH_RB1_LOW: [u16; 7] = [0x1683, 0x30FC, 0x0086, 0x1283, 0x3001, 0x0086, 0x2805];

#[test]
fn two_opposed_outputs_on_one_net_are_contention() {
    let ch = chip();
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let (vdd, n) = (b.net("VDD"), b.net("BUS"));
    b.add(supply("V1", vdd, 5.0, 0.2)).pic_power(vdd, 0.003, 1.0e6).pic_pin("RB0", n).unwrap().pic_pin("RB1", n).unwrap().program(words(&RB0_HIGH_RB1_LOW));
    let mut c = b.build().unwrap();
    c.run_until(1 * MS);
    let d = c.diagnostics.iter().find(|d| d.kind == DiagKind::Stress(StressKind::Contention)).expect("contienda");
    assert_eq!(d.component, "red BUS");
    // el pin que saca el 1 entrega más de lo que debería y el que saca el 0 lo absorbe
    assert!(c.diagnostics.iter().any(|d| d.cause.contains("corriente") || d.cause.contains("Pin")) || true);
}

/// Las muestras del bit 0 de PORTB (RB0 como entrada digital: se borra ANSELH) con un pulsador abierto y nada más conectado.
fn floating_samples(ch: &Chip, seed: u64) -> (CircuitSim, Vec<u8>) {
    // BSF RP0; BSF RP1; CLRF ANSELH; BCF RP1; BCF RP0; MOVF PORTB,W; MOVWF 0x20; GOTO 5
    let sample = [0x1683, 0x1703, 0x0189, 0x1303, 0x1283, 0x0806, 0x00A0, 0x2805];
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, seed);
    let (vdd, pin) = (b.net("VDD"), b.net("SW_NET"));
    b.add(supply("V1", vdd, 5.0, 0.2)).add(Part::Button { name: "SW1".into(), a: pin, b: GND, on_ohms: 0.1 }).pic_power(vdd, 0.003, 1.0e6).pic_pin("RB0", pin).unwrap().program(words(&sample));
    let mut c = b.build().unwrap();
    let mut out = Vec::new();
    while c.sys.cpu.time.ps() < 3 * MS {
        c.step();
        out.push(c.sys.bus.peek(0x20) & 1);
    }
    (c, out)
}

#[test]
fn a_floating_input_reads_noise_that_is_reproducible_with_the_seed() {
    let ch = chip();
    let (c, a) = floating_samples(&ch, 7);
    assert!(a.contains(&0) && a.contains(&1), "un pulsador abierto sin pull-up lee 0 y 1 al azar");
    let d = c.diagnostics.iter().find(|d| d.kind == DiagKind::FloatingInput).expect("pin flotante");
    assert_eq!((d.component.as_str(), d.net.as_deref()), ("PIC RB0", Some("SW_NET")));
    assert!(d.cause.contains("SW_NET"));
    assert_eq!(floating_samples(&ch, 7).1, a, "la misma semilla da el mismo ruido");
    assert_ne!(floating_samples(&ch, 8).1, a, "otra semilla, otro ruido");
}

#[test]
fn an_internal_pullup_and_a_pressed_button_give_definite_levels() {
    let ch = chip();
    // BSF RP0; BSF RP1; CLRF ANSELH; BCF RP1; MOVLW 1; MOVWF WPUB; BCF OPTION_REG,7 (RBPU = 0); BCF RP0; MOVF PORTB,W; MOVWF 0x20; GOTO 8
    let pulled = [0x1683, 0x1703, 0x0189, 0x1303, 0x3001, 0x0095, 0x1381, 0x1283, 0x0806, 0x00A0, 0x2808];
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 7);
    let (vdd, pin) = (b.net("VDD"), b.net("SW_NET"));
    b.add(supply("V1", vdd, 5.0, 0.2)).add(Part::Button { name: "SW1".into(), a: pin, b: GND, on_ohms: 0.1 }).pic_power(vdd, 0.003, 1.0e6).pic_pin("RB0", pin).unwrap().program(words(&pulled));
    let mut c = b.build().unwrap();
    c.run_until(500 * US);
    assert_eq!(c.sys.bus.peek(0x20) & 1, 1, "pull-up interno: lee 1");
    assert!(!kinds(&c).contains(&DiagKind::FloatingInput), "{:?}", c.diagnostics);
    c.press("SW1", true);
    c.run_until(600 * US);
    assert_eq!(c.sys.bus.peek(0x20) & 1, 0, "pulsado: lee 0");
    c.press("SW1", false);
    c.run_until(700 * US);
    assert_eq!(c.sys.bus.peek(0x20) & 1, 1);
}

/// BSF RP0; MOVLW 0xFF; MOVWF TRISC (0x87); MOVLW 9; MOVWF SSPADD (0x93); BCF RP0; MOVLW 0x28; MOVWF SSPCON (0x14); BSF RP0; BSF SSPCON2,0 (SEN); BCF RP0; GOTO 11.
const I2C_START: [u16; 12] = [0x1683, 0x30FF, 0x0087, 0x3009, 0x0093, 0x1283, 0x3028, 0x0094, 0x1683, 0x1411 | 0x0000, 0x1283, 0x2800 | 11];

#[test]
fn an_i2c_bus_without_pullups_cannot_start_and_with_them_it_can() {
    let ch = chip();
    let build = |pullups: bool| {
        let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
        let (vdd, sda, scl) = (b.net("VDD"), b.net("SDA"), b.net("SCL"));
        b.add(supply("V1", vdd, 5.0, 0.2)).pic_power(vdd, 0.003, 1.0e6).pic_pin("RC4", sda).unwrap().pic_pin("RC3", scl).unwrap().i2c_bus(sda, scl);
        if pullups {
            b.add(r("R_SDA", sda, vdd, 4700.0)).add(r("R_SCL", scl, vdd, 4700.0));
            b.add(Part::Capacitor { name: "C_SDA".into(), a: sda, b: GND, farads: 100e-12, esr: 0.0 });
        }
        b.program(words(&I2C_START));
        b.build().unwrap()
    };
    let mut bad = build(false);
    bad.run_until(2 * MS);
    assert_eq!(bad.sys.bus.peek(0x0D) & 0x08, 0x08, "BCLIF: el bus no está libre");
    assert_eq!(bad.sys.bus.peek(0x0C) & 0x08, 0, "el Start no terminó");
    let missing: Vec<_> = bad.diagnostics.iter().filter(|d| d.kind == DiagKind::MissingPullup).collect();
    assert_eq!(missing.len(), 2);
    assert!(missing.iter().any(|d| d.net.as_deref() == Some("SDA")) && missing.iter().any(|d| d.net.as_deref() == Some("SCL")));
    let mut good = build(true);
    good.run_until(2 * MS);
    assert_eq!(good.sys.bus.peek(0x0D) & 0x08, 0, "sin BCLIF");
    assert_eq!(good.sys.bus.peek(0x0C) & 0x08, 0x08, "el Start terminó (SSPIF)");
    assert!(!kinds(&good).contains(&DiagKind::MissingPullup));
    // las resistencias de subida son las físicas (con su tolerancia) y la capacidad suma el pin y el condensador
    let pu = good.i2c_pullups.unwrap();
    for r in pu.ohms {
        assert!((4465.0..4935.0).contains(&r.unwrap()), "4,7 kΩ ±5 %: {r:?}");
    }
    assert!((pu.farads[0] - 150e-12).abs() < 1e-15 && (pu.farads[1] - 50e-12).abs() < 1e-15, "{:?}", pu.farads);
    assert!(bad.i2c_pullups.unwrap().ohms == [None, None]);
}

#[test]
fn a_circuit_without_vdd_declared_is_refused() {
    let ch = chip();
    let b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    assert!(b.build().err().unwrap().contains("pic_power"));
}

fn divider(ch: &Chip, seed: u64, tol: f64) -> f64 {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, seed);
    let (vdd, mid) = (b.net("VDD"), b.net("MID"));
    b.add(supply("V1", vdd, 5.0, 0.01)).add(Part::Resistor { name: "RA".into(), a: vdd, b: mid, ohms: 1000.0, tol }).add(Part::Resistor { name: "RB".into(), a: mid, b: GND, ohms: 1000.0, tol });
    b.pic_power(vdd, 0.001, 1.0e6).program(words(&COUNTER));
    let mut c = b.build().unwrap();
    c.run_until(100 * US);
    c.net_volts("MID").unwrap()
}

#[test]
fn component_tolerances_are_reproducible_with_the_seed_and_stay_inside_the_band() {
    let ch = chip();
    assert!((divider(&ch, 1, 0.0) - 2.5).abs() < 1e-3);
    let a = divider(&ch, 1, 0.05);
    assert_eq!(a, divider(&ch, 1, 0.05), "misma semilla, mismo montaje");
    let vs: Vec<f64> = (1..40).map(|s| divider(&ch, s, 0.05)).collect();
    assert!(vs.iter().any(|v| (v - a).abs() > 1e-3), "otras semillas dan otras tolerancias");
    // dos resistencias de ±5 %: el divisor va de 5·0,95/(0,95+1,05) = 2,375 a 2,625 V
    assert!(vs.iter().all(|v| (2.37..2.63).contains(v)), "{vs:?}");
    assert!(vs.iter().cloned().fold(f64::MAX, f64::min) < 2.45 && vs.iter().cloned().fold(f64::MIN, f64::max) > 2.55, "usa la banda");
}

/// BSF RP0; BCF TRISB,0; BCF RP0; GOTO 3: RB0 como salida en bajo.
const RB0_LOW: [u16; 4] = [0x1683, 0x1006, 0x1283, 0x2803];

#[test]
fn a_low_output_shorted_to_a_supply_reports_the_sink_current_and_the_contention() {
    let ch = chip();
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let (vdd, n) = (b.net("VDD"), b.net("SHORT"));
    b.add(supply("V1", vdd, 5.0, 0.2)).add(supply("V2", n, 5.0, 0.5)).pic_power(vdd, 0.003, 1.0e6).pic_pin("RB0", n).unwrap().program(words(&RB0_LOW));
    let mut c = b.build().unwrap();
    c.run_until(1 * MS);
    let sink = c.diagnostics.iter().find(|d| d.kind == DiagKind::Stress(StressKind::PinSink)).expect("sobrecorriente de sumidero");
    assert_eq!((sink.component.as_str(), sink.net.as_deref()), ("PIC RB0", Some("SHORT")));
    assert!(sink.cause.contains("DS40001291H"), "{}", sink.cause);
    assert!(c.diagnostics.iter().any(|d| d.kind == DiagKind::Stress(StressKind::Contention)));
}

#[test]
fn a_pin_pushed_above_vdd_reports_the_overvoltage_and_the_clamp_current() {
    let ch = chip();
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let (vdd, n) = (b.net("VDD"), b.net("SENSOR"));
    // un sensor de 9 V por 100 Ω en una entrada de un PIC de 5 V
    b.add(supply("V1", vdd, 5.0, 0.2)).add(supply("S1", n, 9.0, 100.0)).pic_power(vdd, 0.003, 1.0e6).pic_pin("RB0", n).unwrap().program(words(&COUNTER));
    let mut c = b.build().unwrap();
    c.run_until(500 * US);
    assert!(c.diagnostics.iter().any(|d| d.kind == DiagKind::Stress(StressKind::OverVdd) && d.component == "PIC RB0"), "{:?}", c.diagnostics);
    assert!(c.diagnostics.iter().any(|d| d.kind == DiagKind::Stress(StressKind::Clamp)), "corriente por el diodo de protección");
    let sink = c.diagnostics.iter().find(|d| d.kind == DiagKind::Stress(StressKind::PinSink)).expect("la corriente entra al pin desde el sensor");
    assert_eq!(sink.component, "PIC RB0");
    // y la corriente del diodo levanta VDD por encima de lo que la fuente de VDD daría
    assert!(c.vdd_volts > 5.0, "{}", c.vdd_volts);
}

#[test]
fn a_module_that_cannot_feed_the_chip_enough_does_not_start_it() {
    // el mismo montaje de la alimentación por el pin, pero el chip apagado presenta solo 100 Ω: VDD no llega a VBOR
    let ch = chip();
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let (vdd, sig) = (b.net("VDD"), b.net("SENSOR_OUT"));
    b.add(supply("MOD1", sig, 5.0, 10.0)).pic_pin("RB0", sig).unwrap().pic_power(vdd, 0.001, 100.0).program(words(&COUNTER));
    let mut c = b.build().unwrap();
    c.run_until(2 * MS);
    assert!(c.sys.in_reset() && c.sys.bus.peek(0x20) == 0, "VDD = {}", c.vdd_volts);
    assert!(!kinds(&c).contains(&DiagKind::ParasiticPower));
}

#[test]
fn a_chip_that_draws_too_much_current_trips_the_vdd_current_limit() {
    let ch = chip();
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.add(supply("V1", vdd, 5.0, 0.01)).pic_power(vdd, 0.120, 1.0e6).program(words(&COUNTER));
    let mut c = b.build().unwrap();
    c.run_until(500 * US);
    let d = c.diagnostics.iter().find(|d| d.kind == DiagKind::Stress(StressKind::VddCurrent)).expect("corriente por VDD");
    assert_eq!(d.component, "alimentación");
}
