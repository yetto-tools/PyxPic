//! Los módulos CCP del PIC16F887 (DS40001291H capítulo 11): PWM con flancos de resolución TOSC, comparación y captura.

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::{Fill, SimTime, System};

fn system(program: &[u16]) -> System {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let sim = SimRegisters::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let electrical = ElectricalSpec::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut sys = System::new_with(&pack, &sim, Some(&electrical), Fill::Zero).unwrap_or_else(|e| panic!("{e}"));
    let config = ((0x3FFF & !0x7) | 0x4) & !0x8;
    sys.load_words(program.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, config)]));
    sys
}

const NOP: u16 = 0;
fn movlw(k: u8) -> u16 {
    0x3000 | k as u16
}
fn movwf(f: u8) -> u16 {
    0x0080 | f as u16
}
const BSF_RP0: u16 = 0x1683;
const BCF_RP0: u16 = 0x1283;

/// Configura el PWM de CCP1: PR2 y TRISC (banco 1); CCPR1L, CCP1CON y T2CON (banco 0). `trisc` = 0 deja RC2 como salida.
fn pwm1(pr2: u8, trisc: u8, ccpr1l: u8, ccp1con: u8, t2con: u8) -> Vec<u16> {
    vec![BSF_RP0, movlw(pr2), movwf(0x12), movlw(trisc), movwf(0x07), BCF_RP0, movlw(ccpr1l), movwf(0x15), movlw(ccp1con), movwf(0x17), movlw(t2con), movwf(0x12)]
}

fn with_tail(mut p: Vec<u16>, nops: usize) -> Vec<u16> {
    p.extend(std::iter::repeat_n(NOP, nops));
    let end = p.len();
    p.push(0x2800 | end as u16);
    p
}

fn run_us(sys: &mut System, us: f64) {
    let t = SimTime(sys.cpu.time.0 + (us * 1e6) as u64);
    while sys.cpu.time < t {
        assert!(sys.cpu.cycles < 5_000_000);
        sys.step();
    }
}

/// Los flancos de CCP1 como (hora en µs, nivel), saltando el primero (el 0 inicial).
fn edges(sys: &System, k: usize) -> Vec<(f64, bool)> {
    sys.lines.ccp_out[k].iter().map(|e| (e.0 .0 as f64 / 1e6, e.1)).collect()
}

fn highs_and_lows(e: &[(f64, bool)]) -> (Vec<f64>, Vec<f64>) {
    (e.iter().filter(|x| x.1).map(|x| x.0).collect(), e.iter().filter(|x| !x.1).map(|x| x.0).collect())
}

#[test]
fn pwm_edges_follow_the_period_and_duty_formulas_with_tosc_resolution() {
    // 4 MHz: TOSC = 250 ns. PR2 = 99, prescaler 1: periodo = 100 · 4 · 250 ns = 100 µs. CCPR1L = 50, DC1B = 0: ancho = 200 · 250 ns = 50 µs
    let mut sys = system(&with_tail(pwm1(99, 0xFB, 50, 0x0C, 0x04), 1500));
    run_us(&mut sys, 800.0);
    let (up, down) = highs_and_lows(&edges(&sys, 0));
    assert!(up.len() >= 5 && down.len() >= 5, "{:?}", edges(&sys, 0));
    for w in up.windows(2) {
        assert!((w[1] - w[0] - 100.0).abs() < 1e-6, "periodo {} µs", w[1] - w[0]);
    }
    for (u, d) in up.iter().zip(down.iter()) {
        assert!((d - u - 50.0).abs() < 1e-6, "ancho {} µs", d - u);
    }
    // el ciclo de trabajo enganchado queda en CCPR1H
    assert_eq!(sys.bus.peek(0x16), 50);
    assert!(sys.lines.pwm_log.iter().all(|e| e.0 == 0 && e.2 == 200));
}

