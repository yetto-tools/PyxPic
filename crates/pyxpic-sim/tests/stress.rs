//! El monitor de esfuerzo (M3e) con los máximos absolutos del PIC16F887.
use pyxpic_device::ElectricalSpec;
use pyxpic_sim::net::{Element, Net};
use pyxpic_sim::stress::{PinSample, Snapshot, StressKind::*, StressMonitor};
use pyxpic_sim::SimTime;
use std::path::PathBuf;

fn spec() -> ElectricalSpec {
    ElectricalSpec::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887")).unwrap()
}
fn pin(name: &str, volts: f64, amps: f64, clamp: f64) -> PinSample {
    PinSample { name: name.into(), volts, amps, clamp_amps: clamp }
}
fn snap(pins: Vec<PinSample>) -> Snapshot {
    Snapshot { vdd: 5.0, i_vdd: 0.01, i_vss: 0.01, pins, contention: vec![] }
}

#[test]
fn a_calm_circuit_gives_no_events() {
    let mut m = StressMonitor::from_spec(&spec()).unwrap();
    assert!(m.check(SimTime::ZERO, &snap(vec![pin("RB0", 5.0, 0.020, 0.0), pin("RB1", 0.0, -0.025, 0.0)])).is_empty(), "20 mA y 25 mA son el límite, no lo pasan");
}

#[test]
fn a_pin_over_its_current_limit_is_reported_with_the_datasheet_citation() {
    let mut m = StressMonitor::from_spec(&spec()).unwrap();
    let e = m.check(SimTime(7), &snap(vec![pin("RB0", 4.0, 0.030, 0.0)]));
    assert_eq!(e.len(), 1);
    assert_eq!((e[0].kind, e[0].subject.as_deref(), e[0].at), (PinSource, Some("RB0"), SimTime(7)));
    assert!((e[0].value - 0.030).abs() < 1e-12 && (e[0].limit - 0.025).abs() < 1e-12);
    assert!(e[0].cite.starts_with("DS40001291H p."), "{}", e[0].cite);
    // un pin que absorbe: la corriente entra (negativa) y se informa en valor absoluto
    let e = m.check(SimTime(8), &snap(vec![pin("RB1", 0.5, -0.030, 0.0)]));
    assert_eq!((e[0].kind, e[0].subject.as_deref()), (PinSink, Some("RB1")));
    assert!((e[0].value - 0.030).abs() < 1e-12);
}

#[test]
fn an_event_is_reported_on_entering_and_again_only_after_leaving() {
    let mut m = StressMonitor::from_spec(&spec()).unwrap();
    let bad = snap(vec![pin("RB0", 4.0, 0.030, 0.0)]);
    assert_eq!(m.check(SimTime(1), &bad).len(), 1);
    assert!(m.check(SimTime(2), &bad).is_empty(), "sigue en violación: no se repite");
    assert!(m.check(SimTime(3), &snap(vec![pin("RB0", 4.0, 0.010, 0.0)])).is_empty());
    assert_eq!(m.check(SimTime(4), &bad).len(), 1, "salió y volvió a entrar");
    // otro pin con la misma violación es otro aviso
    let two = snap(vec![pin("RB0", 4.0, 0.030, 0.0), pin("RB1", 4.0, 0.030, 0.0)]);
    let e = m.check(SimTime(5), &two);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].subject.as_deref(), Some("RB1"));
}

#[test]
fn a_pin_beyond_the_rails_by_more_than_0v3_is_reported() {
    let mut m = StressMonitor::from_spec(&spec()).unwrap();
    assert!(m.check(SimTime(0), &snap(vec![pin("RA0", 5.3, 0.0, 0.0), pin("RA1", -0.3, 0.0, 0.0)])).is_empty(), "justo en el límite");
    let e = m.check(SimTime(1), &snap(vec![pin("RA0", 5.5, 0.0, 0.0), pin("RA1", -0.5, 0.0, 0.0)]));
    let kinds: Vec<_> = e.iter().map(|e| (e.kind, e.subject.clone().unwrap())).collect();
    assert_eq!(kinds, vec![(OverVdd, "RA0".to_string()), (UnderVss, "RA1".to_string())]);
    assert!((e[0].value - 0.5).abs() < 1e-12 && (e[1].value - 0.5).abs() < 1e-12);
    // el límite sigue a VDD: a 3 V un pin a 4 V ya sobra
    let mut s = snap(vec![pin("RA0", 3.5, 0.0, 0.0)]);
    s.vdd = 3.0;
    assert_eq!(StressMonitor::from_spec(&spec()).unwrap().check(SimTime(0), &s)[0].kind, OverVdd);
}

