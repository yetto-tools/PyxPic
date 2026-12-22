//! M3r: salud de los componentes, averías persistentes, exposición con historial, reglas con fuente y fallas en cascada. El simulador no inventa tiempos de destrucción: la
//! consecuencia es *posible* salvo que el usuario aporte una regla con su fuente o provoque la avería.
use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::bus::{Fill, ResetKind};
use pyxpic_sim::circuit::{CircuitBuilder, CircuitSim, DiagKind, NetId, Part, GND};
use pyxpic_sim::consumption::Case;
use pyxpic_sim::damage::*;
use pyxpic_sim::stress::StressKind;
use pyxpic_sim::time::SimTime;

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

/// CONFIG1: EC, sin WDT, BOR apagado.
fn words(p: &[u16]) -> Vec<(u32, u16)> {
    p.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x3CD3), (0x2008, 0x3FFF)]).collect()
}

/// PORTB como salida y todo en alto, y un bucle.
const PORTB_HIGH: [u16; 8] = [0x1683, 0x0186, 0x1283, 0x30FF, 0x0086, 0x2806, 0x2806, 0x2806];

fn at(us: u64) -> SimTime {
    SimTime::from_ns(us as f64 * 1000.0)
}

fn near(got: f64, want: f64, tol: f64, what: &str) {
    assert!((got - want).abs() <= want.abs() * tol, "{what}: {got} contra {want}");
}

struct Rig<'a> {
    b: CircuitBuilder<'a>,
    vdd: NetId,
    rb0: NetId,
}

/// RB0 (salida en alto) en la red `RB0N`, VDD con una fuente de `supply_ohms`.
fn rig<'a>(ch: &'a Chip, mode: SimMode, supply_ohms: f64) -> Rig<'a> {
    rig_ramp(ch, mode, supply_ohms, None)
}

fn rig_ramp<'a>(ch: &'a Chip, mode: SimMode, supply_ohms: f64, ramp: Option<Vec<(SimTime, f64)>>) -> Rig<'a> {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let (vdd, rb0) = (b.net("VDD"), b.net("RB0N"));
    b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: supply_ohms, ramp });
    b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).sim_mode(mode).pic_pin("RB0", rb0).unwrap().program(words(&PORTB_HIGH));
    Rig { b, vdd, rb0 }
}

fn go(r: Rig) -> CircuitSim {
    let mut c = r.b.build().unwrap();
    c.sys.set_clock_hz(4_000_000);
    c
}

fn pin_v(c: &CircuitSim) -> f64 {
    c.net_volts("RB0N").unwrap()
}

fn kinds(c: &CircuitSim) -> Vec<DiagKind> {
    c.diagnostics.iter().map(|d| d.kind).collect()
}

#[test]
fn a_momentary_short_is_recorded_with_its_history_and_does_not_damage_anything() {
    let ch = chip();
    for mode in [SimMode::Preventive, SimMode::Physical] {
        let mut r = rig(&ch, mode, 0.01);
        let n = r.rb0;
        r.b.add(Part::Button { name: "SHORT".into(), a: n, b: GND, on_ohms: 0.1 });
        let mut c = go(r);
        c.run_until(100 * US);
        assert_eq!(c.health("PIC RB0"), Health::Normal);
        c.press("SHORT", true);
        c.run_until(300 * US);
        assert_eq!(c.health("PIC RB0"), Health::Overloaded, "mientras dura");
        c.press("SHORT", false);
        c.run_until(500 * US);
        // pasó: el pin vuelve a funcionar y no queda ninguna avería
        assert_eq!(c.health("PIC RB0"), Health::Normal);
        assert!(c.damage_log().is_empty(), "{:?}", c.damage_log());
        near(pin_v(&c), 5.0, 0.01, "el pin vuelve a alto");
        let e = c.exposures().iter().find(|e| e.component == "PIC RB0" && e.kind == ExposureKind::Stress(StressKind::PinSource)).expect("exposición del pin");
        assert!(!e.open);
        near(e.duration_s, 200e-6, 0.05, "duración");
        // 5 V sobre el driver de ~180 Ω: ≈ 28 mA
        assert!(e.peak_amps > 0.025 && e.peak_amps < 0.04, "{}", e.peak_amps);
        assert!(e.peak_watts > 0.1);
        assert!(e.cause.contains("DS40001291H"), "{}", e.cause);
        assert!(!e.history.is_empty() && e.history.windows(2).all(|w| w[0].at <= w[1].at));
        assert!(e.history.iter().all(|s| s.amps > 0.025 && s.volts < 0.5));
        assert_eq!(e.validation, Validation::PossibleConsequence);
    }
}