#[test]
fn the_two_extra_bits_of_resolution_move_the_falling_edge_by_a_quarter_of_a_cycle() {
    // DC1B = 10 (bits 5:4 de CCP1CON): ancho = (50·4 + 2) · 250 ns = 50,5 µs
    let mut sys = system(&with_tail(pwm1(99, 0xFB, 50, 0x0C | 0x20, 0x04), 1500));
    run_us(&mut sys, 600.0);
    let (up, down) = highs_and_lows(&edges(&sys, 0));
    let w = down[1] - up[1];
    assert!((w - 50.5).abs() < 1e-6, "ancho {w} µs");
}

#[test]
fn a_prescaler_of_4_stretches_the_period_and_the_duty_unit() {
    // T2CON = 0x05 (TMR2ON, prescaler 1:4): periodo = 100 · 4 · 250 ns · 4 = 400 µs; ancho = 200 · 250 ns · 4 = 200 µs
    let mut sys = system(&with_tail(pwm1(99, 0xFB, 50, 0x0C, 0x05), 3000));
    run_us(&mut sys, 2200.0);
    let (up, down) = highs_and_lows(&edges(&sys, 0));
    assert!(up.len() >= 3);
    assert!((up[1] - up[0] - 400.0).abs() < 1e-6);
    assert!((down[1] - up[0] - 200.0).abs() < 1e-6 || (down[1] - up[1] - 200.0).abs() < 1e-6);
}

#[test]
fn with_tris_set_the_pwm_runs_but_the_pin_is_not_driven() {
    let mut sys = system(&with_tail(pwm1(99, 0xFF, 50, 0x0C, 0x04), 1000));
    run_us(&mut sys, 500.0);
    assert!(sys.lines.ccp_out[0].is_empty(), "RC2 es entrada: no se maneja");
    assert!(!sys.lines.pwm_log.is_empty(), "pero el PWM corre");
}

#[test]
fn zero_duty_never_raises_the_pin_and_a_duty_over_the_period_keeps_it_high() {
    let mut sys = system(&with_tail(pwm1(99, 0xFB, 0, 0x0C, 0x04), 1000));
    run_us(&mut sys, 500.0);
    let (up, _) = highs_and_lows(&edges(&sys, 0));
    assert!(up.is_empty(), "0 %: no sube");
    // CCPR1L = 200 con PR2 = 99: 800 unidades frente a un periodo de 400: 100 %
    let mut sys = system(&with_tail(pwm1(99, 0xFB, 200, 0x0C, 0x04), 1000));
    run_us(&mut sys, 500.0);
    let e = edges(&sys, 0);
    assert!(e.iter().filter(|x| x.1).count() == 1 && e.iter().all(|x| x.1), "sube una vez y no baja: {e:?}");
}

#[test]
fn a_new_duty_written_mid_period_applies_from_the_next_period() {
    let mut sys = system(&with_tail(pwm1(99, 0xFB, 50, 0x0C, 0x04), 3000));
    while sys.lines.pwm_log.is_empty() {
        sys.step();
    }
    sys.bus.poke(0x15, 25); // CCPR1L nuevo justo después de enganchar el primero
    run_us(&mut sys, 450.0);
    let duties: Vec<u16> = sys.lines.pwm_log.iter().map(|e| e.2).collect();
    assert_eq!(duties[0], 200, "el periodo en curso conserva el valor enganchado");
    assert!(duties[1..].iter().all(|&d| d == 100), "{duties:?}");
}

#[test]
fn ccp1_pwm_can_be_active_low() {
    // CCP1CON = 1110: P1A activa en bajo; en reposo alto
    let mut sys = system(&with_tail(pwm1(99, 0xFB, 50, 0x0E, 0x04), 1000));
    run_us(&mut sys, 500.0);
    let e = edges(&sys, 0);
    // el pulso activo (bajo) dura 50 µs y el pin vuelve a alto
    let lows: Vec<f64> = e.iter().filter(|x| !x.1).map(|x| x.0).collect();
    let highs: Vec<f64> = e.iter().filter(|x| x.1).map(|x| x.0).collect();
    assert!((highs[1] - lows[0] - 50.0).abs() < 1e-6, "{e:?}");
}

