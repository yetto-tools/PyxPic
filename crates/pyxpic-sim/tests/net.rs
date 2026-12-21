//! La red de nodos (M3b): continua y flancos RC en forma cerrada.
use pyxpic_sim::net::{Element, Element::*, Net};

fn near(a: f64, b: f64, tol: f64) {
    assert!((a - b).abs() <= tol, "{a} != {b}");
}

#[test]
fn a_voltage_divider_gives_the_ratio() {
    let mut n = Net::new(2);
    n.add(Source { node: 1, volts: 5.0, ohms: 1e-3 });
    n.add(Resistor { a: 1, b: 2, ohms: 1000.0 });
    n.add(Resistor { a: 2, b: 0, ohms: 3000.0 });
    let v = n.solve_dc().unwrap();
    near(v[0], 5.0, 1e-4);
    near(v[1], 3.75, 1e-3);
}

#[test]
fn a_pin_driving_a_load_drops_across_its_series_resistance() {
    // driver en 1: 5 V con 233 Ω sobre 1 kΩ
    let mut n = Net::new(1);
    n.add(Source { node: 1, volts: 5.0, ohms: 233.0 });
    n.add(Resistor { a: 1, b: 0, ohms: 1000.0 });
    near(n.solve_dc().unwrap()[0], 5.0 * 1000.0 / 1233.0, 1e-9);
}

#[test]
fn two_drivers_fighting_meet_in_the_middle_by_their_resistances() {
    // un pin en 1 (5 V, 100 Ω) contra otro en 0 (0 V, 300 Ω) en el mismo nodo
    let mut n = Net::new(1);
    n.add(Source { node: 1, volts: 5.0, ohms: 100.0 });
    n.add(Source { node: 1, volts: 0.0, ohms: 300.0 });
    near(n.solve_dc().unwrap()[0], 3.75, 1e-9);
}

#[test]
fn a_current_source_through_a_resistor_follows_ohm() {
    let mut n = Net::new(1);
    n.add(Current { node: 1, amps: 2e-3 });
    n.add(Resistor { a: 1, b: 0, ohms: 1500.0 });
    near(n.solve_dc().unwrap()[0], 3.0, 1e-9);
}

#[test]
fn a_floating_node_is_an_error() {
    let mut n = Net::new(2);
    n.add(Source { node: 1, volts: 5.0, ohms: 100.0 });
    n.add(Capacitor { node: 2, farads: 1e-9 });
    let e = n.solve_dc().unwrap_err();
    assert!(e.contains("nodo 2"), "{e}");
}

#[test]
fn thevenin_of_a_divider_node() {
    let mut n = Net::new(2);
    n.add(Source { node: 1, volts: 5.0, ohms: 1e-3 });
    n.add(Resistor { a: 1, b: 2, ohms: 1000.0 });
    n.add(Resistor { a: 2, b: 0, ohms: 1000.0 });
    let (v, r) = n.thevenin(2).unwrap();
    near(v, 2.5, 1e-3);
    near(r, 500.0, 1e-2);
}

#[test]
fn rc_charge_follows_the_exponential_and_the_crossing_time_is_closed_form() {
    // 5 V por 10 kΩ a 1 nF: τ = 10 µs
    let mut n = Net::new(1);
    n.add(Source { node: 1, volts: 5.0, ohms: 10_000.0 });
    n.add(Capacitor { node: 1, farads: 1e-9 });
    near(n.rc_voltage(1, 0.0, 10e-6).unwrap(), 5.0 * (1.0 - (-1.0f64).exp()), 1e-9);
    // cruza VIH = 2,0 V (TTL) a t = -τ ln(1 - 2/5)
    let t = n.time_to_cross(1, 0.0, 2.0).unwrap().unwrap();
    near(t, -10e-6 * (0.6f64).ln(), 1e-12);
    // la descarga hacia 0: cuando la fuente cae a 0 V
    n.set(0, Source { node: 1, volts: 0.0, ohms: 10_000.0 });
    let t = n.time_to_cross(1, 5.0, 0.8).unwrap().unwrap();
    near(t, 10e-6 * (5.0f64 / 0.8).ln(), 1e-12);
}

#[test]
fn a_threshold_the_node_never_reaches_gives_none() {
    let mut n = Net::new(1);
    n.add(Source { node: 1, volts: 1.0, ohms: 1000.0 });
    n.add(Capacitor { node: 1, farads: 1e-9 });
    assert_eq!(n.time_to_cross(1, 0.0, 2.0).unwrap(), None, "el régimen permanente es 1 V");
    assert_eq!(n.time_to_cross(1, 0.0, 0.0).unwrap(), None, "ya está en el umbral");
}

