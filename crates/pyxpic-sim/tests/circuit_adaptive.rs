//! M3n: resolución temporal adaptativa. El tiempo eléctrico de la red sale de su propio reloj, no del ciclo de instrucción: un mismo circuito analógico con los mismos estímulos
//! evoluciona igual a 1 MHz que a 20 MHz; los transitorios más cortos que un ciclo se ven; los cruces de umbral llevan su hora dentro del ciclo.
use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::circuit::{CircuitBuilder, CircuitSim, DiagKind, NetId, Part, GND};
use pyxpic_sim::stress::StressKind;
use pyxpic_sim::time::SimTime;

const US: u64 = 1_000_000;
const NS: u64 = 1_000;
const FREQS: [u64; 5] = [1_000_000, 4_000_000, 8_000_000, 16_000_000, 20_000_000];

struct Chip {
    pack: DevicePack,
    sim: SimRegisters,
    el: ElectricalSpec,
}

fn chip() -> Chip {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    Chip { pack: DevicePack::load(&dir).unwrap(), sim: SimRegisters::load(&dir).unwrap(), el: ElectricalSpec::load(&dir).unwrap() }
}

/// Reloj externo (EC) con el BOR apagado: la frecuencia la pone la prueba.
fn words(p: &[u16]) -> Vec<(u32, u16)> {
    p.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x3CD3), (0x2008, 0x3FFF)]).collect()
}

fn at(ns: u64) -> SimTime {
    SimTime::ZERO.plus_ps(ns * NS)
}

fn r(name: &str, a: NetId, b: NetId, ohms: f64) -> Part {
    Part::Resistor { name: name.into(), a, b, ohms, tol: 0.0 }
}

fn supply(name: &str, net: NetId, volts: f64, ohms: f64) -> Part {
    Part::Supply { name: name.into(), net, volts, ohms, ramp: None }
}

fn base(ch: &Chip) -> (CircuitBuilder<'_>, NetId) {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.add(supply("V1", vdd, 5.0, 0.2));
    b.pic_power(vdd, 0.003, 1.0e6);
    (b, vdd)
}

/// 500 NOP y vuelta a empezar.
fn nops() -> Vec<u16> {
    let mut p = vec![0u16; 500];
    p.push(0x2800);
    p
}

/// Un pulso (ns) sobre una fuente con flancos de 5 ns, empezando a `start_ns`.
fn pulse(name: &str, net: NetId, volts: f64, start_ns: u64, width_ns: u64) -> Part {
    Part::Supply {
        name: name.into(),
        net,
        volts: 0.0,
        ohms: 50.0,
        ramp: Some(vec![(at(0), 0.0), (at(start_ns), 0.0), (at(start_ns + 5), volts), (at(start_ns + 5 + width_ns), volts), (at(start_ns + 10 + width_ns), 0.0)]),
    }
}

/// OPTION con T0CS = 1 (BSF RP0; MOVLW 0x28; MOVWF OPTION; BCF RP0), luego NOP.
fn t0cki_program() -> Vec<u16> {
    let mut p = vec![0x1683, 0x3028, 0x0081, 0x1283];
    p.extend(std::iter::repeat(0u16).take(400));
    p.push(0x2800 | 4);
    p
}

fn t0cki_circuit<'a>(ch: &'a Chip, hz: u64, width_ns: u64, start_ns: u64) -> CircuitSim {
    let (mut b, _) = base(ch);
    let net = b.net("T0_NET");
    b.add(pulse("GEN", net, 5.0, start_ns, width_ns));
    b.pic_pin("RA4", net).unwrap().program(words(&t0cki_program()));
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(hz);
    c
}

#[test]
fn a_pulse_shorter_than_an_instruction_cycle_is_counted_and_judged_against_the_datasheet_at_every_clock() {
    let ch = chip();
    for hz in FREQS {
        // 40 ns de ancho: menos que un ciclo de cualquiera de las cinco frecuencias, y por debajo de 0,5·TCY + 20 ns en todas
        let mut c = t0cki_circuit(&ch, hz, 40, 30_000);
        c.run_until(60 * US);
        assert_eq!(c.sys.bus.peek(0x01), 1, "{hz} Hz: Timer0 cuenta un pulso de 40 ns aunque empiece y acabe dentro de una instrucción");
        let d = c.diagnostics.iter().find(|d| d.kind == DiagKind::ClockPulse).unwrap_or_else(|| panic!("{hz} Hz: {:?}", c.diagnostics));
        assert!(d.cause.contains("pulso alto") && d.cause.contains("parámetros 40, 41 y 42"), "{}", d.cause);
        assert_eq!(d.net.as_deref(), Some("T0_NET"));
        // un pulso ancho (3 µs) cumple el mínimo de cualquier reloj (el mayor es 2 020 ns a 1 MHz) y no avisa de ancho
        let mut ok = t0cki_circuit(&ch, hz, 3_000, 30_000);
        ok.run_until(60 * US);
        assert_eq!(ok.sys.bus.peek(0x01), 1, "{hz} Hz");
        assert!(!ok.diagnostics.iter().any(|d| d.kind == DiagKind::ClockPulse), "{hz} Hz: {:?}", ok.diagnostics);
    }
}