#[test]
fn ccp2_has_its_own_pwm_on_its_own_pin() {
    // CCP2: CCPR2L (1Bh) y CCP2CON (1Dh); RC1 como salida
    let p = vec![BSF_RP0, movlw(99), movwf(0x12), movlw(0xFD), movwf(0x07), BCF_RP0, movlw(25), movwf(0x1B), movlw(0x0C), movwf(0x1D), movlw(0x04), movwf(0x12)];
    let mut sys = system(&with_tail(p, 1000));
    run_us(&mut sys, 500.0);
    let (up, down) = highs_and_lows(&edges(&sys, 1));
    assert!(up.len() >= 3);
    // CCPR2L = 25: 100 unidades de 250 ns = 25 µs
    assert!((down[1] - up[1] - 25.0).abs() < 1e-6, "ancho {} µs", down[1] - up[1]);
    assert!(sys.lines.ccp_out[0].is_empty(), "CCP1 no se toca");
}

#[test]
fn full_bridge_and_half_bridge_modes_say_they_are_not_modelled() {
    let mut sys = system(&with_tail(pwm1(99, 0xFB, 50, 0x0C | 0x40, 0x04), 300));
    run_us(&mut sys, 200.0);
    assert!(sys.warnings.iter().any(|w| w.contains("P1M")), "{:?}", sys.warnings);
}

// ------------------------------------------------------------------ comparación
/// TMR1 encendido (T1CON = 0x01), CCPR1 = `ccpr` y CCP1CON = `mode`; RC2 como salida.
fn compare1(ccpr: u16, mode: u8) -> Vec<u16> {
    vec![BSF_RP0, movlw(0), movwf(0x07), BCF_RP0, movlw(ccpr as u8), movwf(0x15), movlw((ccpr >> 8) as u8), movwf(0x16), movlw(mode), movwf(0x17), movlw(0x01), movwf(0x10)]
}

#[test]
fn compare_set_on_match_raises_the_pin_and_ccp1if_when_tmr1_reaches_ccpr1() {
    let mut sys = system(&with_tail(compare1(100, 0x08), 600));
    run_us(&mut sys, 400.0);
    let flag_cycle = sys.events.iter().find(|e| e.0 == "CCP1IF").expect("CCP1IF").1;
    assert_eq!(sys.bus.peek(0x0C) >> 2 & 1, 1, "CCP1IF");
    let e = edges(&sys, 0);
    assert_eq!(e.iter().filter(|x| x.1).count(), 1, "sube una vez: {e:?}");
    // el pin sube en el mismo ciclo en que sube la bandera
    let t0_us = (sys.cpu.time.0 - sys.cpu.cycles * 4 * sys.cpu.tosc_ps) as f64 / 1e6;
    assert!((e[0].0 - (t0_us + flag_cycle as f64)).abs() < 1e-6, "pin a {} µs, bandera en el ciclo {flag_cycle}", e[0].0);
    // y TMR1 había contado hasta 100 desde que se encendió (≈ el ciclo 12 del programa de arranque)
    assert!((95..=115).contains(&flag_cycle), "ciclo {flag_cycle}");
    // TMR1 = CCPR1 en el ciclo en que el pin sube
    assert!(sys.lines.ccp_out_level(0, sys.cpu.time));
}

#[test]
fn compare_software_interrupt_mode_leaves_the_pin_alone() {
    let mut sys = system(&with_tail(compare1(100, 0x0A), 600));
    run_us(&mut sys, 400.0);
    assert_eq!(sys.bus.peek(0x0C) >> 2 & 1, 1);
    assert!(sys.lines.ccp_out[0].is_empty());
}