#[test]
fn without_a_capacitor_the_node_jumps_at_once() {
    let mut n = Net::new(1);
    n.add(Source { node: 1, volts: 5.0, ohms: 100.0 });
    n.add(Resistor { a: 1, b: 0, ohms: 1000.0 });
    assert_eq!(n.time_to_cross(1, 0.0, 2.0).unwrap(), Some(0.0));
    near(n.rc_voltage(1, 0.0, 1e-9).unwrap(), 5.0 * 1000.0 / 1100.0, 1e-9);
}

#[test]
fn capacitors_in_parallel_add() {
    let mut n = Net::new(1);
    n.add(Capacitor { node: 1, farads: 1e-9 });
    n.add(Capacitor { node: 1, farads: 2e-9 });
    n.add(Capacitor { node: 2.min(1), farads: 0.5e-9 });
    near(n.capacitance(1), 3.5e-9, 1e-18);
}

#[test]
fn a_strongly_coupled_ladder_solves_exactly() {
    // 10 V con 100 Ω, luego 100 Ω entre nodos y 100 Ω a masa: I = 10/300
    let mut n = Net::new(2);
    n.add(Source { node: 1, volts: 10.0, ohms: 100.0 });
    n.add(Resistor { a: 1, b: 2, ohms: 100.0 });
    n.add(Resistor { a: 2, b: 0, ohms: 100.0 });
    let v = n.solve_dc().unwrap();
    near(v[0], 20.0 / 3.0, 1e-9);
    near(v[1], 10.0 / 3.0, 1e-9);
    // tres nodos en cadena, resistencias entre nodos en orden inverso
    let mut n = Net::new(3);
    n.add(Source { node: 3, volts: 9.0, ohms: 1.0 });
    n.add(Resistor { a: 3, b: 2, ohms: 2.0 });
    n.add(Resistor { a: 2, b: 1, ohms: 3.0 });
    n.add(Resistor { a: 1, b: 0, ohms: 3.0 });
    let v = n.solve_dc().unwrap();
    near(v[0], 3.0, 1e-9);
    near(v[1], 6.0, 1e-9);
    near(v[2], 8.0, 1e-9);
}

#[test]
fn a_node_already_at_the_threshold_does_not_cross_and_other_nodes_capacitors_are_apart() {
    let mut n = Net::new(2);
    n.add(Source { node: 1, volts: 1.0, ohms: 1000.0 });
    n.add(Source { node: 2, volts: 1.0, ohms: 1000.0 });
    n.add(Capacitor { node: 1, farads: 1e-9 });
    n.add(Capacitor { node: 2, farads: 5e-9 });
    assert_eq!(n.time_to_cross(1, 2.0, 2.0).unwrap(), None, "ya está en el umbral: no hay cruce");
    near(n.capacitance(1), 1e-9, 1e-18);
    near(n.capacitance(2), 5e-9, 1e-18);
}

fn amps(n: &Net, i: usize, v: &[f64]) -> f64 {
    n.current(i, v)
}

#[test]
fn a_led_with_its_resistor_runs_at_the_current_the_curve_gives() {
    // LED de 2,0 V a 20 mA: con 5 V y 150 Ω cae justo 3 V en R
    let mut n = Net::new(2);
    n.add(Source { node: 1, volts: 5.0, ohms: 1e-3 });
    let r = n.add(Resistor { a: 1, b: 2, ohms: 150.0 });
    let d = n.add(Element::led(2, 0, 2.0, 20e-3));
    let v = n.solve_dc().unwrap();
    near(v[1], 2.0, 1e-4);
    near(amps(&n, r, &v), 20e-3, 1e-6);
    near(amps(&n, d, &v), 20e-3, 1e-6);
    // con 330 Ω la corriente baja y la tensión del LED baja un poco (n·Vt·ln: unos 52 mV por década)
    n.set(r, Resistor { a: 1, b: 2, ohms: 330.0 });
    let v = n.solve_dc().unwrap();
    let i = amps(&n, d, &v);
    assert!((8e-3..10e-3).contains(&i), "{i}");
    near(v[1], 2.0 + 2.0 * 0.025852 * (i / 20e-3).ln(), 5e-4);
    near(amps(&n, r, &v), i, 1e-9);
}