#[test]
fn a_brief_overvoltage_spike_on_vdd_is_caught_even_when_it_ends_inside_an_instruction() {
    let ch = chip();
    for hz in [1_000_000u64, 20_000_000] {
        let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
        let vdd = b.net("VDD");
        // 30 ns a 7 V sobre 5 V (máximo absoluto 6,5 V) con la fuente de 0,2 Ω
        b.add(Part::Supply {
            name: "V1".into(),
            net: vdd,
            volts: 5.0,
            ohms: 0.2,
            ramp: Some(vec![(at(0), 5.0), (at(10_100), 5.0), (at(10_105), 7.0), (at(10_135), 7.0), (at(10_140), 5.0)]),
        });
        b.pic_power(vdd, 0.003, 1.0e6).program(words(&nops()));
        let mut c = b.build().unwrap();
        c.sys.set_clock_hz(hz);
        c.run_until(30 * US);
        assert!(c.diagnostics.iter().any(|d| d.kind == DiagKind::Stress(StressKind::VddRange)), "{hz} Hz: {:?}", c.diagnostics);
        // sin el pico no hay aviso de rango
        let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
        let vdd = b.net("VDD");
        b.add(supply("V1", vdd, 5.0, 0.2));
        b.pic_power(vdd, 0.003, 1.0e6).program(words(&nops()));
        let mut c = b.build().unwrap();
        c.sys.set_clock_hz(hz);
        c.run_until(30 * US);
        assert!(!c.diagnostics.iter().any(|d| d.kind == DiagKind::Stress(StressKind::VddRange)), "{hz} Hz: {:?}", c.diagnostics);
    }
}

/// 10 kΩ y 1 nF desde una fuente de 5 V, con el chip corriendo a `hz`.
fn rc(ch: &Chip, hz: u64) -> CircuitSim {
    let (mut b, _) = base(ch);
    let (src, n) = (b.net("SRC"), b.net("N"));
    b.add(supply("VS", src, 5.0, 0.0)).add(r("R", src, n, 10_000.0));
    b.add(Part::Capacitor { name: "C".into(), a: n, b: GND, farads: 1e-9, esr: 0.0 });
    b.pic_pin("RD0", n).unwrap().program(words(&nops()));
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(hz);
    c
}

#[test]
fn the_same_analog_circuit_evolves_the_same_at_every_clock() {
    let ch = chip();
    // la tensión del condensador a la misma hora real, a cada frecuencia, contra la solución analítica y entre sí
    let mut seen = Vec::new();
    for hz in FREQS {
        let mut c = rc(&ch, hz);
        let tau = 10_000.0 * (1e-9 + c.pin_cap_f());
        let mut worst = 0.0f64;
        for k in 1..=8u64 {
            c.run_until(k * 6 * US);
            let t = c.sys.cpu.time.ps() as f64 * 1e-12;
            let exact = 5.0 * (1.0 - (-t / tau).exp());
            worst = worst.max((c.net_volts("N").unwrap() - exact).abs() / exact);
        }
        assert!(worst < 0.01, "{hz} Hz: error máximo {worst:.5}");
        seen.push(worst);
    }
    let (lo, hi) = (seen.iter().cloned().fold(f64::MAX, f64::min), seen.iter().cloned().fold(f64::MIN, f64::max));
    assert!(hi - lo < 0.006, "{seen:?}");
}

