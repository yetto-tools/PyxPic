//! M3m: fidelidad temporal. La red se integra una vez por instrucción: lo que cambia con la frecuencia del reloj (1, 4, 8, 16 y 20 MHz) es el paso, y los resultados físicos (tensiones
//! de un RC, flancos, consumo) tienen que seguir siendo los mismos en tiempo real salvo el error de integración, que aquí se mide y se acota.
use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::circuit::{CircuitBuilder, CircuitSim, DiagKind, NetId, Part, GND};
use pyxpic_sim::time::SimTime;
use pyxpic_sim::{Fill, System};

const US: u64 = 1_000_000;
const MS: u64 = 1_000_000_000;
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

/// Palabras del programa con reloj externo (EC, FOSC = 011) y BOR activo: la frecuencia la declara la prueba con `set_clock_hz`, que un reinicio no cambia.
fn words(p: &[u16]) -> Vec<(u32, u16)> {
    p.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x3FD3), (0x2008, 0x3FFF)]).collect()
}

/// Lo mismo con el oscilador interno (INTOSCIO), cuya frecuencia manda OSCCON.
fn words_int(p: &[u16]) -> Vec<(u32, u16)> {
    p.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x3FD4), (0x2008, 0x3FFF)]).collect()
}

fn r(name: &str, a: NetId, b: NetId, ohms: f64) -> Part {
    Part::Resistor { name: name.into(), a, b, ohms, tol: 0.0 }
}

fn supply(name: &str, net: NetId, volts: f64, ohms: f64) -> Part {
    Part::Supply { name: name.into(), net, volts, ohms, ramp: None }
}

/// El programa más corto: `GOTO 0` (el chip corre sin hacer nada).
const IDLE: [u16; 1] = [0x2800];

fn base(ch: &Chip) -> (CircuitBuilder<'_>, NetId) {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.add(supply("V1", vdd, 5.0, 0.2));
    b.pic_power(vdd, 0.003, 1.0e6);
    (b, vdd)
}

/// Avanza hasta pasar de `us` microsegundos y devuelve la hora (s) del chip: `net_volts` es la tensión de la red a esa hora (la red se resuelve hasta el final de cada ciclo).
fn run_to(c: &mut CircuitSim, us: u64) -> f64 {
    while c.sys.cpu.time.ps() < us * US {
        c.step();
    }
    c.sys.cpu.time.ps() as f64 * 1e-12
}

// ------------------------------------------------------------------------------------------------ flancos RC contra la frecuencia

/// 10 kΩ y 1 nF (τ = 10,05 µs con los 5 pF del pin) desde una fuente de 5 V: la tensión del condensador a la hora real `t`.
fn rc_error(ch: &Chip, hz: u64) -> (f64, f64) {
    let (mut b, _) = base(ch);
    let (src, n) = (b.net("SRC"), b.net("N"));
    b.add(supply("VS", src, 5.0, 0.0)).add(r("R", src, n, 10_000.0));
    b.add(Part::Capacitor { name: "C".into(), a: n, b: GND, farads: 1e-9, esr: 0.0 });
    b.pic_pin("RD0", n).unwrap().program(words(&IDLE));
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(hz);
    let t = run_to(&mut c, 30);
    let tau = 10_000.0 * (1e-9 + c.pin_cap_f());
    let exact = 5.0 * (1.0 - (-t / tau).exp());
    let got = c.net_volts("N").unwrap();
    ((got - exact).abs() / exact, t)
}

#[test]
fn an_rc_edge_follows_the_analytic_solution_within_one_percent_at_every_clock() {
    let ch = chip();
    let errs: Vec<f64> = FREQS.iter().map(|&f| rc_error(&ch, f).0).collect();
    // el tiempo eléctrico es el de la red, no el del ciclo de instrucción: la misma curva a 1 MHz (ciclos de 4 µs, GOTO de 8 µs) que a 20 MHz
    for (f, e) in FREQS.iter().zip(&errs) {
        assert!(*e < 0.01, "{f} Hz: error {e:.5} contra la solución analítica");
    }
    let (lo, hi) = (errs.iter().cloned().fold(f64::MAX, f64::min), errs.iter().cloned().fold(f64::MIN, f64::max));
    assert!(hi - lo < 0.005, "el error no depende de la frecuencia: {errs:?}");
}