#[test]
fn a_prolonged_overload_accumulates_exposure_and_is_reported_as_a_possible_consequence() {
    let ch = chip();
    let mut r = rig(&ch, SimMode::Preventive, 0.01);
    let n = r.rb0;
    r.b.add(Part::Button { name: "SHORT".into(), a: n, b: GND, on_ohms: 0.1 });
    let mut c = go(r);
    for k in 0..3u64 {
        c.run_until((100 + k * 300) * US);
        c.press("SHORT", true);
        c.run_until((200 + k * 300) * US);
        c.press("SHORT", false);
    }
    c.run_until(1_100 * US);
    let kind = ExposureKind::Stress(StressKind::PinSource);
    near(c.exposure_seconds("PIC RB0", kind), 300e-6, 0.05, "tres episodios de 100 µs");
    assert_eq!(c.exposures().iter().filter(|e| e.kind == kind).count(), 3);
    let report = c.risk_report();
    let line = report.iter().find(|l| l.starts_with("PIC RB0")).expect("riesgo del pin");
    assert!(line.contains("3 episodio") && line.contains("consecuencia posible, no una predicción validada"), "{line}");
    // no se inventa un daño: el pin sigue funcionando
    assert!(c.damage_log().is_empty());
    assert_eq!(c.health("PIC RB0"), Health::Normal);
    // y el modo preventivo no deja provocar averías
    assert!(c.inject_pin_fault("RB0", PinFault::DriverOpen).is_err());
    assert!(c.inject_core_fault(CoreFault::Leak { ohms: 1e3 }).is_err());
}

#[test]
fn a_failed_gpio_ignores_what_the_firmware_writes_and_the_failure_survives_reset_and_power_cycles() {
    let ch = chip();
    // el pin maneja 10 kΩ a masa: sano llega a ≈ 4,9 V
    let mk = |ramp: Option<Vec<(SimTime, f64)>>| {
        let mut r = rig_ramp(&ch, SimMode::FaultInjection, 0.01, ramp);
        let n = r.rb0;
        r.b.add(Part::Resistor { name: "R".into(), a: n, b: GND, ohms: 10_000.0, tol: 0.0 });
        go(r)
    };
    let mut healthy = mk(None);
    healthy.run_until(200 * US);
    near(pin_v(&healthy), 4.9, 0.03, "sano");
    let mut c = mk(None);
    c.run_until(100 * US);
    c.inject_pin_fault("RB0", PinFault::DriverOpen).unwrap();
    c.run_until(300 * US);
    // el firmware escribió un 1 (el latch lo dice) y el pin no responde
    assert_eq!(c.sys.bus.peek(0x06) & 1, 1);
    assert!(pin_v(&c) < 0.1, "{}", pin_v(&c));
    assert_eq!(c.health("PIC RB0"), Health::DamagedOpen);
    assert_eq!(c.health("PIC RB1"), Health::Normal);
    assert!(kinds(&c).contains(&DiagKind::ComponentDamaged));
    // un reset del chip no la arregla (el firmware vuelve a escribir y el pin sigue sin responder)
    c.sys.reset(ResetKind::Mclr, Fill::Zero);
    c.run_until(600 * US);
    assert_eq!(c.sys.bus.peek(0x06) & 1, 1);
    assert!(pin_v(&c) < 0.1);
    assert_eq!(c.health("PIC RB0"), Health::DamagedOpen);
    // y un corte y una reconexión de la alimentación tampoco
    let mut p = mk(Some(vec![(at(0), 5.0), (at(700), 5.0), (at(710), 0.0), (at(1_200), 0.0), (at(1_210), 5.0)]));
    p.run_until(100 * US);
    p.inject_pin_fault("RB0", PinFault::DriverOpen).unwrap();
    p.run_until(650 * US);
    assert!(p.vdd_volts > 4.9);
    p.run_until(1_000 * US);
    assert!(p.vdd_volts < 0.5, "sin alimentación");
    p.run_until(1_900 * US);
    assert!(p.vdd_volts > 4.9, "reconectada");
    assert!(pin_v(&p) < 0.1, "el daño físico persiste: {}", pin_v(&p));
    assert_eq!(p.health("PIC RB0"), Health::DamagedOpen);
}