#[test]
fn a_stable_network_costs_one_solve_per_cycle_and_an_edge_costs_the_same_at_every_clock() {
    let ch = chip();
    // red estable (solo resistencias): un cálculo por ciclo, sin pasos diminutos
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let (vdd, n) = (b.net("VDD"), b.net("N"));
    b.add(supply("V1", vdd, 5.0, 0.2)).add(r("R1", vdd, n, 10_000.0)).add(r("R2", n, GND, 10_000.0));
    b.pic_power(vdd, 0.003, 1.0e6).pic_pin("RD0", n).unwrap().program(words(&nops()));
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(4_000_000);
    c.run_until(2_000 * US);
    let cycles = c.sys.cpu.cycles;
    // arranque (pin cap y condensadores de cero): unos pocos centenares como mucho; después, uno por ciclo
    let early = c.substeps;
    c.run_until(4_000 * US);
    let per_cycle = (c.substeps - early) as f64 / (c.sys.cpu.cycles - cycles) as f64;
    assert!(per_cycle < 1.05, "una red estable cuesta un cálculo por ciclo: {per_cycle}");
    // un flanco RC cuesta lo mismo a 1 MHz que a 20 MHz (sumando los ciclos aparte)
    let costs: Vec<f64> = FREQS
        .iter()
        .map(|&hz| {
            let mut c = rc(&ch, hz);
            c.run_until(150 * US);
            c.substeps as f64 - c.sys.cpu.cycles as f64
        })
        .collect();
    let (lo, hi) = (costs.iter().cloned().fold(f64::MAX, f64::min), costs.iter().cloned().fold(f64::MIN, f64::max));
    assert!(hi < 1_500.0 && hi < 2.0 * lo.max(100.0), "coste de un flanco por frecuencia: {costs:?}");
}

#[test]
fn the_network_stays_continuous_while_the_chip_sleeps_and_across_its_reset() {
    let ch = chip();
    // dormido: SLEEP y nada más (WDT apagado)
    let (mut b, _) = base(&ch);
    let (src, n) = (b.net("SRC"), b.net("N"));
    b.add(supply("VS", src, 5.0, 0.0)).add(r("R", src, n, 10_000.0));
    b.add(Part::Capacitor { name: "C".into(), a: n, b: GND, farads: 1e-9, esr: 0.0 });
    b.pic_pin("RD0", n).unwrap().program(words(&[0x0063, 0x2800]));
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(4_000_000);
    let tau = 10_000.0 * (1e-9 + c.pin_cap_f());
    for k in 1..=6u64 {
        c.run_until(k * 5 * US);
        let t = c.sys.cpu.time.ps() as f64 * 1e-12;
        let exact = 5.0 * (1.0 - (-t / tau).exp());
        assert!(c.sys.cpu.halted, "duerme");
        assert!((c.net_volts("N").unwrap() - exact).abs() / exact < 0.01, "dormido a {t:e}: {} contra {exact}", c.net_volts("N").unwrap());
    }
    // en reset: el chip arranca tarde (VDD sube a los 40 µs) y el RC de otra fuente sigue su curva
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let (vdd, src, n) = (b.net("VDD"), b.net("SRC"), b.net("N"));
    b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.2, ramp: Some(vec![(at(0), 0.0), (at(40_000), 0.0), (at(40_050), 5.0)]) });
    b.add(supply("VS", src, 5.0, 0.0)).add(r("R", src, n, 10_000.0));
    b.add(Part::Capacitor { name: "C".into(), a: n, b: GND, farads: 1e-9, esr: 0.0 });
    b.pic_power(vdd, 0.003, 1.0e6).program(words(&nops()));
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(4_000_000);
    let mut was_reset = false;
    for k in 1..=8u64 {
        c.run_until(k * 10 * US);
        was_reset |= c.sys.in_reset();
        let t = c.sys.cpu.time.ps() as f64 * 1e-12;
        let exact = 5.0 * (1.0 - (-t / (10_000.0 * 1e-9)).exp());
        assert!((c.net_volts("N").unwrap() - exact).abs() / exact < 0.01, "a {t:e}: {} contra {exact}", c.net_volts("N").unwrap());
    }
    assert!(was_reset, "el chip estuvo en reset al principio");
}

#[test]
fn simultaneous_events_give_a_deterministic_and_physically_coherent_result() {
    let ch = chip();
    // un escalón de carga, dos puntos de rampa (uno de ellos con un salto de 1 ps) y una frontera de ciclo coinciden a las 10 µs
    let build = |hz: u64| {
        let (mut b, vdd) = base(&ch);
        let (n, m) = (b.net("N"), b.net("M"));
        b.add(Part::Load { name: "L".into(), net: vdd, steps: vec![(at(10_000), 0.05), (at(20_000), 0.0)] });
        b.add(Part::Supply { name: "GEN".into(), net: m, volts: 0.0, ohms: 1_000.0, ramp: Some(vec![(at(0), 0.0), (at(10_000), 0.0), (at(10_000).plus_ps(1), 3.0), (at(60_000), 3.0)]) });
        b.add(r("R", m, n, 1_000.0));
        b.add(Part::Capacitor { name: "C".into(), a: n, b: GND, farads: 1e-9, esr: 0.0 });
        b.program(words(&nops()));
        let mut c = b.build().unwrap();
        c.sys.set_clock_hz(hz);
        c.run_until(40 * US);
        c
    };
    for hz in FREQS {
        let (a, b) = (build(hz), build(hz));
        assert_eq!(a.net_volts("N"), b.net_volts("N"), "{hz} Hz: determinista");
        assert_eq!(a.net_volts("VDD"), b.net_volts("VDD"));
        assert_eq!(a.diagnostics, b.diagnostics);
        assert_eq!(a.substeps, b.substeps);
        // coherente: 30 µs después del salto (τ = 2 µs) el nodo está en los 3 V del generador, sin un solo paso de retraso ni adelanto
        let v = a.net_volts("N").unwrap();
        assert!((v - 3.0).abs() < 0.01, "{hz} Hz: {v}");
    }
}