#[test]
fn clamp_current_supply_range_and_total_currents_are_checked() {
    let mut m = StressMonitor::from_spec(&spec()).unwrap();
    let mut s = snap(vec![pin("RB2", 5.7, 0.0, 0.025)]);
    s.vdd = 6.6;
    s.i_vdd = 0.100;
    s.i_vss = 0.096;
    let e = m.check(SimTime(0), &s);
    let kinds: Vec<_> = e.iter().map(|e| e.kind).collect();
    assert_eq!(kinds, vec![VddRange, VddCurrent, VssCurrent, Clamp]);
    assert!((e[0].limit - 6.5).abs() < 1e-12 && (e[1].limit - 0.095).abs() < 1e-12 && (e[3].limit - 0.020).abs() < 1e-12);
    // VDD negativa también es un rango violado
    let mut s = snap(vec![]);
    s.vdd = -0.5;
    let e = StressMonitor::from_spec(&spec()).unwrap().check(SimTime(0), &s);
    assert_eq!((e[0].kind, e[0].limit), (VddRange, -0.3));
}

#[test]
fn contention_between_two_drivers_has_no_datasheet_limit() {
    let mut m = StressMonitor::from_spec(&spec()).unwrap();
    let mut s = snap(vec![]);
    s.contention = vec!["N3".into()];
    let e = m.check(SimTime(9), &s);
    assert_eq!((e[0].kind, e[0].subject.as_deref(), e[0].cite.as_str()), (Contention, Some("N3"), ""));
    assert!(m.check(SimTime(10), &s).is_empty());
}

#[test]
fn a_shorted_pin_computed_by_the_net_trips_the_source_limit() {
    // un pin en 1 (5 V, roh = 233 Ω a 4,5 V) puesto en corto a masa: ~21 mA a 5 V no llega; con VDD = 5,5 V sí pasa de 20 mA clamp... se mide en la red
    let p = pyxpic_sim::pin::PinSpec::from_spec(&spec()).unwrap();
    let mut n = Net::new(1);
    let d = n.add(Element::Source { node: 1, volts: 5.0, ohms: p.driver_ohms(true, 5.0) });
    n.add(Element::Resistor { a: 1, b: 0, ohms: 1.0 }); // 1 Ω a masa
    let v = n.solve_dc().unwrap();
    let amps = n.current(d, &v);
    assert!(amps > 0.015 && amps < 0.025, "{amps}"); // unos 19 mA: dentro de 25 mA
    let mut m = StressMonitor::from_spec(&spec()).unwrap();
    assert!(m.check(SimTime(0), &snap(vec![pin("RB0", v[0], amps, 0.0)])).is_empty());
    // con la resistencia del pin a 4,5 V reducida a la mitad (un pin más fuerte) el mismo corto pasa el límite
    let mut n = Net::new(1);
    let d = n.add(Element::Source { node: 1, volts: 5.0, ohms: p.driver_ohms(true, 5.0) / 3.0 });
    n.add(Element::Resistor { a: 1, b: 0, ohms: 1.0 });
    let v = n.solve_dc().unwrap();
    let amps = n.current(d, &v);
    assert_eq!(m.check(SimTime(1), &snap(vec![pin("RB0", v[0], amps, 0.0)]))[0].kind, PinSource);
}

#[test]
fn the_negative_limits_are_0v3_and_not_a_bit_more() {
    let mut m = StressMonitor::from_spec(&spec()).unwrap();
    assert_eq!(m.check(SimTime(0), &snap(vec![pin("RA1", -0.35, 0.0, 0.0)]))[0].kind, UnderVss);
    let mut s = snap(vec![]);
    s.vdd = -0.35;
    assert_eq!(StressMonitor::from_spec(&spec()).unwrap().check(SimTime(0), &s)[0].kind, VddRange);
}