#[test]
fn every_failure_mode_changes_the_network_in_its_own_way() {
    let ch = chip();
    let run = |fault: Option<PinFault>, ohms: f64| {
        let mut r = rig(&ch, SimMode::FaultInjection, 0.01);
        let n = r.rb0;
        r.b.add(Part::Resistor { name: "R".into(), a: n, b: GND, ohms, tol: 0.0 });
        let mut c = go(r);
        c.run_until(50 * US);
        if let Some(f) = fault {
            c.inject_pin_fault("RB0", f).unwrap();
        }
        c.run_until(300 * US);
        (pin_v(&c), c.health("PIC RB0"))
    };
    let (ok, h) = run(None, 1_000.0);
    assert_eq!(h, Health::Normal);
    // driver con la resistencia ×10: 5 V · 1000/(1000 + 10·r)
    let r = chip_driver(&ch);
    let (v, h) = run(Some(PinFault::DriverHighResistance { factor: 10.0 }), 1_000.0);
    near(v, 5.0 * 1000.0 / (1000.0 + 10.0 * r), 0.03, "resistencia elevada");
    assert!(v < 0.5 * ok);
    assert_eq!(h, Health::DamagedPartial);
    let (v, h) = run(Some(PinFault::DriverDegraded { factor: 2.0 }), 1_000.0);
    near(v, 5.0 * 1000.0 / (1000.0 + 2.0 * r), 0.03, "degradado");
    assert_eq!(h, Health::Degraded);
    // cortocircuito del driver a masa con 20 Ω: el firmware pone un 1 y el pin queda abajo
    let (v, h) = run(Some(PinFault::DriverShort { to_vdd: false, ohms: 20.0 }), 1_000.0);
    assert!(v < 0.15 * ok, "{v}");
    assert_eq!(h, Health::DamagedShort);
    // fuga de 1 kΩ a masa: divide con el driver y la carga
    let (v, h) = run(Some(PinFault::Leak { to_vdd: false, ohms: 1_000.0 }), 1_000_000.0);
    near(v, 5.0 * 1000.0 / (1000.0 + r), 0.05, "fuga");
    assert_eq!(h, Health::DamagedPartial);
}

fn chip_driver(ch: &Chip) -> f64 {
    let r = rig(ch, SimMode::Preventive, 0.01);
    go(r).pin_driver_ohms(true, 5.0)
}

#[test]
fn a_failed_protection_diode_changes_how_a_pin_pushed_above_vdd_behaves() {
    let ch = chip();
    // un pin de entrada empujado por 7 V a través de 100 Ω; VDD firme
    let run = |fault: Option<PinFault>| {
        let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
        let (vdd, n) = (b.net("VDD"), b.net("RB0N"));
        b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.01, ramp: None }).add(Part::Supply { name: "V2".into(), net: n, volts: 7.0, ohms: 100.0, ramp: None });
        b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).sim_mode(SimMode::FaultInjection).pic_pin("RB0", n).unwrap().program(words(&[0x2800]));
        let mut c = b.build().unwrap();
        c.sys.set_clock_hz(4_000_000);
        c.run_until(50 * US);
        if let Some(f) = fault {
            c.inject_pin_fault("RB0", f).unwrap();
        }
        c.run_until(300 * US);
        (pin_v(&c), c.health("PIC RB0"))
    };
    let (v, _) = run(None);
    assert!(v > 5.5 && v < 6.2, "con el diodo: ≈ VDD + 0,7 V: {v}");
    let (v, h) = run(Some(PinFault::ClampOpen { high: true }));
    near(v, 7.0, 0.01, "sin diodo el pin sube a la fuente");
    assert_eq!(h, Health::DamagedOpen);
    let (v, h) = run(Some(PinFault::ClampShort { high: true, ohms: 10.0 }));
    assert!(v > 5.0 && v < 5.7, "diodo en cortocircuito: {v}");
    assert_eq!(h, Health::DamagedShort);
}

#[test]
fn an_internal_short_pulls_vdd_down_and_overheats_the_chip_by_itself() {
    let ch = chip();
    // una fuente de 5 Ω con un módulo de 1 kΩ en la misma red
    let mut r = rig(&ch, SimMode::FaultInjection, 5.0);
    let v = r.vdd;
    r.b.add(Part::Resistor { name: "MODULE".into(), a: v, b: GND, ohms: 1_000.0, tol: 0.0 });
    let mut c = go(r);
    c.run_until(200 * US);
    near(c.vdd_volts, 5.0, 0.03, "sano");
    c.inject_core_fault(CoreFault::Short { ohms: 5.0 }).unwrap();
    c.run_until(600 * US);
    // 5 V · 5/(5 + 5): la alimentación cae a 2,5 V y arrastra al módulo
    assert!(c.vdd_volts > 2.3 && c.vdd_volts < 2.7, "{}", c.vdd_volts);
    assert_eq!(c.health("PIC núcleo"), Health::DamagedShort);
    assert!(c.chip_heat_w() > 1.0, "el cortocircuito calienta el chip: {} W", c.chip_heat_w());
}