#[test]
fn the_capacitance_of_a_pin_alone_shapes_a_megaohm_edge_at_every_clock() {
    let ch = chip();
    for hz in FREQS {
        let (mut b, _) = base(&ch);
        let (src, n) = (b.net("SRC"), b.net("N"));
        b.add(supply("VS", src, 5.0, 0.0)).add(r("R", src, n, 1_000_000.0));
        b.pic_pin("RD0", n).unwrap().program(words(&IDLE));
        let mut c = b.build().unwrap();
        c.sys.set_clock_hz(hz);
        let t = run_to(&mut c, 20);
        let tau = 1_000_000.0 * c.pin_cap_f();
        let exact = 5.0 * (1.0 - (-t / tau).exp());
        let got = c.net_volts("N").unwrap();
        assert!((got - exact).abs() / exact < 0.01, "{hz} Hz: {got} contra {exact} (τ = {:.1} µs)", tau * 1e6);
        // sin la capacidad del pin la red saltaría a 5 V de golpe
        assert!(got < 0.98 * 5.0 && got > 0.2, "{hz} Hz: {got}");
    }
}

#[test]
fn changing_the_clock_while_the_program_runs_keeps_the_rc_continuous() {
    let ch = chip();
    let (mut b, _) = base(&ch);
    let (src, n) = (b.net("SRC"), b.net("N"));
    b.add(supply("VS", src, 5.0, 0.0)).add(r("R", src, n, 10_000.0));
    b.add(Part::Capacitor { name: "C".into(), a: n, b: GND, farads: 2.2e-9, esr: 0.0 });
    // BSF RP0; MOVLW 0x70 (8 MHz); MOVWF OSCCON; BCF RP0; espera ~ 60 µs; BSF RP0; MOVLW 0x40 (1 MHz); MOVWF OSCCON; BCF RP0; GOTO fin
    let p = vec![0x1683, 0x3070, 0x008F, 0x1283, 0x3010, 0x00A0, 0x0BA0, 0x2806, 0x1683, 0x3040, 0x008F, 0x1283, 0x280C];
    b.pic_pin("RD0", n).unwrap().program(words_int(&p));
    let mut c = b.build().unwrap();
    let mut tcy_seen = std::collections::BTreeSet::new();
    let mut last_v = 0.0f64;
    while c.sys.cpu.time.ps() < 400 * US {
        c.step();
        tcy_seen.insert(c.sys.tcy_ps());
        let v = c.net_volts("N").unwrap();
        assert!(v >= last_v - 1e-9, "la tensión del condensador no retrocede: {last_v} -> {v}");
        assert!(v - last_v < 0.35, "un salto de {} V entre dos pasos indica una discontinuidad al cambiar de reloj", v - last_v);
        last_v = v;
    }
    assert!(tcy_seen.contains(&1_000_000) && tcy_seen.contains(&500_000) && tcy_seen.contains(&4_000_000), "pasa por 4, 8 y 1 MHz: {tcy_seen:?}");
    let t = run_to(&mut c, 401);
    let tau = 10_000.0 * (2.2e-9 + c.pin_cap_f());
    let exact = 5.0 * (1.0 - (-t / tau).exp());
    let got = c.net_volts("N").unwrap();
    assert!((got - exact).abs() / exact < 0.03, "{got} contra {exact}");
}

// ------------------------------------------------------------------------------------------------ eventos exactamente en los límites de una instrucción

