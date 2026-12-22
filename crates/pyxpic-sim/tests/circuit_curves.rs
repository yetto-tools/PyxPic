//! C23 de extremo a extremo en el simulador: una curva VOL/VOH medida (aquí sintética) llega al circuito, cambia la tensión, la corriente y el calor de forma coherente, y
//! no se mezclan las VDD. Los datos son **sintéticos** (definidos en esta prueba): no son una medida del chip.
use std::path::PathBuf;

use pyxpic_device::{Cite, Curve, DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::circuit::{CircuitBuilder, CircuitSim, NetId, Part, GND};
use pyxpic_sim::consumption::Case;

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

fn curve(y: &str, pts: &[[f64; 2]]) -> Curve {
    Curve { x: "A".into(), y: y.into(), points: pts.to_vec(), conditions: None, cite: Cite { doc: "SINTÉTICO C23 (no es una medida)".into(), page: 1, table: None } }
}

fn words(level: u16) -> Vec<(u32, u16)> {
    // TRISB = 0, PORTB = nivel, bucle
    [0x1683, 0x0186, 0x1283, 0x3000 | level, 0x0086, 0x2806, 0x2806, 0x2806].iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x3CD3), (0x2008, 0x3FFF)]).collect()
}

/// RB0 en `level` (0 o 0xFF), VDD de `vdd` voltios (fuente ideal) y una resistencia `ohms` de RB0 a VDD (salida en bajo) o a masa (en alto).
fn run(el: &ElectricalSpec, ch: &Chip, vdd: f64, level: u16, ohms: Option<f64>) -> (CircuitSim, NetId) {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, el, 1);
    let (v, n) = (b.net("VDD"), b.net("RB0N"));
    b.add(Part::Supply { name: "V1".into(), net: v, volts: vdd, ohms: 0.001, ramp: None });
    b.pic_power_datasheet(v, 1.0e6, Case::Typical).pic_pin("RB0", n).unwrap().program(words(level));
    if let Some(r) = ohms {
        b.add(Part::Resistor { name: "RL".into(), a: n, b: if level == 0 { v } else { GND }, ohms: r, tol: 0.0 });
    }
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(4_000_000);
    c.run_until(400 * US);
    (c, n)
}

fn el_with(ch: &Chip, add: &[(&str, Curve)]) -> ElectricalSpec {
    let mut el = ch.el.clone();
    for (k, c) in add {
        el.curves.insert((*k).into(), c.clone());
    }
    el
}

/// Los dos puntos sintéticos del plan: 1 mA con 0,10 V y 2 mA con 0,20 V (resistencia secante de 100 Ω).
fn vol5() -> (&'static str, Curve) {
    ("dc.vol_vs_iol@5.00V", curve("V", &[[1e-3, 0.10], [2e-3, 0.20]]))
}

fn heat_above_core(with_load: &CircuitSim, bare: &CircuitSim) -> f64 {
    with_load.chip_heat_w() - bare.chip_heat_w()
}

#[test]
fn a_calibrated_vol_curve_sets_the_pin_voltage_the_current_and_the_heat_of_the_circuit() {
    let ch = chip();
    let el = el_with(&ch, &[vol5()]);
    // 3 233,333 Ω desde 5 V: con 100 Ω de resistencia secante, 1,5 mA y 0,15 V
    let r = 5.0 / 1.5e-3 - 100.0;
    let (c, n) = run(&el, &ch, 5.0, 0, Some(r));
    let v = c.net_volts("RB0N").unwrap();
    assert!((v - 0.15).abs() < 0.005, "VOL = {v}");
    let i = (5.0 - v) / r;
    assert!((i - 1.5e-3).abs() < 0.03e-3, "{i}");
    let _ = n;
    // coherencia: el calor del driver es V·I (= I²·R), y la corriente que baja el pin es la de la carga
    let (bare, _) = run(&el, &ch, 5.0, 0, None);
    let q = heat_above_core(&c, &bare);
    assert!((q - v * i).abs() < 0.05 * v * i + 2e-6, "calor {q} W contra V·I = {}", v * i);
    // la corriente que el chip baja por VSS crece justo lo que baja el pin
    let di = c.supply_amps().1 - bare.supply_amps().1;
    assert!((di - i).abs() < 0.05e-3, "corriente de VSS +{di} A contra {i} A");
    // sin curva (Thevenin del datasheet) la tensión es otra: la curva importa
    let (c0, _) = run(&ch.el, &ch, 5.0, 0, Some(r));
    let v0 = c0.net_volts("RB0N").unwrap();
    assert!((v0 - v).abs() > 0.05, "con la curva {v} V y sin ella {v0} V");
}