#[test]
fn a_stiff_supply_into_an_internal_short_exceeds_the_limits_and_heats_the_junction() {
    let ch = chip();
    // fuente de 0,1 Ω y cortocircuito de 1 Ω: ≈ 4,5 A y ≈ 20 W dentro del chip (capacidades pequeñas para verlo en el tiempo simulado)
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.1, ramp: None });
    b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).pic_thermal("PDIP40").thermal_capacities(1.0e-6, 1.0e-6).sim_mode(SimMode::FaultInjection).program(words(&[0x2800]));
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(4_000_000);
    c.run_until(50 * US);
    c.inject_core_fault(CoreFault::Short { ohms: 1.0 }).unwrap();
    c.run_until(2_000 * US);
    let k = kinds(&c);
    assert!(k.contains(&DiagKind::Stress(StressKind::VddCurrent)), "{:?}", c.diagnostics);
    assert!(k.contains(&DiagKind::JunctionOverTemp), "{:?}", c.diagnostics);
    assert!(c.junction_temp_c().unwrap() > 150.0);
    // la cadena queda registrada con su historial de tensión, corriente, potencia y temperatura
    let e = c.exposures().iter().find(|e| e.kind == ExposureKind::JunctionOverTemp).expect("exposición térmica");
    assert!(e.peak_watts > 10.0 && e.peak_junction_c.unwrap() > 150.0 && e.history.iter().all(|s| s.junction_c.is_some()));
    assert!(e.cause.contains("TH03"));
}

#[test]
fn replacing_the_chip_recovers_the_circuit_once_the_cause_is_fixed() {
    let ch = chip();
    let mut r = rig(&ch, SimMode::FaultInjection, 0.01);
    let n = r.rb0;
    r.b.add(Part::Resistor { name: "R".into(), a: n, b: GND, ohms: 10_000.0, tol: 0.0 });
    let mut c = go(r);
    c.run_until(100 * US);
    c.inject_pin_fault("RB0", PinFault::DriverOpen).unwrap();
    c.inject_core_fault(CoreFault::Leak { ohms: 100_000.0 }).unwrap();
    c.run_until(300 * US);
    assert!(pin_v(&c) < 0.1);
    assert_eq!((c.health("PIC RB0"), c.health("PIC núcleo")), (Health::DamagedOpen, Health::DamagedPartial));
    let logged = c.damage_log().len();
    c.replace_chip();
    c.run_until(600 * US);
    near(pin_v(&c), 4.9, 0.03, "el pin responde otra vez");
    assert_eq!((c.health("PIC RB0"), c.health("PIC núcleo")), (Health::Normal, Health::Normal));
    // el historial no se borra: la sustitución también queda anotada
    assert!(c.damage_log().len() > logged);
    assert!(c.damage_log().iter().any(|e| e.to == Health::Normal && e.what.contains("sustitución")));
    // y la exposición acumulada del chip viejo no cuenta para el nuevo
    assert_eq!(c.exposure_seconds("PIC RB0", ExposureKind::Stress(StressKind::PinSource)), 0.0);
}

fn rule(name: &str, exposure: ExposureKind, min_seconds: f64, effect: Effect, source: Source) -> Rule {
    Rule { name: name.into(), exposure, component: None, min_seconds, effect, source }
}

fn bench() -> Source {
    Source::Measurement { description: "banco de pruebas de la prueba (valor de ejemplo)".into() }
}