fn system(program: &[u16]) -> System {
    let ch = chip();
    let mut sys = System::new_with(&ch.pack, &ch.sim, Some(&ch.el), Fill::Zero).unwrap();
    sys.realistic_startup = false;
    sys.lines.i2c.set_ideal_pullups();
    sys.load_words(program.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x3FD3)]));
    sys.bus.poke(0x189, 0);
    sys
}

#[test]
fn an_external_edge_exactly_at_the_start_or_the_end_of_an_instruction_is_counted_once_at_every_clock() {
    // BTFSS INTCON,INTF; GOTO 0; BCF INTCON,INTF; INCF 0x20,F; GOTO 0
    let prog = [0x1C8B, 0x2800, 0x108B, 0x0AA0, 0x2800];
    for hz in FREQS {
        let mut sys = system(&prog);
        sys.set_clock_hz(hz);
        let tcy = sys.tcy_ps();
        // cada pulso empieza en un desplazamiento distinto dentro del ciclo: justo al inicio, 1 ps después, 1 ps antes del final y justo al final
        let offsets = [0u64, 1, tcy - 1, tcy];
        sys.lines.drive_pin('B', 0, SimTime(1), Some(false));
        for (k, o) in offsets.iter().enumerate() {
            let rise = (100 + 100 * k as u64) * tcy + o;
            sys.lines.drive_pin('B', 0, SimTime(rise), Some(true));
            sys.lines.drive_pin('B', 0, SimTime(rise + 20 * tcy), Some(false));
        }
        while sys.cpu.time.ps() < 600 * tcy {
            sys.step();
        }
        assert_eq!(sys.bus.peek(0x20), 4, "{hz} Hz: cuatro flancos de subida, cuatro INTF");
    }
}

// ------------------------------------------------------------------------------------------------ un flanco publicado exactamente a la hora de un paso

/// Configura el EUSART y manda 0x55 por un TX con pull-up a VDD: el bit de inicio es el primer flanco de bajada.
const SEND: [u16; 9] = [0x1683, 0x3024, 0x0098, 0x3019, 0x0099, 0x1283, 0x3080, 0x0098, 0x2808];

fn tx_circuit(ch: &Chip, hz: u64) -> CircuitSim {
    let (mut b, vdd) = base(ch);
    let line = b.net("TX_NET");
    b.add(r("R_PU", vdd, line, 100_000.0));
    let mut p = SEND.to_vec();
    p.pop();
    p.extend([0x3055, 0x0099, 0x2800 | 10]);
    b.pic_pin("RC6", line).unwrap().program(words(&p));
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(hz);
    c
}

#[test]
fn a_pin_edge_published_exactly_at_a_step_start_is_already_in_that_steps_network() {
    let ch = chip();
    for hz in [4_000_000u64, 8_000_000, 20_000_000] {
        // primera pasada: la hora del flanco de bajada del bit de inicio
        let mut first = tx_circuit(&ch, hz);
        first.run_until(400 * US);
        let idx = pyxpic_sim::lines::pin_index('C', 6);
        // el flanco de subida del primer bit de datos: se publicó por adelantado, con el carácter entero, así que ya existe cuando el paso que empieza en esa hora resuelve la red
        let start = first.sys.lines.pin_out[idx].iter().filter(|e| e.1 == Some(true)).nth(1).expect("hay un bit a 1").0;
        // segunda pasada idéntica, parada justo en esa hora
        let mut c = tx_circuit(&ch, hz);
        while c.sys.cpu.time < start {
            c.step();
        }
        assert_eq!(c.sys.cpu.time, start, "{hz} Hz: el flanco cae en un límite de paso ({start:?})");
        c.step();
        assert!(c.net_volts("TX_NET").unwrap() > 4.0, "{hz} Hz: la red del paso que empieza con el flanco ya lo ve: {:?}", c.net_volts("TX_NET"));
    }
}

