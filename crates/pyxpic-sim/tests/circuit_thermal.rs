//! M3q: el calor que se queda en el chip (núcleo, drivers y diodos de protección; no lo que entrega a componentes externos), la unión y la cápsula con las resistencias del datasheet
//! y capacidades térmicas estimadas, el enfriamiento, y los avisos de TJ y de potencia. Las capacidades reales llevan segundos o minutos: las pruebas que simulan ciclo a ciclo las
//! reducen con `thermal_capacities` (la dinámica es la misma, con las constantes de tiempo escaladas) y las de capacidades reales usan el modelo térmico solo.
use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::circuit::{CircuitBuilder, CircuitSim, Confidence, DiagKind, NetId, Part, GND};
use pyxpic_sim::consumption::Case;
use pyxpic_sim::thermal::Thermal;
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

const IDLE: [u16; 1] = [0x2800];
const SLEEP: [u16; 2] = [0x0063, 0x2800];
/// PORTB como salida y todo en alto (MOVLW 0xFF; MOVWF PORTB) y un bucle.
const RB0_HIGH: [u16; 8] = [0x1683, 0x0186, 0x1283, 0x30FF, 0x0086, 0x2806, 0x2806, 0x2806];

/// `n` pines de PORTB (RB0..) en cortocircuito a masa a través de 0,1 Ω.
fn shorts(b: &mut CircuitBuilder<'_>, n: usize) {
    for k in 0..n {
        let net = b.net(&format!("RB{k}N"));
        b.add(Part::Resistor { name: format!("SHORT{k}"), a: net, b: GND, ohms: 0.1, tol: 0.0 }).pic_pin(&format!("RB{k}"), net).unwrap();
    }
}

fn at(us: u64) -> SimTime {
    SimTime::from_ns(us as f64 * 1000.0)
}

/// Un chip a 5 V (fuente rígida), EC a `hz`, con el modelo térmico del paquete y esas capacidades (J/K).
fn build(ch: &Chip, package: &str, caps: Option<(f64, f64)>, hz: u64, program: &[u16], extra: impl FnOnce(&mut CircuitBuilder<'_>, NetId)) -> CircuitSim {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.01, ramp: None });
    b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).pic_thermal(package).program(words(program));
    if let Some((d, c)) = caps {
        b.thermal_capacities(d, c);
    }
    extra(&mut b, vdd);
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(hz);
    c
}

/// La resistencia del driver en alto a 5 V de este chip (con la variación de la semilla 1).
fn ch_driver(ch: &Chip) -> f64 {
    let c = build(ch, "PDIP40", None, 4_000_000, &IDLE, |_, _| {});
    c.pin_driver_ohms(true, 5.0) + 0.1
}

fn near(got: f64, want: f64, tol: f64, what: &str) {
    assert!((got - want).abs() <= want.abs() * tol, "{what}: {got} contra {want}");
}

/// Capacidades pequeñas: constantes de tiempo de decenas de µs.
const FAST: Option<(f64, f64)> = Some((1.0e-6, 1.0e-6));

#[test]
fn a_chip_running_normally_settles_at_the_temperature_its_power_and_package_dictate() {
    let ch = chip();
    let mut c = build(&ch, "PDIP40", FAST, 4_000_000, &IDLE, |_, _| {});
    c.run_until(2_000 * US);
    // 4 MHz en EC a 5 V: 0,85 mA (D014) · 5 V = 4,25 mW; nada más disipa (ningún pin conduce)
    near(c.chip_heat_w(), 5.0 * 0.85e-3, 0.02, "potencia");
    // θJA del PDIP de 40 pines: 47,2 °C/W
    near(c.junction_temp_c().unwrap() - 25.0, 4.25e-3 * 47.2, 0.02, "calentamiento");
    // y no sigue subiendo
    let t1 = c.junction_temp_c().unwrap();
    c.run_until(3_000 * US);
    assert!((c.junction_temp_c().unwrap() - t1).abs() < 1e-3);
    // la cápsula queda a Ta + P·(θJA − θJC)
    near(c.thermal().unwrap().case_c() - 25.0, 4.25e-3 * (47.2 - 24.7), 0.03, "cápsula");
}