#[test]
fn a_rule_without_a_source_is_rejected_and_one_with_a_source_is_applied_only_in_physical_mode() {
    let ch = chip();
    let clamp = ExposureKind::Stress(StressKind::Clamp);
    let bad = rule("sin fuente", clamp, 0.0, Effect::Pin(PinFault::DriverOpen), Source::Measurement { description: "  ".into() });
    let mut r = rig(&ch, SimMode::Physical, 0.01);
    assert!(r.b.damage_rule(bad).is_err());
    let bad_page = rule("página 0", clamp, 0.0, Effect::Pin(PinFault::DriverOpen), Source::Datasheet { doc: "DS".into(), page: 0, note: "x".into() });
    assert!(r.b.damage_rule(bad_page).is_err());
    // una avería de pin para una exposición que no es de un pin no tiene a qué pin aplicarse
    let no_pin = rule("sin pin", ExposureKind::JunctionOverTemp, 0.0, Effect::Pin(PinFault::DriverOpen), bench());
    assert!(r.b.damage_rule(no_pin).is_err());
    // con fuente: un pin de entrada empujado a 9 V a través de 100 Ω pasa de 20 mA por el diodo; a los 100 µs el diodo queda en cortocircuito
    let build = |mode: SimMode| {
        let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
        let (vdd, n) = (b.net("VDD"), b.net("RB0N"));
        b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.01, ramp: None }).add(Part::Supply { name: "V2".into(), net: n, volts: 9.0, ohms: 100.0, ramp: None });
        b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).sim_mode(mode).pic_pin("RB0", n).unwrap().program(words(&[0x2800]));
        b.damage_rule(rule("diodo", clamp, 100e-6, Effect::Pin(PinFault::ClampShort { high: true, ohms: 5.0 }), bench())).unwrap();
        let mut c = b.build().unwrap();
        c.sys.set_clock_hz(4_000_000);
        c.run_until(1_000 * US);
        c
    };
    let phys = build(SimMode::Physical);
    assert_eq!(phys.health("PIC RB0"), Health::DamagedShort);
    let ev = &phys.damage_log()[0];
    assert_eq!(ev.validation, Validation::Backed(bench()));
    assert!(ev.cause.contains("Clamp") && ev.exposure.as_ref().is_some_and(|e| e.duration_s >= 100e-6), "{ev:?}");
    assert!(ev.at.ps() > 100 * US && ev.at.ps() < 400 * US, "{:?}", ev.at);
    for mode in [SimMode::Preventive, SimMode::FaultInjection] {
        let c = build(mode);
        assert!(c.damage_log().is_empty(), "{mode:?}");
        assert_eq!(c.health("PIC RB0"), Health::Overloaded);
    }
}

#[test]
fn a_cascade_appears_when_one_failure_changes_the_network_and_the_new_network_breaks_another_part() {
    let ch = chip();
    // 12 V a través de 50 Ω en un pin y VDD alimentada por 100 Ω: el diodo a VDD sube VDD por encima del máximo absoluto
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let (vdd, n) = (b.net("VDD"), b.net("RB0N"));
    b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 100.0, ramp: None }).add(Part::Supply { name: "V2".into(), net: n, volts: 12.0, ohms: 50.0, ramp: None });
    b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).sim_mode(SimMode::Physical).pic_pin("RB0", n).unwrap().program(words(&[0x2800]));
    b.damage_rule(rule("diodo", ExposureKind::Stress(StressKind::Clamp), 100e-6, Effect::Pin(PinFault::ClampShort { high: true, ohms: 5.0 }), bench())).unwrap();
    b.damage_rule(rule("núcleo", ExposureKind::Stress(StressKind::VddRange), 400e-6, Effect::Core(CoreFault::Leak { ohms: 100.0 }), bench())).unwrap();
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(4_000_000);
    c.run_until(2_000 * US);
    let log = c.damage_log();
    assert_eq!(log.len(), 2, "{log:?}");
    assert_eq!((log[0].component.as_str(), log[1].component.as_str()), ("PIC RB0", "PIC núcleo"));
    assert!(log[0].at < log[1].at);
    // la segunda avería nace de una condición que ya existía y que la primera empeoró: su causa original es de la alimentación
    assert!(log[1].cause.contains("VddRange"), "{}", log[1].cause);
    assert_eq!((c.health("PIC RB0"), c.health("PIC núcleo")), (Health::DamagedShort, Health::DamagedPartial));
    // la red resuelta de nuevo: VDD cae tras la fuga interna respecto a la que tenía con solo el diodo en cortocircuito
    let before = {
        let e = c.exposures().iter().find(|e| e.kind == ExposureKind::Stress(StressKind::VddRange)).unwrap();
        e.peak_volts
    };
    assert!(c.vdd_volts < before, "{} contra {before}", c.vdd_volts);
}

#[test]
fn a_long_exposure_keeps_a_bounded_history_that_covers_the_whole_episode() {
    let ch = chip();
    let mut r = rig(&ch, SimMode::Preventive, 0.01);
    let n = r.rb0;
    r.b.add(Part::Resistor { name: "SHORT".into(), a: n, b: GND, ohms: 0.1, tol: 0.0 });
    let mut c = go(r);
    c.run_until(3_000 * US);
    let e = c.exposures().iter().find(|e| e.component == "PIC RB0").unwrap();
    assert!(e.open);
    assert!(e.history.len() <= HISTORY_MAX && e.history.len() > 100, "{}", e.history.len());
    assert!(e.history.last().unwrap().at.ps() > 2_500 * US);
    assert!(e.history.first().unwrap().at.ps() < 50 * US);
}