/// Lo mismo, con NOP tras la escritura de TXREG para que cada paso sea un ciclo.
fn tx_nops(ch: &Chip, hz: u64) -> CircuitSim {
    let (mut b, vdd) = base(ch);
    let line = b.net("TX_NET");
    b.add(r("R_PU", vdd, line, 100_000.0));
    let mut p = SEND.to_vec();
    p.pop();
    let n = p.len() as u16 + 2 + 400;
    p.extend([0x3055, 0x0099]);
    p.extend(std::iter::repeat(0x0000).take(400));
    p.push(0x2800 | n);
    b.pic_pin("RC6", line).unwrap().program(words(&p));
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(hz);
    c
}

#[test]
fn the_first_tx_bit_reaches_the_network_in_the_cycle_it_starts_and_not_a_step_later() {
    let ch = chip();
    let idx = pyxpic_sim::lines::pin_index('C', 6);
    for hz in FREQS {
        let mut c = tx_nops(&ch, hz);
        let tcy = c.sys.tcy_ps();
        let mut seen_edge: Option<SimTime> = None;
        let mut low_at: Option<SimTime> = None;
        for _ in 0..4000 {
            c.step();
            if seen_edge.is_none() {
                seen_edge = c.sys.lines.pin_out[idx].iter().find(|e| e.1 == Some(false)).map(|e| e.0);
            }
            if let (Some(e), None) = (seen_edge, low_at) {
                if c.sys.cpu.time > e && c.net_volts("TX_NET").unwrap() < 1.0 {
                    low_at = Some(c.sys.cpu.time);
                }
            }
            if low_at.is_some() {
                break;
            }
        }
        let (e, low) = (seen_edge.expect("el bit de inicio"), low_at.expect("la red baja"));
        // la red resuelve cada ciclo antes de que el periférico lo viva: el ciclo que contiene el flanco ya termina con la línea abajo 
        assert!(low.ps() - e.ps() <= tcy, "{hz} Hz: el flanco es de {e:?} y la red lo ve en {low:?} ({} ciclos)", (low.ps() - e.ps()) / tcy);
    }
}

// ------------------------------------------------------------------------------------------------ condiciones de funcionamiento y consumo entre VPOR y 2 V

fn weak_supply(ch: &Chip, volts: f64, hz: u64) -> CircuitSim {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.add(supply("V1", vdd, volts, 50.0));
    b.pic_power(vdd, 0.006, 1.0e6);
    // BOR apagado (CONFIG1<9:8> = 00): el chip sigue ejecutando entre VPOR y el umbral de brown-out
    b.program(IDLE.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x3CD3), (0x2008, 0x3FFF)]));
    let mut c = b.build().unwrap();
    c.sys.set_clock_hz(hz);
    c.run_until(2 * MS);
    c
}

#[test]
fn the_chip_current_falls_with_vdd_between_vpor_and_2_v_and_the_operating_range_is_flagged() {
    let ch = chip();
    // con 2,4 V la corriente es la de régimen (6 mA): 2,4 - 0,006·50 = 2,1 V
    let high = weak_supply(&ch, 2.4, 1_000_000);
    let v = high.net_volts("VDD").unwrap();
    assert!((v - 2.1).abs() < 0.01, "{v}");
    assert!(!high.diagnostics.iter().any(|d| d.kind == DiagKind::OutOfRangeClock), "2,1 V con 1 MHz está dentro del gráfico: {:?}", high.diagnostics);
    // con 2,0 V la corriente es 6 mA·V/2: V = 2 / (1 + 50·0,003) = 1,739 V (sin la rebaja serían 1,70 V)
    let low = weak_supply(&ch, 2.0, 1_000_000);
    assert!(!low.sys.in_reset(), "el chip sigue ejecutando con el BOR apagado por encima de VPOR");
    let v = low.net_volts("VDD").unwrap();
    assert!((v - 1.739).abs() < 0.01, "{v}");
    assert!(low.diagnostics.iter().any(|d| d.kind == DiagKind::OutOfRangeClock), "1,74 V no admite ninguna frecuencia: {:?}", low.diagnostics);
}