#[test]
fn the_pulse_width_is_judged_from_the_interpolated_threshold_crossings_and_not_from_the_cycle_grid() {
    let ch = chip();
    // el ancho entre los cruces de VIH (rising) y VIL (falling) es la parte plana más 5 ns de los flancos de 5 ns
    for (hz, min_ns) in [(4_000_000u64, 520u64), (20_000_000, 120)] {
        let flagged = |top_ns: u64| {
            let mut c = t0cki_circuit(&ch, hz, top_ns, 30_000);
            c.run_until(60 * US);
            c.diagnostics.iter().any(|d| d.kind == DiagKind::ClockPulse && d.component.ends_with("ancho"))
        };
        assert!(flagged(min_ns - 40), "{hz} Hz: {} ns de parte plana quedan por debajo de {min_ns} ns", min_ns - 40);
        assert!(!flagged(min_ns + 20), "{hz} Hz: {} ns de parte plana superan {min_ns} ns", min_ns + 20);
    }
}

/// El chip sube RD0 (BSF PORTD,0) tras unos NOP y lo lleva por 10 kΩ a un condensador de 1 nF: la curva del condensador parte del flanco del puerto.
fn driven_rc(ch: &Chip, hz: u64, nops_before: usize) -> CircuitSim {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let (vdd, p, x) = (b.net("VDD"), b.net("P"), b.net("X"));
    b.add(supply("V1", vdd, 5.0, 0.2)).add(r("R", p, x, 10_000.0));
    b.add(Part::Capacitor { name: "C".into(), a: x, b: GND, farads: 1e-9, esr: 0.0 });
    // BSF RP0; BCF TRISD,0; BCF RP0; NOP...; BSF PORTD,0; NOP...; GOTO
    let mut prog = vec![0x1683, 0x1008, 0x1283];
    prog.extend(std::iter::repeat(0u16).take(nops_before));
    prog.push(0x1408);
    prog.extend(std::iter::repeat(0u16).take(300));
    prog.push(0x2800 | (prog.len() as u16));
    b.pic_power(vdd, 0.003, 1.0e6).pic_pin("RD0", p).unwrap().program(words(&prog));
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(hz);
    c
}

#[test]
fn an_edge_of_the_chip_into_an_rc_follows_the_analytic_curve_from_the_first_nanosecond_at_every_clock() {
    let ch = chip();
    let idx = pyxpic_sim::lines::pin_index('D', 0);
    for hz in FREQS {
        // distintos desfases del flanco dentro del ciclo (el número de NOP cambia con la frecuencia para que caiga a la misma hora)
        for nops in [10usize, 11, 12] {
            let mut c = driven_rc(&ch, hz, nops);
            let tau = (10_000.0 + c.pin_driver_ohms(true, 5.0)) * 1e-9;
            let mut edge: Option<SimTime> = None;
            let mut worst = 0.0f64;
            let mut checked = 0;
            while c.sys.cpu.time.ps() < 400 * US {
                c.step();
                if edge.is_none() {
                    edge = c.sys.lines.pin_out.get(idx).and_then(|w| w.iter().find(|e| e.1 == Some(true)).map(|e| e.0));
                }
                if let Some(e) = edge {
                    let dt = c.sys.cpu.time.ps().saturating_sub(e.ps()) as f64 * 1e-12;
                    // entre 0,2 y 4 τ tras el flanco: la tensión es la de la curva exacta
                    if dt > 0.2 * tau && dt < 4.0 * tau {
                        let exact = 5.0 * (1.0 - (-dt / tau).exp());
                        worst = worst.max((c.net_volts("X").unwrap() - exact).abs() / exact);
                        checked += 1;
                    }
                }
            }
            assert!(checked > 5, "{hz} Hz: se comprobó la curva {checked} veces");
            assert!(worst < 0.02, "{hz} Hz, {nops} NOP: error máximo {worst:.4}");
        }
    }
}