#[test]
fn a_different_curve_gives_a_different_and_still_coherent_answer() {
    let ch = chip();
    let el = el_with(&ch, &[("dc.vol_vs_iol@5.00V", curve("V", &[[1e-3, 0.20], [2e-3, 0.40]]))]);
    // 200 Ω de resistencia secante: I = 5/(3333,33+100)... con la misma carga
    let r = 5.0 / 1.5e-3 - 100.0;
    let (c, _) = run(&el, &ch, 5.0, 0, Some(r));
    let v = c.net_volts("RB0N").unwrap();
    let i = (5.0 - v) / r;
    assert!((v - 200.0 * i).abs() < 0.005, "V = {v}, I = {i}");
    assert!(v > 0.28 && v < 0.32, "{v}");
}

#[test]
fn series_at_different_vdd_are_used_each_at_its_own_supply() {
    let ch = chip();
    let el = el_with(&ch, &[vol5(), ("dc.vol_vs_iol@3.30V", curve("V", &[[1e-3, 0.30], [2e-3, 0.60]]))]);
    let (a, _) = run(&el, &ch, 5.0, 0, Some(3_300.0));
    let (b, _) = run(&el, &ch, 3.3, 0, Some(3_300.0 * 3.3 / 5.0));
    // a 5 V: 100 Ω secantes; a 3,3 V: 300 Ω (misma corriente de carga, distinta caída)
    let (va, vb) = (a.net_volts("RB0N").unwrap(), b.net_volts("RB0N").unwrap());
    assert!(vb > 2.5 * va, "5 V: {va}; 3,3 V: {vb}");
    assert!((va / ((5.0 - va) / 3_300.0) - 100.0).abs() < 2.0, "{va}");
    assert!((vb / ((3.3 - vb) / (3_300.0 * 3.3 / 5.0)) - 300.0).abs() < 6.0, "{vb}");
}

#[test]
fn a_calibrated_voh_curve_is_a_drop_from_vdd_and_carries_the_load_current() {
    let ch = chip();
    let el = el_with(&ch, &[("dc.voh_vs_ioh@5.00V", curve("V_below_VDD", &[[1e-3, 0.05], [6e-3, 0.30]]))]);
    // 50 Ω secantes: con 1 kΩ a masa, I = 5/1050
    let (c, _) = run(&el, &ch, 5.0, 0xFF, Some(1_000.0));
    let v = c.net_volts("RB0N").unwrap();
    let i = v / 1_000.0;
    assert!((5.0 - v - 50.0 * i).abs() < 0.003, "caída {} con {i} A", 5.0 - v);
    let (bare, _) = run(&el, &ch, 5.0, 0xFF, None);
    let q = heat_above_core(&c, &bare);
    assert!((q - (5.0 - v) * i).abs() < 0.06 * (5.0 - v) * i + 2e-6, "calor {q} contra {}", (5.0 - v) * i);
}

#[test]
fn a_chip_without_a_curve_at_this_vdd_keeps_the_datasheet_model() {
    let ch = chip();
    let el = el_with(&ch, &[vol5()]);
    let (a, _) = run(&el, &ch, 4.0, 0, Some(3_000.0));
    let (b, _) = run(&ch.el, &ch, 4.0, 0, Some(3_000.0));
    assert!((a.net_volts("RB0N").unwrap() - b.net_volts("RB0N").unwrap()).abs() < 1e-6, "sin serie a 4 V no cambia nada");
}

/// TRISB = 0, PORTB = 0xFF, y luego `MOVF PORTB,W; MOVWF 0x20` (lo que LEE el chip) y `BSF PORTB,1` (lectura-modificación-escritura), en bucle.
fn read_words(rmw: bool) -> Vec<(u32, u16)> {
    // un retardo de ≈ 0,8 ms entre la escritura y la lectura (DECFSZ de 255 vueltas)
    // RB0 es AN12 y ANSELH vale 0xFF tras el reset: hay que ponerlo en digital para que el buffer lea
    let p: Vec<u16> = vec![0x1683, 0x0186, 0x1703, 0x0189, 0x1283, 0x1303, 0x30FF, 0x0086, 0x30FF, 0x00B0, 0x0BB0, 0x280A, 0x0806, 0x00A0, if rmw { 0x1486 } else { 0x0000 }, 0x280F];
    p.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x3CD3), (0x2008, 0x3FFF)]).collect()
}

fn read_back(ch: &Chip, el: &ElectricalSpec, ohms: f64, rmw: bool) -> (u8, f64, CircuitSim) {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, el, 1);
    let (v, n) = (b.net("VDD"), b.net("RB0N"));
    b.add(Part::Supply { name: "V1".into(), net: v, volts: 5.0, ohms: 0.001, ramp: None });
    b.pic_power_datasheet(v, 1.0e6, Case::Typical).pic_pin("RB0", n).unwrap().program(read_words(rmw));
    b.add(Part::Resistor { name: "RL".into(), a: n, b: GND, ohms, tol: 0.0 });
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(4_000_000);
    c.run_until(3_000 * US);
    (c.sys.bus.peek(0x20), c.net_volts("RB0N").unwrap(), c)
}