#[test]
fn the_operating_range_follows_the_voltage_frequency_graph_at_every_clock() {
    let ch = chip();
    let flagged = |volts: f64, hz: u64| {
        let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
        let vdd = b.net("VDD");
        b.add(supply("V1", vdd, volts, 0.2));
        b.pic_power(vdd, 0.003, 1.0e6);
        // BOR apagado: con el brown-out activo (4 V) el chip se reinicia por debajo de esa tensión y no llega a correr
        b.program(IDLE.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x3CD3), (0x2008, 0x3FFF)]));
        let mut c = b.build().unwrap();
        c.sys.set_clock_hz(hz);
        c.run_until(200 * US);
        c.diagnostics.iter().any(|d| d.kind == DiagKind::OutOfRangeClock)
    };
    // (VDD, frecuencia, fuera de rango): D001 2,0 V hasta 4 MHz; D001C 3,0 V hasta 10 MHz; D001D 4,5 V hasta 20 MHz
    for (v, hz, bad) in [
        (5.0, 20_000_000, false),
        (5.0, 16_000_000, false),
        (4.3, 20_000_000, true),
        (4.3, 8_000_000, false),
        (3.3, 8_000_000, false),
        (3.3, 16_000_000, true),
        (2.5, 4_000_000, false),
        // con EC (esta configuración) 8 MHz admiten 2,0 V: primera fila de D001
        (2.5, 8_000_000, false),
        (2.5, 10_000_000, true),
        (2.5, 1_000_000, false),
    ] {
        assert_eq!(flagged(v, hz), bad, "{v} V a {hz} Hz");
    }
}

/// ¿Hay aviso de rango con esta configuración, esta tensión y esta frecuencia? `fosc` es el campo FOSC (CONFIG1<2:0>).
fn flagged_with(ch: &Chip, fosc: u16, volts: f64, hz: u64, program: &[u16]) -> (bool, Option<&'static str>) {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.add(supply("V1", vdd, volts, 0.2));
    b.pic_power(vdd, 0.003, 1.0e6);
    b.program(program.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x3CD0 | fosc), (0x2008, 0x3FFF)]));
    let mut c = b.build().unwrap();
    if fosc < 4 {
        c.sys.set_clock_hz(hz);
    }
    c.run_until(300 * US);
    (c.diagnostics.iter().any(|d| d.kind == DiagKind::OutOfRangeClock), c.sys.clock_origin())
}

#[test]
fn eight_mhz_at_2_5_v_is_allowed_for_the_hfintosc_and_ec_but_not_for_a_crystal_mode() {
    let ch = chip();
    // XT (1) y HS (2) a 8 MHz y 2,5 V: manda D001C (3,0 V para ≤ 10 MHz); EC (3) y el oscilador interno a 8 MHz: la primera fila de D001 (2,0 V)
    assert_eq!(flagged_with(&ch, 1, 2.5, 8_000_000, &IDLE), (true, Some("XT")));
    assert_eq!(flagged_with(&ch, 2, 2.5, 8_000_000, &IDLE), (true, Some("HS")));
    assert_eq!(flagged_with(&ch, 3, 2.5, 8_000_000, &IDLE), (false, Some("EC")));
    // con 4 MHz cualquier origen admite 2,0 V
    assert_eq!(flagged_with(&ch, 1, 2.5, 4_000_000, &IDLE), (false, Some("XT")));
    // INTOSCIO con OSCCON = 0x70 (IRCF = 111, 8 MHz)
    let osc8 = [0x1683, 0x3070, 0x008F, 0x2803];
    assert_eq!(flagged_with(&ch, 4, 2.5, 0, &osc8), (false, Some("HFINTOSC")));
    // y a 3,3 V con XT a 8 MHz está dentro
    assert_eq!(flagged_with(&ch, 1, 3.3, 8_000_000, &IDLE), (false, Some("XT")));
}