#[test]
fn the_package_sets_the_thermal_response() {
    let ch = chip();
    let rise = |pkg: &str| {
        let mut c = build(&ch, pkg, FAST, 20_000_000, &IDLE, |_, _| {});
        c.run_until(1_000 * US);
        (c.junction_temp_c().unwrap() - 25.0, c.chip_heat_w())
    };
    let (pdip, p1) = rise("PDIP40");
    let (qfn, p2) = rise("QFN44");
    let (tqfp, p3) = rise("TQFP44");
    // la misma potencia en los tres
    near(p2, p1, 0.001, "QFN");
    near(p3, p1, 0.001, "TQFP");
    near(pdip, p1 * 47.2, 0.03, "PDIP40");
    near(qfn, p1 * 24.4, 0.03, "QFN44");
    near(tqfp, p1 * 45.8, 0.03, "TQFP44");
    // y con las capacidades por omisión (estimadas) el calentamiento de la cápsula es más lento cuanto más masa tiene: ver pruebas del modelo
}

#[test]
fn a_short_circuit_heats_in_proportion_to_the_energy_it_dissipates() {
    let ch = chip();
    // RB0 en alto contra masa a través de 0,1 Ω: toda la tensión cae en el driver (I²·r dentro del chip)
    let heat = |us: u64| {
        let mut c = build(&ch, "PDIP40", None, 4_000_000, &RB0_HIGH, |b, _| shorts(b, 1));
        c.run_until(20 * US);
        let (t0, e0) = (c.junction_temp_c().unwrap(), c.thermal().unwrap().energy_j);
        c.run_until((20 + us) * US);
        let th = c.thermal().unwrap();
        (c.junction_temp_c().unwrap() - t0, th.energy_j - e0, c.chip_heat_w())
    };
    let (d1, e1, p) = heat(100);
    let (d2, e2, _) = heat(400);
    // el driver disipa I²·r ≈ V²/r (r del driver en alto, cientos de ohmios): de 0,1 a 0,2 W
    near(p, 25.0 / ch_driver(&ch), 0.1, "potencia del cortocircuito");
    near(e2 / e1, 4.0, 0.03, "energía");
    // con las capacidades por omisión (unión de 5 mJ/K) un pulso mucho más corto que su constante de tiempo calienta E/C_unión, salvo lo que ya cedió a la cápsula
    near(d1, e1 / 0.005, 0.08, "100 µs");
    near(d2 / d1, 4.0, 0.08, "proporción de la subida");
}

#[test]
fn a_sustained_short_heats_progressively_and_warns_without_inventing_a_shutdown() {
    let ch = chip();
    // los ocho pines de PORTB en cortocircuito: ≈ 1,1 W en los drivers
    let mut c = build(&ch, "PDIP40", FAST, 4_000_000, &RB0_HIGH, |b, _| shorts(b, 8));
    // ambiente en el límite de funcionamiento (125 °C): con ≈1 W y 47,2 °C/W la unión sobrepasa los 150 °C
    c.sys.analog.temp_c = 125.0;
    let mut prev = 125.0;
    for k in 1..=10u64 {
        c.run_until(k * 20 * US);
        let tj = c.junction_temp_c().unwrap();
        assert!(tj >= prev - 1e-9, "no baja mientras se calienta: {tj} tras {prev}");
        prev = tj;
    }
    c.run_until(3_000 * US);
    let tj = c.junction_temp_c().unwrap();
    assert!(tj > 150.0, "{tj}");
    let kinds: Vec<DiagKind> = c.diagnostics.iter().map(|d| d.kind).collect();
    assert!(kinds.contains(&DiagKind::JunctionOverTemp), "{:?}", c.diagnostics);
    assert!(kinds.contains(&DiagKind::PowerDissipation), "{:?}", c.diagnostics);
    assert!(kinds.contains(&DiagKind::ThermalExposure), "{:?}", c.diagnostics);
    assert!(c.thermal().unwrap().seconds_over_tj > 1e-3);
    // el PIC no se apaga por temperatura: sigue ejecutando y sin reset
    assert!(!c.sys.in_reset() && !c.sys.cpu.halted);
    let w = c.diagnostics.iter().find(|d| d.kind == DiagKind::JunctionOverTemp).unwrap();
    assert!(w.cause.contains("no tiene apagado térmico"), "{}", w.cause);
}