#[test]
fn the_firmware_reads_what_the_pin_voltage_says_and_not_what_the_latch_holds() {
    use pyxpic_sim::circuit::DiagKind;
    let ch = chip();
    let el = el_with(&ch, &[("dc.voh_vs_ioh@5.00V", curve("V_below_VDD", &[[1e-3, 0.05], [6e-3, 0.30]]))]);
    // la salida está en 1 (el latch vale 1) en los tres casos
    // 1 kΩ a masa: ≈ 4,9 V, muy por encima de VIH: lee 1
    let (hi, v_hi, c) = read_back(&ch, &el, 1_000.0, true);
    assert!(v_hi > 4.5, "{v_hi}");
    assert_eq!(hi & 1, 1);
    assert!(!c.diagnostics.iter().any(|d| d.kind == DiagKind::IndeterminateInput), "nivel claro, sin diagnóstico");
    // 5 Ω a masa: el pin cae por debajo de VIL aunque el latch valga 1: lee 0 (no el latch)
    let (lo, v_lo, _) = read_back(&ch, &el, 5.0, true);
    assert!(v_lo < 0.8, "{v_lo}");
    assert_eq!(lo & 1, 0, "el MOVF PORTB lee el pin, no el latch");
    // una carga que deja el pin entre VIL y VIH es la zona indeterminada: el simulador lo dice y no impone una verdad física (aquí sin la escritura-modificación-escritura,
    // que escribiría en el latch lo que haya leído)
    let (_, v_mid, c) = read_back(&ch, &el, 20.0, false);
    assert!(v_mid > 0.8 && v_mid < 2.0, "{v_mid}");
    assert!(c.diagnostics.iter().any(|d| d.kind == DiagKind::IndeterminateInput), "{:?}", c.diagnostics.iter().map(|d| d.kind).collect::<Vec<_>>());
}

#[test]
fn a_read_modify_write_copies_what_the_pin_reads_into_the_latch() {
    let ch = chip();
    let el = el_with(&ch, &[("dc.voh_vs_ioh@5.00V", curve("V_below_VDD", &[[1e-3, 0.05], [6e-3, 0.30]]))]);
    // con la carga fuerte, BSF PORTB,1 lee RB0 = 0 y lo escribe en el latch: después el pin queda realmente a 0 V aunque el firmware lo dejó en 1
    let (_, v_rmw, _) = read_back(&ch, &el, 5.0, true);
    let (_, v_plain, _) = read_back(&ch, &el, 5.0, false);
    assert!(v_rmw < 0.01, "{v_rmw}");
    assert!(v_plain > 0.3 && v_plain < 0.8, "{v_plain}: sin RMW el latch sigue en 1 y el pin queda en lo que dice el divisor");
}

#[test]
fn a_curve_with_a_changing_slope_is_solved_to_its_self_consistent_point() {
    let ch = chip();
    // VOL(I) = 0,10 V + 300 Ω·(I − 1 mA): la secante crece con la corriente (100 Ω a 1 mA, ≈ 211 Ω a 2,26 mA)
    let el = el_with(&ch, &[("dc.vol_vs_iol@5.00V", curve("V", &[[1e-3, 0.10], [2e-3, 0.40]]))]);
    let (c, _) = run(&el, &ch, 5.0, 0, Some(2_000.0));
    let v = c.net_volts("RB0N").unwrap();
    // V = −0,2 + 300·I con I = (5 − V)/2000  →  V = 0,4783 V
    assert!((v - 0.4783).abs() < 0.003, "{v}");
}

#[test]
fn working_beyond_the_measured_curve_is_reported_as_an_estimate() {
    use pyxpic_sim::circuit::DiagKind;
    let ch = chip();
    let el = el_with(&ch, &[vol5()]); // medida hasta 2 mA
    let (inside, _) = run(&el, &ch, 5.0, 0, Some(3_000.0)); // ≈ 1,6 mA
    assert!(!inside.diagnostics.iter().any(|d| d.kind == DiagKind::CurveExtrapolated), "{:?}", inside.diagnostics.iter().filter(|d| d.kind == DiagKind::CurveExtrapolated).map(|d| (d.at, d.cause.clone())).collect::<Vec<_>>());
    let (outside, _) = run(&el, &ch, 5.0, 0, Some(500.0)); // ≈ 8 mA
    let d: Vec<_> = outside.diagnostics.iter().filter(|d| d.kind == DiagKind::CurveExtrapolated).collect();
    assert_eq!(d.len(), 1, "{:?}", outside.diagnostics.iter().map(|d| d.kind).collect::<Vec<_>>());
    assert_eq!(d[0].component, "PIC RB0");
    assert!(d[0].cause.contains("estimado"), "{}", d[0].cause);
}
