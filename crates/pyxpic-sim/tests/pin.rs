//! El modelo eléctrico del pin (M3a) con los datos del PIC16F887.

use pyxpic_device::ElectricalSpec;
use pyxpic_sim::pin::{Buffer, Level, PinSpec};
use std::path::PathBuf;

fn spec() -> ElectricalSpec {
    ElectricalSpec::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887")).unwrap()
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} != {b}");
}

#[test]
fn the_driver_reproduces_the_two_datasheet_points_at_4v5() {
    let p = PinSpec::from_spec(&spec()).unwrap();
    near(p.driver_volts(false, 4.5, 8.5e-3), 0.6); // VOL con IOL = 8,5 mA
    near(p.driver_volts(true, 4.5, 3.0e-3), 4.5 - 0.7); // VOH = VDD - 0,7 V con IOH = 3 mA
    near(p.driver_ohms(false, 4.5), 0.6 / 8.5e-3);
    near(p.driver_ohms(true, 4.5), 0.7 / 3.0e-3);
}

#[test]
fn the_driver_resistance_grows_when_vdd_drops() {
    let p = PinSpec::from_spec(&spec()).unwrap();
    near(p.driver_ohms(false, 5.0), 0.6 / 8.5e-3 * 3.7 / 4.2);
    assert!(p.driver_ohms(false, 3.0) > p.driver_ohms(false, 4.5));
    assert!(p.driver_ohms(true, 5.0) < p.driver_ohms(true, 4.5));
    // un corto a masa de un pin en 1 (5 V): la caída en roh limita la corriente
    let i = 5.0 / p.driver_ohms(true, 5.0);
    assert!((0.02..0.03).contains(&i), "{i}");
}

#[test]
fn thresholds_follow_the_datasheet_for_ttl_and_schmitt() {
    assert_eq!(PinSpec::thresholds(Buffer::Ttl, 5.0), (0.8, 2.0));
    assert_eq!(PinSpec::thresholds(Buffer::Ttl, 4.5), (0.8, 2.0), "4,5 V entra en el tramo TTL de 4,5 a 5,5 V");
    let (l, h) = PinSpec::thresholds(Buffer::Ttl, 3.0);
    near(l, 0.45);
    near(h, 1.55);
    let (l, h) = PinSpec::thresholds(Buffer::Schmitt, 5.0);
    near(l, 1.0);
    near(h, 4.0);
    let (l, h) = PinSpec::thresholds(Buffer::Schmitt, 3.3);
    near(l, 0.66);
    near(h, 2.64);
}

#[test]
fn between_vil_and_vih_the_input_keeps_its_previous_level() {
    assert_eq!(PinSpec::read(Buffer::Ttl, 5.0, 0.5, true), Level::Low);
    assert_eq!(PinSpec::read(Buffer::Ttl, 5.0, 2.5, false), Level::High);
    assert_eq!(PinSpec::read(Buffer::Ttl, 5.0, 1.4, true), Level::Indeterminate(true));
    assert_eq!(PinSpec::read(Buffer::Ttl, 5.0, 1.4, false), Level::Indeterminate(false));
    assert!(PinSpec::read(Buffer::Ttl, 5.0, 1.4, true).as_bool());
    assert!(!PinSpec::read(Buffer::Ttl, 5.0, 1.4, false).as_bool());
    // los umbrales son inclusivos
    assert_eq!(PinSpec::read(Buffer::Ttl, 5.0, 0.8, true), Level::Low);
    assert_eq!(PinSpec::read(Buffer::Ttl, 5.0, 2.0, false), Level::High);
    // el Schmitt tiene una banda mucho más ancha: 2,5 V no es ni 0 ni 1 a 5 V
    assert_eq!(PinSpec::read(Buffer::Schmitt, 5.0, 2.5, true), Level::Indeterminate(true));
}

#[test]
fn leakage_pullup_and_capacitance_come_from_the_datasheet() {
    let p = PinSpec::from_spec(&spec()).unwrap();
    near(p.leak_a(), 0.1e-6);
    near(p.pullup_ohms().unwrap(), 5.0 / 250e-6);
    near(p.cap_f(), 50e-12);
}

#[test]
fn the_limits_carry_their_citation() {
    let p = PinSpec::from_spec(&spec()).unwrap();
    near(p.sink_max_a.value, 0.025);
    near(p.source_max_a.value, 0.025);
    near(p.clamp_max_a.value, 0.020);
    near(p.over_vdd_v.value, 0.3);
    near(p.under_vss_v.value, 0.3);
    assert!(p.sink_max_a.cite.starts_with("DS40001291H p."), "{}", p.sink_max_a.cite);
}

#[test]
fn a_missing_parameter_is_reported_by_name() {
    let mut s = spec();
    s.params.remove("dc.vol_v");
    let e = PinSpec::from_spec(&s).unwrap_err();
    assert!(e.contains("dc.vol_v"), "{e}");
}

#[test]
fn a_measured_curve_replaces_the_thevenin_model() {
    let mut s = spec();
    let c = pyxpic_device::Curve { x: "mA".into(), y: "V".into(), points: vec![[0.0, 0.0], [10e-3, 0.30], [20e-3, 1.0]], conditions: None, cite: pyxpic_device::Cite { doc: "C23".into(), page: 1, table: None } };
    s.curves.insert("dc.vol_vs_iol".into(), c);
    let p = PinSpec::from_spec(&s).unwrap();
    near(p.driver_volts(false, 5.0, 15e-3), 0.65); // interpolada
    near(p.driver_volts(false, 5.0, 50e-3), 1.0); // más allá, el último punto
    near(p.driver_volts(false, 5.0, 0.0), 0.0); // sin corriente, el primer punto
    // VOH sigue con Thevenin
    near(p.driver_volts(true, 4.5, 3.0e-3), 3.8);
}