#[test]
fn compare_special_event_resets_tmr1_so_the_match_repeats_and_ccp2_starts_the_adc() {
    let mut sys = system(&with_tail(compare1(100, 0x0B), 1200));
    run_us(&mut sys, 900.0);
    let cycles: Vec<u64> = sys.events.iter().filter(|e| e.0 == "CCP1IF").map(|e| e.1).collect();
    assert!(cycles.len() >= 5, "{cycles:?}");
    for w in cycles.windows(2) {
        assert!((100..=101).contains(&(w[1] - w[0])), "periodo del evento especial {} ciclos", w[1] - w[0]);
    }
    // CCP2: además arranca el ADC (ADON = 1 con ADCS = 01 y el canal 0)
    let mut p = vec![movlw(0x41), movwf(0x1F)]; // ADCON0: ADCS = 01, ADON
    p.extend(vec![movlw(100), movwf(0x1B), movlw(0), movwf(0x1C), movlw(0x0B), movwf(0x1D), movlw(0x01), movwf(0x10)]);
    let mut sys = system(&with_tail(p, 600));
    sys.analog.set_input(0, 2.0, 0.0);
    run_us(&mut sys, 400.0);
    assert!(sys.events.iter().any(|e| e.0 == "ADIF"), "el evento especial del CCP2 inició una conversión");
}

// ------------------------------------------------------------------ captura
#[test]
fn capture_copies_tmr1_into_ccpr1_on_each_selected_edge() {
    // CCP1CON = 0101: cada flanco de subida; entrada de RC2 con flancos cada 300 µs
    let p = vec![movlw(0x05), movwf(0x17), movlw(0x01), movwf(0x10)];
    let mut sys = system(&with_tail(p, 2500));
    let t0 = SimTime(sys.cpu.time.0 + 100_000_000);
    let edge = |us: f64| SimTime(t0.0 + (us * 1e6) as u64);
    sys.lines.drive_ccp_in(0, [(edge(0.0), true), (edge(100.0), false), (edge(300.0), true), (edge(400.0), false), (edge(600.0), true)]);
    run_us(&mut sys, 900.0);
    assert_eq!(sys.bus.peek(0x0C) >> 2 & 1, 1, "CCP1IF");
    let ccpr = u16::from(sys.bus.peek(0x16)) << 8 | u16::from(sys.bus.peek(0x15));
    let tmr1 = u16::from(sys.bus.peek(0x0F)) << 8 | u16::from(sys.bus.peek(0x0E));
    // el último flanco de subida cayó a los 700 µs (100 de espera + 600) y la simulación acaba a los 900: TMR1 avanzó ≈200 desde la captura
    assert!(ccpr < tmr1, "{ccpr} {tmr1}");
    assert!((tmr1 - ccpr).abs_diff(200) < 5, "capturó {ccpr} con TMR1 = {tmr1} al final (200 µs después)");
}

#[test]
fn capture_every_16th_edge_waits_for_the_sixteenth() {
    let p = vec![movlw(0x07), movwf(0x17), movlw(0x01), movwf(0x10)];
    let mut sys = system(&with_tail(p, 3000));
    let t0 = sys.cpu.time.0 + 100_000_000;
    let mut edges = Vec::new();
    for i in 0..20u64 {
        edges.push((SimTime(t0 + i * 100_000_000), true));
        edges.push((SimTime(t0 + i * 100_000_000 + 50_000_000), false));
    }
    sys.lines.drive_ccp_in(0, edges);
    run_us(&mut sys, 1000.0);
    assert_eq!(sys.bus.peek(0x0C) >> 2 & 1, 0, "con 10 flancos todavía no hay captura");
    run_us(&mut sys, 800.0);
    assert_eq!(sys.bus.peek(0x0C) >> 2 & 1, 1, "el 16.º flanco captura");
}
