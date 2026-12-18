//! El PWM mejorado de ECCP1 (DS40001291H 11.6): medio puente con banda muerta, puente completo, polaridad, orientación de pulsos y apagado automático.

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::{Fill, SimTime, System};

fn system(program: &[u16]) -> System {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let sim = SimRegisters::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let e = ElectricalSpec::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut sys = System::new_with(&pack, &sim, Some(&e), Fill::Zero).unwrap_or_else(|e| panic!("{e}"));
    sys.realistic_startup = false;
    sys.load_words(program.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, ((0x3FFF & !0x7) | 0x4) & !0x8)]));
    sys.bus.poke(0x189, 0); // ANSELH = 0: RB0 y RD digitales
    sys
}

fn movlw(k: u16) -> u16 {
    0x3000 | (k & 0xFF)
}
fn movwf(f: u16) -> u16 {
    0x0080 | f
}

/// PR2 = 9 (periodo de 10 µs a 4 MHz con prescaler 1:1), CCPR1L = 5 (ancho de 5 µs), TRISC/TRISD como salidas, y los registros del puente.
fn program(ccp1con: u16, pwm1con: u16, pstrcon: u16, eccpas: u16) -> Vec<u16> {
    program_duty(ccp1con, pwm1con, pstrcon, eccpas, 5)
}

fn program_duty(ccp1con: u16, pwm1con: u16, pstrcon: u16, eccpas: u16, ccpr1l: u16) -> Vec<u16> {
    let mut p = vec![
        0x1683, // BSF RP0
        movlw(9),
        movwf(0x12),
        movlw(0xFB),
        movwf(0x07), // TRISC: RC2 salida
        movlw(0x1F),
        movwf(0x08), // TRISD: RD5..RD7 salidas
        movlw(pwm1con),
        movwf(0x1B),
        movlw(pstrcon),
        movwf(0x1D),
        movlw(eccpas),
        movwf(0x1C),
        0x1283, // BCF RP0
        movlw(ccpr1l),
        movwf(0x15),
        movlw(ccp1con),
        movwf(0x17),
        movlw(0x04),
        movwf(0x12), // T2CON: TMR2ON
    ];
    p.extend(vec![0; 600]);
    let end = p.len() as u16;
    p.push(0x2800 | (end & 0x7FF));
    p
}

const IDX_A: usize = 2 * 8 + 2;
const IDX_B: usize = 3 * 8 + 5;
const IDX_C: usize = 3 * 8 + 6;
const IDX_D: usize = 3 * 8 + 7;

fn run(sys: &mut System, cycles: usize) {
    for _ in 0..cycles {
        sys.step();
    }
}