#[test]
fn repeated_overloads_accumulate_heat_when_the_cooling_is_not_enough() {
    let ch = chip();
    // una carga de 25 mA a masa en RB0 (driver en alto, ≈ 0,1 W en el driver), 20 µs sí y 60 µs no: el periodo de 80 µs es corto frente a la constante de la cápsula (2,25 ms)
    let run = |period_us: u64, on_us: u64| {
        let mut c = build(&ch, "PDIP40", Some((1.0e-6, 1.0e-4)), 4_000_000, &RB0_HIGH, |b, _| {
            let n = b.net("RB0N");
            let mut steps = Vec::new();
            for k in 0..60u64 {
                steps.push((at(20 + k * period_us), 0.025));
                steps.push((at(20 + k * period_us + on_us), 0.0));
            }
            b.add(Part::Load { name: "L".into(), net: n, steps }).pic_pin("RB0", n).unwrap();
        });
        let mut case = Vec::new();
        for k in 1..=6u64 {
            c.run_until(k * 8 * period_us * US);
            case.push(c.thermal().unwrap().case_c());
        }
        (case, c.thermal().unwrap().peak_tj_c)
    };
    let (acc, peak_acc) = run(80, 20);
    // la cápsula sube pulso tras pulso
    for w in acc.windows(2) {
        assert!(w[1] > w[0] + 1e-4, "{acc:?}");
    }
    // con el mismo pulso pero el doble de reposo se acumula menos
    let (slow, peak_slow) = run(400, 20);
    assert!(acc.last().unwrap() - 25.0 > 2.0 * (slow.last().unwrap() - 25.0), "{acc:?} contra {slow:?}");
    assert!(peak_acc > peak_slow);
}

#[test]
fn without_power_the_chip_cools_gradually_and_keeps_its_state_through_reset() {
    let ch = chip();
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 0.0, ohms: 0.01, ramp: None });
    b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).pic_thermal("PDIP40").thermal_capacities(1.0e-9, 1.0e-6).thermal_soak(100.0).program(words(&IDLE));
    let mut c = b.build().unwrap();
    let mut prev = 100.0;
    for k in 1..=8u64 {
        c.run_until(k * 25 * US);
        let tj = c.junction_temp_c().unwrap();
        assert!(tj < prev, "enfría: {tj} tras {prev}");
        prev = tj;
    }
    assert_eq!(c.chip_heat_w(), 0.0);
    // sin alimentación no se queda en el ambiente de golpe ni se reinicia el estado térmico: tras 200 µs aún está por encima, siguiendo e^{-t/(C_cápsula·(θJA − θJC))} (la unión casi no tiene masa)
    let tau: f64 = 1.0e-6 * (47.2 - 24.7);
    near(c.junction_temp_c().unwrap() - 25.0, 75.0 * (-200e-6 / tau).exp(), 0.1, "enfriamiento");
    c.run_until(600 * US);
    assert!(c.junction_temp_c().unwrap() < 25.1);
}

#[test]
fn sleeping_cuts_the_dissipation_and_the_chip_cools_accordingly() {
    let ch = chip();
    let run = |program: &[u16]| {
        let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
        let vdd = b.net("VDD");
        b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.01, ramp: None });
        b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).pic_thermal("PDIP40").thermal_capacities(1.0e-6, 1.0e-6).thermal_soak(60.0).program(words(program));
        let mut c = b.build().unwrap();
        c.sys.set_clock_hz(20_000_000);
        c.run_until(1_000 * US);
        (c.junction_temp_c().unwrap(), c.chip_heat_w())
    };
    let (t_run, p_run) = run(&IDLE);
    let (t_sleep, p_sleep) = run(&SLEEP);
    // 20 MHz en EC: 3,10 mA · 5 V = 15,5 mW; en SLEEP 0,35 µA · 5 V
    near(p_run, 15.5e-3, 0.03, "ejecutando");
    near(p_sleep, 0.35e-6 * 5.0, 0.05, "en SLEEP");
    // los dos enfrían hacia 25 °C, el que duerme algo más: la diferencia es la que da P·θJA
    assert!(t_sleep < t_run);
    near(t_run - t_sleep, (p_run - p_sleep) * 47.2, 0.1, "diferencia");
}