#[test]
fn rules_with_a_nonsensical_time_are_rejected() {
    let ch = chip();
    let mut r = rig(&ch, SimMode::Physical, 0.01);
    for t in [-1.0, f64::NAN, f64::INFINITY] {
        let bad = rule("tiempo", ExposureKind::Stress(StressKind::Clamp), t, Effect::Core(CoreFault::Leak { ohms: 100.0 }), bench());
        assert!(r.b.damage_rule(bad).is_err(), "{t}");
    }
    assert!(r.b.damage_rule(rule("cero", ExposureKind::Stress(StressKind::Clamp), 0.0, Effect::Core(CoreFault::Leak { ohms: 100.0 }), bench())).is_ok());
}

#[test]
fn the_history_thins_out_evenly_when_an_episode_is_long() {
    let ch = chip();
    let mut r = rig(&ch, SimMode::Preventive, 0.01);
    let n = r.rb0;
    r.b.add(Part::Resistor { name: "SHORT".into(), a: n, b: GND, ohms: 0.1, tol: 0.0 });
    let mut c = go(r);
    c.run_until(3_000 * US);
    let e = c.exposures().iter().find(|e| e.component == "PIC RB0").unwrap();
    let gaps: Vec<u64> = e.history.windows(2).map(|w| w[1].at.ps() - w[0].at.ps()).collect();
    let (lo, hi) = (*gaps.iter().min().unwrap(), *gaps.iter().max().unwrap());
    assert!(hi <= 2 * lo, "la resolución es uniforme: {lo} a {hi} ps");
}

#[test]
fn the_exposure_of_a_replaced_chip_does_not_count_for_the_new_one_but_stays_in_the_log() {
    let ch = chip();
    let mut r = rig(&ch, SimMode::FaultInjection, 0.01);
    let n = r.rb0;
    r.b.add(Part::Button { name: "SHORT".into(), a: n, b: GND, on_ohms: 0.1 });
    let mut c = go(r);
    c.run_until(100 * US);
    c.press("SHORT", true);
    c.run_until(300 * US);
    c.press("SHORT", false);
    c.run_until(400 * US);
    let kind = ExposureKind::Stress(StressKind::PinSource);
    assert!(c.exposure_seconds("PIC RB0", kind) > 150e-6);
    c.replace_chip();
    assert_eq!(c.exposure_seconds("PIC RB0", kind), 0.0);
    assert!(c.exposures().iter().any(|e| e.component == "PIC RB0" && e.duration_s > 150e-6), "el historial se conserva");
    assert!(c.risk_report().iter().all(|l| !l.starts_with("PIC RB0")));
    // el chip nuevo acumula desde cero
    c.press("SHORT", true);
    c.run_until(500 * US);
    assert!(c.exposure_seconds("PIC RB0", kind) < 120e-6);
}

#[test]
fn the_peak_of_an_episode_is_kept_after_the_current_drops_below_it() {
    let ch = chip();
    let mut r = rig(&ch, SimMode::Preventive, 0.01);
    let n = r.rb0;
    r.b.add(Part::Button { name: "B1".into(), a: n, b: GND, on_ohms: 0.1 }).add(Part::Button { name: "B2".into(), a: n, b: GND, on_ohms: 10.0 });
    let mut c = go(r);
    c.run_until(100 * US);
    c.press("B1", true);
    c.run_until(200 * US);
    // sin soltar el episodio: del corto de 0,1 Ω a uno de 10 Ω (≈ 26,6 mA, aún sobre el límite)
    c.press("B2", true);
    c.press("B1", false);
    c.run_until(300 * US);
    let e = c.exposures().iter().find(|e| e.component == "PIC RB0").unwrap();
    assert_eq!(c.exposures().iter().filter(|e| e.component == "PIC RB0").count(), 1);
    let last = e.history.last().unwrap();
    assert!(e.peak_amps > last.amps * 1.02, "{} contra {}", e.peak_amps, last.amps);
    assert!(e.peak_watts > 1.04 * last.watts, "{} contra {}", e.peak_watts, last.watts);
}

#[test]
fn several_driver_faults_on_a_pin_multiply_and_the_worst_state_wins() {
    let ch = chip();
    let r = chip_driver(&ch);
    let mut rg = rig(&ch, SimMode::FaultInjection, 0.01);
    let n = rg.rb0;
    rg.b.add(Part::Resistor { name: "R".into(), a: n, b: GND, ohms: 1_000.0, tol: 0.0 });
    let mut c = go(rg);
    c.run_until(50 * US);
    c.inject_pin_fault("RB0", PinFault::DriverDegraded { factor: 2.0 }).unwrap();
    c.inject_pin_fault("RB0", PinFault::DriverHighResistance { factor: 3.0 }).unwrap();
    c.run_until(300 * US);
    near(pin_v(&c), 5.0 * 1000.0 / (1000.0 + 6.0 * r), 0.03, "×2 · ×3");
    assert_eq!(c.health("PIC RB0"), Health::DamagedPartial);
    c.inject_pin_fault("RB0", PinFault::Leak { to_vdd: false, ohms: 1e6 }).unwrap();
    c.inject_pin_fault("RB0", PinFault::ClampOpen { high: false }).unwrap();
    assert_eq!(c.health("PIC RB0"), Health::DamagedOpen, "manda la peor");
}