/// Los flancos de un pin como (µs desde el primer inicio de periodo, nivel).
fn edges(sys: &System, idx: usize) -> Vec<(f64, Option<bool>)> {
    let t0 = sys.lines.pwm_log.first().expect("hubo un periodo").1 .0;
    sys.lines.pin_out[idx].iter().map(|e| ((e.0 .0 as f64 - t0 as f64) / 1e6, e.1)).collect()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn half_bridge_drives_a_and_its_complement_b_with_the_dead_band_on_every_active_transition() {
    let mut sys = system(&program(0x8C, 1, 0, 0)); // P1M = 10, PDC = 1 ciclo (1 µs)
    run(&mut sys, 100);
    let (a, b) = (edges(&sys, IDX_A), edges(&sys, IDX_B));
    // A activa de 1 a 5 µs; B activa de 6 a 10 µs (cuando empieza el siguiente periodo B se apaga)
    assert!(a.iter().any(|e| near(e.0, 1.0) && e.1 == Some(true)), "A sube a 1 µs: {a:?}");
    assert!(a.iter().any(|e| near(e.0, 5.0) && e.1 == Some(false)), "A baja a 5 µs: {a:?}");
    assert!(b.iter().any(|e| near(e.0, 6.0) && e.1 == Some(true)), "B sube a 6 µs: {b:?}");
    assert!(b.iter().any(|e| near(e.0, 10.0) && e.1 == Some(false)), "B baja al empezar el siguiente periodo: {b:?}");
}

#[test]
fn a_dead_band_longer_than_the_pulse_keeps_the_output_inactive() {
    let mut sys = system(&program(0x8C, 6, 0, 0)); // retraso de 6 µs > ancho de 5 µs
    run(&mut sys, 100);
    let a = edges(&sys, IDX_A);
    assert!(a.iter().all(|e| e.1 == Some(false)), "A nunca se activa: {a:?}");
}

#[test]
fn full_bridge_forward_holds_a_modulates_d_and_reverse_holds_c_and_modulates_b() {
    let mut fwd = system(&program(0x4C, 0, 0, 0)); // P1M = 01
    run(&mut fwd, 100);
    assert_eq!(edges(&fwd, IDX_A).last().map(|e| e.1), Some(Some(true)), "A activa fija");
    assert!(edges(&fwd, IDX_B).iter().all(|e| e.1 == Some(false)) && edges(&fwd, IDX_C).iter().all(|e| e.1 == Some(false)), "B y C inactivas");
    let d = edges(&fwd, IDX_D);
    assert!(d.iter().any(|e| near(e.0, 0.0) && e.1 == Some(true)) && d.iter().any(|e| near(e.0, 5.0) && e.1 == Some(false)), "D modulada: {d:?}");
    let mut rev = system(&program(0xCC, 0, 0, 0)); // P1M = 11
    run(&mut rev, 100);
    assert_eq!(edges(&rev, IDX_C).last().map(|e| e.1), Some(Some(true)), "C activa fija");
    let b = edges(&rev, IDX_B);
    assert!(b.iter().any(|e| near(e.0, 5.0) && e.1 == Some(false)) && b.iter().any(|e| near(e.0, 0.0) && e.1 == Some(true)), "B modulada: {b:?}");
    assert!(edges(&rev, IDX_A).iter().all(|e| e.1 == Some(false)) && edges(&rev, IDX_D).iter().all(|e| e.1 == Some(false)), "A y D inactivas");
}

#[test]
fn ccp1m_selects_the_polarity_of_each_pair_and_the_inactive_level_follows_it() {
    // 1110: A y C activas en bajo, B y D activas en alto; medio puente, sin banda muerta: A activa en bajo = nivel 0 mientras dura el ancho
    let mut sys = system(&program(0x8E, 0, 0, 0));
    run(&mut sys, 100);
    let (a, b) = (edges(&sys, IDX_A), edges(&sys, IDX_B));
    assert!(a.iter().any(|e| near(e.0, 0.0) && e.1 == Some(false)) && a.iter().any(|e| near(e.0, 5.0) && e.1 == Some(true)), "A activa en bajo: {a:?}");
    assert!(b.iter().any(|e| near(e.0, 5.0) && e.1 == Some(true)), "B activa en alto desde que A termina: {b:?}");
}

#[test]
fn pulse_steering_sends_the_single_output_to_the_chosen_pins() {
    let mut sys = system(&program(0x0C, 0, 0x0F, 0)); // P1M = 00 y STRA..STRD = 1
    run(&mut sys, 100);
    for idx in [IDX_A, IDX_B, IDX_C, IDX_D] {
        let e = edges(&sys, idx);
        assert!(e.iter().any(|x| near(x.0, 0.0) && x.1 == Some(true)) && e.iter().any(|x| near(x.0, 5.0) && x.1 == Some(false)), "pin {idx}: {e:?}");
    }
    let mut only_c = system(&program(0x0C, 0, 0x04, 0)); // solo STRC
    run(&mut only_c, 100);
    assert!(only_c.lines.pin_out[IDX_A].iter().chain(&only_c.lines.pin_out[IDX_B]).all(|e| e.1 == Some(false)), "A y B quedan en el puerto (su latch, sin PWM)");
    assert!(!edges(&only_c, IDX_C).is_empty());
}

#[test]
fn the_direction_bit_takes_effect_at_the_next_period() {
    let mut sys = system(&program(0x4C, 0, 0, 0)); // adelante
    run(&mut sys, 60);
    // a mitad de un periodo se cambia a atrás: la salida actual no se toca hasta el siguiente inicio
    let t_mid = sys.lines.pwm_log.last().unwrap().1 .0 + 6_000_000;
    while sys.cpu.time.0 < t_mid {
        sys.step();
    }
    let a_before = edges(&sys, IDX_A).len();
    sys.bus.poke(0x17, 0xCC);
    run(&mut sys, 2);
    assert_eq!(edges(&sys, IDX_A).len(), a_before, "A no cambia a mitad de periodo");
    run(&mut sys, 40);
    assert_eq!(edges(&sys, IDX_A).last().map(|e| e.1), Some(Some(false)), "al siguiente periodo A pasa a inactiva");
    assert_eq!(edges(&sys, IDX_C).last().map(|e| e.1), Some(Some(true)), "y C a activa");
}

#[test]
fn firmware_shutdown_drives_the_pairs_to_their_states_and_the_pwm_returns_at_the_next_period() {
    // ECCPAS: PSSAC = 01 (A/C a 1) y PSSBD = 1x (B/D alta impedancia)
    let mut sys = system(&program(0x8C, 0, 0, 0b0000_0110));
    run(&mut sys, 100);
    sys.bus.poke(0x9C, 0x80 | 0b0000_0110); // ECCPASE = 1
    run(&mut sys, 3);
    assert_eq!(sys.lines.out_level("P1A", sys.cpu.time), Some(true), "A a 1");
    assert_eq!(sys.lines.out_level("P1B", sys.cpu.time), None, "B en alta impedancia");
    let n_a = sys.lines.pin_out[IDX_A].len();
    run(&mut sys, 40);
    assert_eq!(sys.lines.pin_out[IDX_A].len(), n_a, "apagado: el PWM no mueve A");
    sys.bus.poke(0x9C, 0b0000_0110); // el programa borra ECCPASE
    run(&mut sys, 40);
    assert!(sys.lines.pin_out[IDX_A].len() > n_a, "el PWM vuelve al siguiente periodo");
    assert_eq!(sys.bus.peek(0x9C) & 0x80, 0);
}

#[test]
fn int_low_shuts_the_pwm_down_and_prsen_restarts_it_when_the_pin_goes_high() {
    for prsen in [false, true] {
        // fuente 100: INT en bajo; PSSAC = PSSBD = 00 (a 0)
        let mut sys = system(&program(0x8C, if prsen { 0x80 } else { 0 }, 0, 0b0100_0000));
        sys.lines.drive_pin('B', 0, SimTime(1), Some(true));
        run(&mut sys, 60);
        assert_eq!(sys.bus.peek(0x9C) & 0x80, 0, "sin evento");
        let t = sys.cpu.time.0 + 2_000_000;
        sys.lines.drive_pin('B', 0, SimTime(t), Some(false));
        run(&mut sys, 5);
        assert_eq!(sys.bus.peek(0x9C) & 0x80, 0x80, "ECCPASE sube con INT en bajo (PRSEN {prsen})");
        assert_eq!(sys.lines.out_level("P1A", sys.cpu.time), Some(false));
        // INT sigue en bajo: el programa no puede borrar ECCPASE
        sys.bus.poke(0x9C, 0b0100_0000);
        run(&mut sys, 3);
        assert_eq!(sys.bus.peek(0x9C) & 0x80, 0x80, "mientras la causa persiste no se borra");
        let t2 = sys.cpu.time.0 + 2_000_000;
        sys.lines.drive_pin('B', 0, SimTime(t2), Some(true));
        run(&mut sys, 40);
        assert_eq!(sys.bus.peek(0x9C) & 0x80 != 0, !prsen, "con PRSEN el hardware lo borra; sin él sigue puesto (PRSEN {prsen})");
    }
}

#[test]
fn at_full_duty_the_half_bridge_keeps_a_active_after_the_dead_band_and_b_inactive() {
    let mut sys = system(&program_duty(0x8C, 1, 0, 0, 10)); // ancho de 10 µs = todo el periodo
    run(&mut sys, 100);
    let (a, b) = (edges(&sys, IDX_A), edges(&sys, IDX_B));
    assert!(a.iter().any(|e| near(e.0, 1.0) && e.1 == Some(true)), "A sube tras la banda muerta de 1 µs, no al empezar el periodo: {a:?}");
    assert!(a.iter().all(|e| e.1 != Some(false) || e.0 <= 0.01), "y no vuelve a bajar: {a:?}");
    assert!(b.iter().all(|e| e.1 == Some(false)), "B queda inactiva: {b:?}");
}