#[test]
fn the_heat_is_what_stays_in_the_chip_and_not_what_it_delivers_to_the_outside() {
    let ch = chip();
    // RB0 en alto sobre 1 kΩ a masa: ≈ 5 mA y 25 mW en la resistencia externa
    let mut c = build(&ch, "PDIP40", FAST, 4_000_000, &RB0_HIGH, |b, _| {
        let n = b.net("RB0N");
        b.add(Part::Resistor { name: "R".into(), a: n, b: GND, ohms: 1000.0, tol: 0.0 }).pic_pin("RB0", n).unwrap();
    });
    c.run_until(200 * US);
    let r = c.pin_driver_ohms(true, 5.0);
    let i = 5.0 / (1000.0 + r);
    let core = 5.0 * c.chip_current().unwrap().0;
    near(c.chip_heat_w() - core, i * i * r, 0.05, "calor del driver");
    // la potencia que sale al circuito (I²·1 kΩ ≈ 25 mW) es mucho mayor y no es calor del chip
    assert!(i * i * 1000.0 > 4.0 * (c.chip_heat_w() - core));
}

#[test]
fn the_power_down_current_follows_the_junction_not_the_ambient() {
    let ch = chip();
    let mk = |thermal: bool| {
        let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
        let vdd = b.net("VDD");
        b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.01, ramp: None });
        b.pic_power_datasheet(vdd, 1.0e6, Case::Maximum).program(words(&SLEEP));
        if thermal {
            // capacidades enormes: la unión no se mueve de los 105 °C en la prueba
            b.pic_thermal("PDIP40").thermal_capacities(1.0e3, 1.0e3).thermal_soak(105.0);
        }
        let mut c = b.build().unwrap();
        c.run_until(100 * US);
        c.chip_current().unwrap().0
    };
    // sin modelo térmico manda el ambiente (25 °C: 1,8 µA); con él, la unión a 105 °C: 1,8 µA · (15/1,8)^0,5
    near(mk(false), 1.8e-6, 0.03, "ambiente");
    near(mk(true), 1.8e-6 * (15.0f64 / 1.8).sqrt(), 0.03, "unión");
}

#[test]
fn thermal_parameters_without_manufacturer_backing_are_declared() {
    let ch = chip();
    let c = build(&ch, "TQFP44", None, 4_000_000, &IDLE, |_, _| {});
    let th = c.thermal().unwrap();
    assert_eq!(th.capacity_confidence, Confidence::Estimated);
    let mut c = c;
    c.run_until(10 * US);
    let d = c.diagnostics.iter().find(|d| d.kind == DiagKind::EstimatedThermal).expect("aviso de parámetros térmicos estimados");
    assert!(d.cause.contains("no son datos del fabricante") && d.cause.contains("θJA"), "{}", d.cause);
    // un paquete sin datos en electrical.json se rechaza, no se inventa
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.01, ramp: None });
    b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).pic_thermal("BGA99").program(words(&IDLE));
    assert!(b.build().err().unwrap().contains("thermal.theta_ja.bga99"));
}