#[test]
fn a_clamp_to_ground_that_fails_changes_how_a_pin_pushed_below_ground_behaves() {
    let ch = chip();
    let run = |fault: Option<PinFault>| {
        let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
        let (vdd, n) = (b.net("VDD"), b.net("RB0N"));
        b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.01, ramp: None }).add(Part::Supply { name: "V2".into(), net: n, volts: -2.0, ohms: 100.0, ramp: None });
        b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).sim_mode(SimMode::FaultInjection).pic_pin("RB0", n).unwrap().program(words(&[0x2800]));
        let mut c = b.build().unwrap();
        c.sys.set_clock_hz(4_000_000);
        c.run_until(50 * US);
        if let Some(f) = fault {
            c.inject_pin_fault("RB0", f).unwrap();
        }
        c.run_until(300 * US);
        pin_v(&c)
    };
    let v = run(None);
    assert!(v < -0.4 && v > -1.0, "con el diodo: ≈ -0,7 V: {v}");
    near(run(Some(PinFault::ClampOpen { high: false })), -2.0, 0.01, "sin diodo");
    near(run(Some(PinFault::ClampShort { high: false, ohms: 10.0 })), -2.0 * 10.0 / 110.0, 0.03, "diodo en cortocircuito");
    // los del lado de VDD no cambian lo que pasa por debajo de masa
    near(run(Some(PinFault::ClampOpen { high: true })), v, 0.02, "el otro diodo");
}

#[test]
fn what_a_pin_conducts_into_its_own_internal_short_is_heat_and_not_current_to_the_outside() {
    let ch = chip();
    let r = chip_driver(&ch);
    let run = |ohms: f64| {
        let mut rg = rig(&ch, SimMode::FaultInjection, 0.01);
        let n = rg.rb0;
        // nada externo salvo una carga muy débil
        rg.b.add(Part::Resistor { name: "R".into(), a: n, b: GND, ohms: 1e6, tol: 0.0 });
        let mut c = go(rg);
        c.run_until(50 * US);
        c.inject_pin_fault("RB0", PinFault::DriverShort { to_vdd: false, ohms }).unwrap();
        c.run_until(300 * US);
        let core = c.vdd_volts * c.chip_current().unwrap().0;
        (c.chip_heat_w() - core, c)
    };
    // el driver en alto sobre un cortocircuito interno de 50 Ω: toda la potencia V²/(r + 50) se disipa dentro del chip
    let (heat, c) = run(50.0);
    near(heat, 25.0 / (r + 50.0), 0.05, "calor del driver y del cortocircuito");
    assert!(!c.diagnostics.iter().any(|d| d.kind == DiagKind::Stress(StressKind::PinSource)));
    // con 5 Ω pasan ≈ 27 mA por el driver, pero por dentro: al exterior no sale nada y no hay sobrecorriente de pin
    let (_, c) = run(5.0);
    assert!(!c.diagnostics.iter().any(|d| d.kind == DiagKind::Stress(StressKind::PinSource)), "{:?}", c.diagnostics);
}

#[test]
fn a_degraded_driver_dissipates_in_its_effective_resistance() {
    let ch = chip();
    let r = chip_driver(&ch);
    for factor in [1.0, 2.0, 10.0] {
        let mut rg = rig(&ch, SimMode::FaultInjection, 0.01);
        let n = rg.rb0;
        rg.b.add(Part::Resistor { name: "R".into(), a: n, b: GND, ohms: 100.0, tol: 0.0 });
        let mut c = go(rg);
        c.run_until(50 * US);
        if factor > 1.0 {
            c.inject_pin_fault("RB0", PinFault::DriverDegraded { factor }).unwrap();
        }
        c.run_until(300 * US);
        let core = c.vdd_volts * c.chip_current().unwrap().0;
        let i = 5.0 / (100.0 + factor * r);
        near(c.chip_heat_w() - core, i * i * factor * r, 0.05, &format!("×{factor}"));
    }
}

fn overheat(ch: &Chip, mode: SimMode) -> CircuitSim {
    // fuente rígida y cortocircuito interno de 1 Ω: ≈ 20 W dentro del chip (capacidades pequeñas)
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.1, ramp: None });
    b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).pic_thermal("PDIP40").thermal_capacities(1.0e-6, 1.0e-6).sim_mode(mode).program(words(&[0x2800]));
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(4_000_000);
    c.run_until(50 * US);
    c
}

