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

mod analog_input {
    use pyxpic_sim::pin::{input_wave, Buffer, ExternalStep};
    use pyxpic_sim::SimTime;

    fn step(us: f64, volts: f64, ohms: f64) -> ExternalStep {
        ExternalStep { at: SimTime::from_ns(us * 1000.0), volts, ohms }
    }
    fn us(t: SimTime) -> f64 {
        t.ns() / 1000.0
    }

    #[test]
    fn an_rc_edge_crosses_vih_at_the_closed_form_time() {
        // 100 kΩ y 1 nF: τ = 100 µs; VIH TTL = 2 V con VDD = 5 V -> 100·ln(5/3) µs = 51,08 µs
        let w = input_wave(Buffer::Ttl, 5.0, 1e-9, 0.0, &[step(10.0, 0.0, 100e3), step(100.0, 5.0, 100e3)]);
        assert_eq!(w[0], (SimTime::from_ns(10_000.0), Some(false)));
        assert_eq!(w.len(), 2, "{w:?}");
        assert!((us(w[1].0) - (100.0 + 100.0 * (5.0f64 / 3.0).ln())).abs() < 1e-3, "{}", us(w[1].0));
        assert_eq!(w[1].1, Some(true));
    }

    #[test]
    fn the_falling_edge_crosses_vil_and_the_schmitt_band_is_wider() {
        let w = input_wave(Buffer::Ttl, 5.0, 1e-9, 5.0, &[step(0.0, 5.0, 100e3), step(10.0, 0.0, 100e3)]);
        assert_eq!(w[0].1, Some(true));
        // baja de 5 V a 0,8 V: τ·ln(5/0,8)
        assert!((us(w[1].0) - (10.0 + 100.0 * (5.0f64 / 0.8).ln())).abs() < 1e-3);
        assert_eq!(w[1].1, Some(false));
        let t = input_wave(Buffer::Ttl, 5.0, 1e-9, 0.0, &[step(0.0, 5.0, 100e3)]);
        let s = input_wave(Buffer::Schmitt, 5.0, 1e-9, 0.0, &[step(0.0, 5.0, 100e3)]);
        assert!(us(s[1].0) > us(t[1].0), "el Schmitt (4 V) tarda más que el TTL (2 V)");
        assert!((us(s[1].0) - 100.0 * (5.0f64).ln()).abs() < 1e-3, "{}", us(s[1].0)); // 100·ln(5/1)
    }

    #[test]
    fn an_edge_cut_short_by_the_next_step_never_crosses() {
        // el pulso de 20 µs con τ = 100 µs no llega a 2 V (llega a 0,9 V)
        let w = input_wave(Buffer::Ttl, 5.0, 1e-9, 0.0, &[step(0.0, 5.0, 100e3), step(20.0, 0.0, 100e3)]);
        assert_eq!(w, vec![(SimTime(0), Some(false))]);
    }

    #[test]
    fn the_voltage_carries_over_between_steps_and_a_step_without_capacitor_is_instant() {
        // 60 µs cargando (cruza a los 51 µs) y luego se descarga: la tensión de partida es la de los 60 µs, no 5 V ni 0 V
        let w = input_wave(Buffer::Ttl, 5.0, 1e-9, 0.0, &[step(0.0, 5.0, 100e3), step(60.0, 0.0, 100e3)]);
        let v60 = 5.0 * (1.0 - (-0.6f64).exp());
        assert_eq!(w.len(), 3, "{w:?}");
        assert!((us(w[2].0) - (60.0 + 100.0 * (v60 / 0.8).ln())).abs() < 1e-3);
        // sin condensador, cruza en el mismo instante del escalón
        let w = input_wave(Buffer::Ttl, 5.0, 0.0, 0.0, &[step(5.0, 0.0, 100.0), step(7.0, 5.0, 100.0)]);
        assert_eq!(w[1], (SimTime::from_ns(7_000.0), Some(true)));
    }

    #[test]
    fn an_initial_level_in_the_band_reads_low_and_empty_steps_give_nothing() {
        assert_eq!(input_wave(Buffer::Ttl, 5.0, 1e-9, 1.4, &[step(0.0, 1.4, 1e3)])[0].1, Some(false));
        assert!(input_wave(Buffer::Ttl, 5.0, 1e-9, 0.0, &[]).is_empty());
    }
}