#[test]
fn an_int_edge_inside_a_cycle_raises_intf_in_that_same_cycle() {
    let ch = chip();
    for hz in [1_000_000u64, 4_000_000, 20_000_000] {
        let tcy_ns = 4_000_000_000 / hz;
        for k in 0..5u64 {
            // flanco de subida de RB0 (INTEDG = 1 tras el reinicio) con 20 ns de pendiente, en distintos puntos del ciclo
            let start = 30_000 + k * tcy_ns / 5 + 7;
            let mut b = {
                let (mut b, _) = base(&ch);
                let net = b.net("INT_NET");
                b.add(Part::Supply {
                    name: "GEN".into(),
                    net,
                    volts: 0.0,
                    ohms: 50.0,
                    ramp: Some(vec![(at(0), 0.0), (at(start), 0.0), (at(start + 20), 5.0)]),
                });
                let mut p = vec![0x1683, 0x1703, 0x0189, 0x1303, 0x1283];
                p.extend(std::iter::repeat(0u16).take(300));
                p.push(0x2800 | (p.len() as u16));
                b.pic_pin("RB0", net).unwrap().program(words(&p));
                b.build().unwrap()
            };
            b.sys.set_clock_hz(hz);
            let mut flagged_at = None;
            while b.sys.cpu.time.ps() < 80 * US {
                b.step();
                if flagged_at.is_none() && b.sys.bus.peek(0x0B) & 2 != 0 {
                    flagged_at = Some(b.sys.cpu.time);
                }
            }
            let t = flagged_at.unwrap_or_else(|| panic!("{hz} Hz: INTF nunca subió"));
            let e = *b.sys.lines.pin_ext_edge_times('B', 0, SimTime::ZERO, b.sys.cpu.time).last().expect("el flanco");
            assert!(e.ps() < t.ps() && t.ps() - e.ps() <= b.sys.tcy_ps(), "{hz} Hz, desfase {k}: flanco {e:?}, INTF visible en {t:?} (ciclo de {} ps)", b.sys.tcy_ps());
        }
    }
}

#[test]
fn the_chip_driving_a_pin_every_cycle_does_not_cost_tiny_steps_every_cycle() {
    let ch = chip();
    // RD0 conmuta cada ciclo (COMF PORTD,F; GOTO) hacia una carga resistiva: cada cambio parte la red en trozos, pero el coste por cambio queda acotado
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let (vdd, p) = (b.net("VDD"), b.net("P"));
    b.add(supply("V1", vdd, 5.0, 0.2)).add(r("R", p, GND, 10_000.0));
    let prog = vec![0x1683, 0x1008, 0x1283, 0x0988, 0x2803];
    b.pic_power(vdd, 0.003, 1.0e6).pic_pin("RD0", p).unwrap().program(words(&prog));
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(4_000_000);
    c.run_until(200 * US);
    let (s0, k0) = (c.substeps, c.sys.cpu.cycles);
    c.run_until(1_200 * US);
    let per_cycle = (c.substeps - s0) as f64 / (c.sys.cpu.cycles - k0) as f64;
    // el driver (≈ 230 Ω) con 50 pF de pin es un RC de unos 12 ns: resolverlo cuesta unas decenas de pasos por cambio, no cientos ni miles
    assert!(per_cycle < 25.0, "{per_cycle} cálculos por ciclo con un cambio de driver cada 3 ciclos");
}

#[test]
fn a_very_large_capacitor_at_the_smallest_step_keeps_the_network_well_conditioned() {
    let ch = chip();
    // 10 mF tras 1 Ω: con pasos de 1 ns el condensador es una resistencia de 0,1 nΩ (por encima del mínimo de 1 nΩ de los pasivos): la curva sigue siendo la exponencial
    let (mut b, _) = base(&ch);
    let (src, n) = (b.net("SRC"), b.net("N"));
    b.add(supply("VS", src, 5.0, 0.0)).add(r("R", src, n, 1.0));
    b.add(Part::Capacitor { name: "C".into(), a: n, b: GND, farads: 10e-3, esr: 0.0 });
    b.program(words(&nops()));
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(4_000_000);
    let tau = 1.0 * 10e-3;
    for k in 1..=4u64 {
        c.run_until(k * 2_500 * US);
        let t = c.sys.cpu.time.ps() as f64 * 1e-12;
        let exact = 5.0 * (1.0 - (-t / tau).exp());
        let v = c.net_volts("N").unwrap();
        assert!(v.is_finite() && (v - exact).abs() / exact < 0.01, "a {t:e} s: {v} contra {exact}");
    }
}