#[test]
fn a_silicon_diode_drops_0v7_and_blocks_in_reverse() {
    let mut n = Net::new(2);
    n.add(Source { node: 1, volts: 5.0, ohms: 1e-3 });
    n.add(Resistor { a: 1, b: 2, ohms: 430.0 });
    let d = n.add(Element::diode_through(2, 0, 0.7, 10e-3, 1.0));
    let v = n.solve_dc().unwrap();
    near(v[1], 0.7, 2e-3);
    near(amps(&n, d, &v), 10e-3, 1e-5);
    // al revés: no pasa corriente y el nodo queda a la tensión de la fuente
    let mut n = Net::new(2);
    n.add(Source { node: 1, volts: 5.0, ohms: 1e-3 });
    n.add(Resistor { a: 1, b: 2, ohms: 430.0 });
    let d = n.add(Element::diode_through(0, 2, 0.7, 10e-3, 1.0));
    let v = n.solve_dc().unwrap();
    near(v[1], 5.0, 1e-6);
    assert!(amps(&n, d, &v).abs() < 1e-9);
}

#[test]
fn newton_converges_from_a_hard_start() {
    // 12 V directos contra un diodo con 1 Ω: la corriente la limita casi solo la fuente
    let mut n = Net::new(2);
    n.add(Source { node: 1, volts: 12.0, ohms: 1e-3 });
    n.add(Resistor { a: 1, b: 2, ohms: 1.0 });
    let d = n.add(Element::diode_through(2, 0, 0.7, 10e-3, 1.0));
    let v = n.solve_dc().unwrap();
    let i = amps(&n, d, &v);
    near(amps(&n, 1, &v), i, 1e-9);
    assert!((10.0..11.4).contains(&i) && v[1] > 0.85 && v[1] < 0.9, "{i} {}", v[1]);
}

#[test]
fn a_clamp_diode_to_vdd_holds_an_overdriven_pin() {
    // pin forzado a 7 V por 1 kΩ con el diodo de protección a VDD = 5 V: el nodo queda unos 0,7 V sobre VDD
    let mut n = Net::new(3);
    n.add(Source { node: 3, volts: 5.0, ohms: 1e-3 }); // VDD
    n.add(Source { node: 2, volts: 7.0, ohms: 1000.0 }); // exterior
    let d = n.add(Element::diode_through(1, 3, 0.7, 1e-3, 1.0)); // ánodo = pin
    n.add(Resistor { a: 2, b: 1, ohms: 1e-3 });
    let v = n.solve_dc().unwrap();
    near(v[0], 5.707, 3e-3);
    near(amps(&n, d, &v), (7.0 - v[0]) / 1000.0, 1e-8);
    assert!((1.2e-3..1.4e-3).contains(&amps(&n, d, &v)));
}

#[test]
fn the_thevenin_of_a_node_with_a_diode_uses_its_small_signal_resistance() {
    // 5 V por 330 Ω a un LED: la resistencia dinámica es 2·Vt/I
    let mut n = Net::new(2);
    n.add(Source { node: 1, volts: 5.0, ohms: 1e-3 });
    n.add(Resistor { a: 1, b: 2, ohms: 330.0 });
    let d = n.add(Element::led(2, 0, 2.0, 20e-3));
    let v = n.solve_dc().unwrap();
    let i = amps(&n, d, &v);
    let rd = 2.0 * 0.025852 / i;
    let (veq, req) = n.thevenin(2).unwrap();
    near(veq, v[1], 1e-9);
    near(req, 1.0 / (1.0 / rd + 1.0 / 330.0), 0.05);
}

#[test]
fn a_diode_between_two_floating_nodes_and_the_current_signs() {
    // fuente -> 430 Ω -> D -> 100 Ω -> masa: I ≈ (5 - 0,7) / 530
    let mut n = Net::new(3);
    let s = n.add(Source { node: 1, volts: 5.0, ohms: 1e-3 });
    n.add(Resistor { a: 1, b: 2, ohms: 430.0 });
    let d = n.add(Element::diode_through(2, 3, 0.7, 10e-3, 1.0));
    n.add(Resistor { a: 3, b: 0, ohms: 100.0 });
    let v = n.solve_dc().unwrap();
    let i = amps(&n, d, &v);
    near(v[2], i * 100.0, 1e-9);
    near(v[1] - v[2], 0.7 + 0.025852 * (i / 10e-3).ln(), 2e-3);
    assert!((8e-3..9e-3).contains(&i), "{i}");
    // la fuente entrega esa corriente (positiva hacia el circuito)
    near(amps(&n, s, &v), i, 1e-9);
}

#[test]
fn a_reverse_biased_diode_leaks_a_negative_saturation_current() {
    let mut n = Net::new(2);
    n.add(Source { node: 1, volts: 5.0, ohms: 1e-3 });
    n.add(Resistor { a: 1, b: 2, ohms: 430.0 });
    let d = n.add(Element::diode_through(0, 2, 0.7, 10e-3, 1.0));
    let v = n.solve_dc().unwrap();
    let i = amps(&n, d, &v);
    assert!(i < 0.0 && i > -1e-9, "{i}");
}