#[test]
fn the_thermal_solution_does_not_depend_on_the_step_and_reaches_the_steady_state() {
    let ch = chip();
    let mk = || Thermal::from_spec(&ch.el, "PDIP40", None, 25.0).unwrap();
    let (mut a, mut b) = (mk(), mk());
    a.advance(25.0, 0.5, 30.0);
    for _ in 0..3000 {
        b.advance(25.0, 0.5, 0.01);
    }
    near(a.junction_c(), b.junction_c(), 1e-9, "unión");
    near(a.case_c(), b.case_c(), 1e-9, "cápsula");
    // al final: Ta + P·θJA y Ta + P·(θJA − θJC)
    let mut s = mk();
    s.advance(25.0, 0.5, 5000.0);
    near(s.junction_c(), 25.0 + 0.5 * 47.2, 1e-6, "unión estacionaria");
    near(s.case_c(), 25.0 + 0.5 * (47.2 - 24.7), 1e-6, "cápsula estacionaria");
    near(s.energy_j, 0.5 * 5000.0, 1e-9, "energía");
    // PDER = (TJ − TA)/θJA y límite = la menor entre la absoluta (0,8 W) y la derrateada
    near(s.derated_power_w(25.0), 125.0 / 47.2, 1e-9, "PDER");
    near(s.power_limit_w(25.0), 0.8, 1e-9, "límite a 25 °C");
    near(s.power_limit_w(125.0), 25.0 / 47.2, 1e-9, "límite a 125 °C");
}

#[test]
fn packages_with_more_mass_and_resistance_respond_more_slowly() {
    let ch = chip();
    // 0,5 W durante 10 s con las capacidades por omisión: la cápsula del QFN (ligera, 4,4 °C/W hacia el ambiente) ya está en régimen y la del PDIP40 (≈ 4,5 J/K · 22,5 °C/W ≈ 100 s) apenas empieza
    let frac = |pkg: &str| {
        let mut t = Thermal::from_spec(&ch.el, pkg, None, 25.0).unwrap();
        let ss = 0.5 * (t.theta_ja - t.theta_jc);
        t.advance(25.0, 0.5, 10.0);
        (t.case_c() - 25.0) / ss
    };
    assert!(frac("QFN44") > 0.99, "{}", frac("QFN44"));
    assert!(frac("PDIP40") < 0.25, "{}", frac("PDIP40"));
    assert!(frac("TQFP44") > frac("PDIP40") && frac("TQFP44") < frac("QFN44"));
}

#[test]
fn a_pulse_shorter_than_the_junction_time_constant_is_not_sustained_dissipation() {
    let ch = chip();
    // ocho pines en cortocircuito (≈ 1,1 W) a 125 °C de ambiente durante 100 µs con las capacidades por omisión (unión de 5 mJ/K, constante de 120 ms): la potencia supera la admisible
    // un instante, pero no de forma sostenida, y la unión apenas sube (≈ 0,02 °C... ≈ E/C = 22 mJ por 5 mJ/K, menos de 150 °C)
    let mut c = build(&ch, "PDIP40", None, 4_000_000, &RB0_HIGH, |b, _| shorts(b, 8));
    c.sys.analog.temp_c = 125.0;
    c.run_until(150 * US);
    assert!(c.chip_heat_w() > c.thermal().unwrap().power_limit_w(125.0));
    assert!(c.thermal().unwrap().sustained_power_w() < 0.01 * c.chip_heat_w());
    assert!(!c.diagnostics.iter().any(|d| matches!(d.kind, DiagKind::PowerDissipation | DiagKind::JunctionOverTemp)), "{:?}", c.diagnostics);
}

#[test]
fn the_peak_junction_temperature_is_kept_after_the_chip_cools() {
    let ch = chip();
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 0.0, ohms: 0.01, ramp: None });
    b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).pic_thermal("PDIP40").thermal_capacities(1.0e-9, 1.0e-6).thermal_soak(100.0).program(words(&IDLE));
    let mut c = b.build().unwrap();
    c.run_until(300 * US);
    assert!(c.junction_temp_c().unwrap() < 30.0);
    near(c.thermal().unwrap().peak_tj_c, 100.0, 1e-9, "máximo");
}