#[test]
fn a_replaced_chip_starts_with_none_of_the_thermal_history_of_the_old_one() {
    let ch = chip();
    let mut c = overheat(&ch, SimMode::FaultInjection);
    c.inject_core_fault(CoreFault::Short { ohms: 1.0 }).unwrap();
    c.run_until(2_000 * US);
    let th = c.thermal().unwrap();
    assert!(th.junction_c() > 150.0 && th.seconds_over_tj > 0.0 && th.energy_j > 0.0 && th.sustained_power_w() > 1.0);
    let count = |c: &CircuitSim, k: DiagKind| c.diagnostics.iter().filter(|d| d.kind == k).count();
    assert_eq!(count(&c, DiagKind::JunctionOverTemp), 1);
    c.replace_chip();
    let th = c.thermal().unwrap();
    assert_eq!((th.seconds_over_tj, th.energy_j, th.sustained_power_w(), th.elapsed_s), (0.0, 0.0, 0.0, 0.0));
    assert_eq!((th.junction_c(), th.case_c(), th.peak_tj_c), (25.0, 25.0, 25.0));
    assert_eq!(c.exposure_seconds("PIC unión", ExposureKind::JunctionOverTemp), 0.0);
    c.run_until(2_200 * US);
    // sin la avería el chip nuevo no hereda ningún aviso ni se calienta con la potencia del viejo
    assert!(c.junction_temp_c().unwrap() < 26.0, "{}", c.junction_temp_c().unwrap());
    assert!(c.thermal().unwrap().seconds_over_tj == 0.0 && c.thermal().unwrap().peak_tj_c < 26.0);
    // si el montaje lo vuelve a averiar, sus avisos son suyos (los del viejo no los ocultan) y la exposición cuenta desde cero
    c.inject_core_fault(CoreFault::Short { ohms: 1.0 }).unwrap();
    c.run_until(3_400 * US);
    assert_eq!(count(&c, DiagKind::JunctionOverTemp), 2);
    assert_eq!(c.diagnostics.iter().filter(|d| d.kind == DiagKind::ThermalExposure && d.component == "PIC TJ 0").count(), 2);
    // la segunda exposición es más corta que la primera y cuenta exactamente lo que el modelo térmico cuenta del chip nuevo
    let (new_s, th_s) = (c.exposure_seconds("PIC unión", ExposureKind::JunctionOverTemp), c.thermal().unwrap().seconds_over_tj);
    assert!(th_s > 0.0 && (new_s - th_s).abs() < 1e-12, "{new_s} contra {th_s}");
}

#[test]
fn the_exposure_above_tj_is_the_time_the_thermal_model_computes_and_the_damage_log_agrees() {
    let ch = chip();
    let mut c = overheat(&ch, SimMode::Physical);
    let rule = Rule { name: "unión".into(), exposure: ExposureKind::JunctionOverTemp, component: None, min_seconds: 150e-6, effect: Effect::Core(CoreFault::Leak { ohms: 1e6 }), source: bench() };
    // la regla se añade al montaje antes de construirlo: aquí se rehace con ella
    drop(c);
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.1, ramp: None });
    b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).pic_thermal("PDIP40").thermal_capacities(1.0e-6, 1.0e-6).sim_mode(SimMode::Physical).program(words(&[0x2800]));
    b.damage_rule(rule).unwrap();
    c = b.build().unwrap();
    c.sys.set_clock_hz(4_000_000);
    c.run_until(50 * US);
    // la avería de fuera de la regla se provoca con otro camino: el núcleo se calienta con un cortocircuito inyectado
    c.inject_core_fault(CoreFault::Short { ohms: 1.0 }).unwrap();
    c.run_until(1_000 * US);
    let over = c.thermal().unwrap().seconds_over_tj;
    assert!(over > 0.0);
    let total: f64 = c.exposures().iter().filter(|e| e.kind == ExposureKind::JunctionOverTemp).map(|e| e.duration_s).sum();
    assert!((total - over).abs() < 1e-12, "{total} contra {over}");
    // la exposición que la regla vio al dispararse ya cumplía su tiempo y no más del que el modelo térmico había contado
    let ev = c.damage_log().iter().find(|e| e.what.contains("regla «unión»")).expect("la regla se aplicó");
    let seen = ev.exposure.as_ref().unwrap().duration_s;
    assert!(seen >= 150e-6 && seen <= over + 1e-12, "{seen} contra {over}");
    assert_eq!(ev.component, "PIC núcleo");
}