#[test]
fn the_protection_diodes_dissipate_their_drop_times_their_current_inside_the_chip() {
    let ch = chip();
    // un pin de entrada (RB0, sin programa que lo maneje) empujado por una fuente de 7 V a través de 100 Ω (por encima de VDD) y otro por -2 V (por debajo de masa)
    for (volts, label) in [(7.0, "diodo a VDD"), (-2.0, "diodo a masa")] {
        let mut c = build(&ch, "PDIP40", FAST, 4_000_000, &IDLE, |b, _| {
            let n = b.net("RB0N");
            b.add(Part::Supply { name: "V2".into(), net: n, volts, ohms: 100.0, ramp: None }).pic_pin("RB0", n).unwrap();
        });
        c.run_until(200 * US);
        let vp = c.net_volts("RB0N").unwrap();
        let i = (volts - vp).abs() / 100.0;
        let drop = if volts > 5.0 { vp - 5.0 } else { -vp };
        assert!(i > 5e-3 && drop > 0.5, "{label}: {i} A, {drop} V");
        let core = 5.0 * c.chip_current().unwrap().0;
        near(c.chip_heat_w() - core, i * drop, 0.05, label);
    }
}

#[test]
fn the_adc_acquisition_requirement_uses_the_junction_temperature() {
    let ch = chip();
    // ADCON0 = 0x01 (ADON, canal 0) y, tras `k` NOP, GO: con la unión a 105 °C el condensador pide 0,05 µs/°C · 80 °C = 4 µs más que a 25 °C aunque el ambiente sea el mismo
    let warns = |k: usize, soak: f64| {
        let mut p = vec![0x3001, 0x009F];
        p.extend(std::iter::repeat(0x0000).take(k));
        p.extend([0x149F, 0x2800 | (p.len() as u16 + 1)]);
        let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
        let vdd = b.net("VDD");
        b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.01, ramp: None });
        b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).pic_thermal("PDIP40").thermal_capacities(1.0e3, 1.0e3).thermal_soak(soak).program(words(&p));
        let mut c = b.build().unwrap();
        c.sys.set_clock_hz(4_000_000);
        c.run_until(300 * US);
        c.sys.warnings.iter().any(|w| w.contains("adquisición"))
    };
    let window: Vec<usize> = (0..40).filter(|&k| !warns(k, 25.0) && warns(k, 105.0)).collect();
    assert_eq!(window, vec![2, 3, 4, 5], "4 µs de ventana a 1 µs por ciclo");
    // con poca espera avisa en los dos y con mucha en ninguno
    assert!(warns(0, 25.0) && warns(0, 105.0) && !warns(30, 25.0) && !warns(30, 105.0));
}

#[test]
fn the_time_above_tj_does_not_depend_on_the_step_even_when_the_crossing_is_inside_a_step() {
    let ch = chip();
    let run = |dt: f64| {
        let mut t = Thermal::from_spec(&ch.el, "PDIP40", Some((0.01, 0.5)), 25.0).unwrap();
        let n = (60.0 / dt).round() as usize;
        for _ in 0..n {
            t.advance(25.0, 3.5, dt);
        }
        t.seconds_over_tj
    };
    // 3,5 W: la unión tiende a 190 °C y cruza 150 °C hacia los 12 s; con pasos de 0,01, 1 y 20 s sale lo mismo (el paso de 20 s tiene el cruce a mitad)
    let fine = run(0.01);
    assert!(fine > 5.0 && fine < 55.0, "{fine}");
    near(run(1.0), fine, 1e-3, "paso de 1 s");
    near(run(20.0), fine, 1e-3, "paso de 20 s");
    near(run(30.0), fine, 1e-3, "paso de 30 s");
}

#[test]
fn a_cooling_chip_stops_counting_exposure_at_the_crossing() {
    let ch = chip();
    let run = |dt: f64| {
        let mut t = Thermal::from_spec(&ch.el, "PDIP40", Some((0.01, 0.5)), 25.0).unwrap();
        t.soak(200.0);
        for _ in 0..(40.0 / dt).round() as usize {
            t.advance(25.0, 0.0, dt);
        }
        t.seconds_over_tj
    };
    let fine = run(0.01);
    assert!(fine > 1.0 && fine < 39.0, "{fine}");
    near(run(20.0), fine, 1e-3, "paso de 20 s");
}
