//! La alimentación dentro de `System` (M3g): sin VDD el PIC no arranca, el BOR y el PWRT retrasan o reinician el firmware.
use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::{Fill, SimTime, System};

const MS: u64 = 1_000_000_000;
const US: u64 = 1_000_000;
const COUNTER: u16 = 0x20;
const PCON: u16 = 0x8E;

/// INCF 0x20,F; GOTO 0: un contador que sube mientras el chip ejecuta.
fn counter() -> Vec<u16> {
    vec![0x0AA0, 0x2800]
}

fn system(boren: u16, pwrt: bool, bor_4v: bool) -> System {
    system_with(counter(), boren, pwrt, bor_4v)
}

fn system_with(program: Vec<u16>, boren: u16, pwrt: bool, bor_4v: bool) -> System {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap();
    let sim = SimRegisters::load(&dir).unwrap();
    let electrical = ElectricalSpec::load(&dir).unwrap();
    let mut sys = System::new_with(&pack, &sim, Some(&electrical), Fill::Zero).unwrap();
    sys.realistic_startup = false;
    let mut c1 = ((0x3FFFu16 & !0x7) | 0x4) & !0x8 & !(3 << 8) | boren << 8;
    if pwrt {
        c1 &= !0x10;
    }
    let c2 = if bor_4v { 0x3FFF } else { 0x3EFF };
    sys.load_words(program.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, c1), (0x2008, c2)]));
    sys
}

fn ramp(p: &[(u64, f64)]) -> Vec<(SimTime, f64)> {
    p.iter().map(|&(t, v)| (SimTime(t), v)).collect()
}

fn run_to(sys: &mut System, t: u64) {
    while sys.cpu.time.ps() < t {
        sys.step();
    }
}
fn count(sys: &System) -> u8 {
    sys.bus.peek(COUNTER)
}

#[test]
fn without_vdd_the_pic_does_not_start() {
    let mut sys = system(3, false, true);
    sys.set_supply(ramp(&[(0, 0.0)])).unwrap();
    run_to(&mut sys, 20 * MS);
    assert!(sys.in_reset());
    assert_eq!(count(&sys), 0);
    assert_eq!(sys.cpu.pc, 0);
}

#[test]
fn the_firmware_starts_when_vdd_reaches_vbor() {
    // 0 -> 5 V en 10 ms: 4,0 V a los 8 ms
    let mut sys = system(3, false, true);
    sys.set_supply(ramp(&[(0, 0.0), (10 * MS, 5.0)])).unwrap();
    run_to(&mut sys, 7_900 * US);
    assert!(sys.in_reset() && count(&sys) == 0);
    run_to(&mut sys, 8_300 * US);
    assert!(!sys.in_reset() && (90..120).contains(&count(&sys)), "{}", count(&sys));
    // VDD llega a la lógica analógica
    assert!((sys.analog.vdd - 4.14).abs() < 0.02, "{}", sys.analog.vdd);
}

#[test]
fn the_power_up_timer_delays_the_first_instruction() {
    let mut sys = system(3, true, true);
    sys.set_supply(ramp(&[(0, 0.0), (10 * MS, 5.0)])).unwrap();
    run_to(&mut sys, 72 * MS);
    assert!(sys.in_reset() && count(&sys) == 0, "8 ms + 65 ms de PWRT");
    run_to(&mut sys, 74 * MS);
    assert!(count(&sys) > 0);
}

#[test]
fn without_bor_a_low_vdd_still_lets_the_chip_run_from_vpor() {
    let mut sys = system(0, false, true);
    sys.set_supply(ramp(&[(0, 0.0), (10 * MS, 5.0)])).unwrap();
    run_to(&mut sys, 3_300 * US);
    assert!(!sys.in_reset() && count(&sys) > 0, "arranca a 1,6 V (3,2 ms)");
}

#[test]
fn a_brown_out_resets_the_firmware_and_flags_pcon() {
    let mut sys = system(3, false, true);
    // arranca a 1 ms; a los 10 ms cae a 3 V durante 300 µs
    sys.set_supply(ramp(&[(0, 5.0), (10 * MS, 5.0), (10 * MS + US, 3.0), (10 * MS + 300 * US, 3.0), (10 * MS + 301 * US, 5.0)])).unwrap();
    run_to(&mut sys, 9_900 * US);
    let before = count(&sys);
    assert!(before > 100);
    sys.bus.poke(PCON, sys.bus.peek(PCON) | 0x03); // el firmware repone POR y BOR tras el encendido
    run_to(&mut sys, 10_200 * US);
    assert!(sys.in_reset(), "en reset mientras VDD está bajo VBOR");
    run_to(&mut sys, 10_400 * US);
    assert!(!sys.in_reset());
    assert!(count(&sys) < 100, "el contador volvió a empezar: {}", count(&sys));
    assert_eq!(sys.bus.peek(PCON) & 0x03, 0x02, "BOR = 0, POR sin tocar");
}

#[test]
fn a_dip_shorter_than_tbor_does_not_disturb_the_firmware() {
    let mut sys = system(3, false, true);
    sys.set_supply(ramp(&[(0, 5.0), (10 * MS, 5.0), (10 * MS + US, 3.0), (10 * MS + 60 * US, 3.0), (10 * MS + 61 * US, 5.0)])).unwrap();
    run_to(&mut sys, 9_900 * US);
    let a = count(&sys);
    run_to(&mut sys, 10_300 * US);
    assert!(!sys.in_reset());
    assert!(count(&sys) > a || count(&sys) < a && a > 200, "sigue contando (envuelve a 256 como mucho)");
}

#[test]
fn losing_power_clears_the_ram_and_sets_por() {
    let mut sys = system(0, false, true);
    sys.set_supply(ramp(&[(0, 5.0), (5 * MS, 5.0), (5 * MS + US, 0.5), (6 * MS, 0.5), (6 * MS + US, 5.0)])).unwrap();
    run_to(&mut sys, 4_900 * US);
    sys.bus.poke(PCON, sys.bus.peek(PCON) | 0x03);
    sys.bus.poke(0x30, 0x77); // un dato de usuario
    run_to(&mut sys, 5_500 * US);
    assert!(sys.in_reset());
    run_to(&mut sys, 6_100 * US);
    assert_eq!(sys.bus.peek(0x30), 0, "la RAM no sobrevive a perder VDD");
    assert_eq!(sys.bus.peek(PCON) & 0x02, 0, "POR = 0");
}

#[test]
fn boren_01_follows_the_sboren_bit_in_pcon() {
    for (sboren, resets) in [(true, true), (false, false)] {
        let mut sys = system(1, false, true);
        sys.set_supply(ramp(&[(0, 5.0), (10 * MS, 5.0), (10 * MS + US, 3.0), (10 * MS + 400 * US, 3.0), (10 * MS + 401 * US, 5.0)])).unwrap();
        run_to(&mut sys, 5 * MS);
        let p = sys.bus.peek(PCON);
        sys.bus.poke(PCON, if sboren { p | 0x10 } else { p & !0x10 });
        run_to(&mut sys, 10_200 * US);
        assert_eq!(sys.in_reset(), resets, "SBOREN = {sboren}");
    }
}

#[test]
fn the_bor_threshold_follows_bor4v() {
    // con 2,1 V, una caída a 3 V no reinicia; con 4,0 V sí
    for (bor_4v, resets) in [(false, false), (true, true)] {
        let mut sys = system(3, false, bor_4v);
        sys.set_supply(ramp(&[(0, 5.0), (10 * MS, 5.0), (10 * MS + US, 3.0), (10 * MS + 400 * US, 3.0), (10 * MS + 401 * US, 5.0)])).unwrap();
        run_to(&mut sys, 10_200 * US);
        assert_eq!(sys.in_reset(), resets, "BOR4V = {bor_4v}");
    }
}

#[test]
fn without_a_supply_the_chip_is_ideal_as_before() {
    let mut sys = system(3, true, true);
    run_to(&mut sys, 300 * US);
    assert!(!sys.in_reset() && (90..120).contains(&count(&sys)), "{}", count(&sys));
}

#[test]
fn a_chip_without_reset_data_refuses_the_supply() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap();
    let sim = SimRegisters::load(&dir).unwrap();
    let mut sys = System::new_with(&pack, &sim, None, Fill::Zero).unwrap();
    assert!(sys.set_supply(ramp(&[(0, 5.0)])).unwrap_err().contains("electrical.json"));
}

#[test]
fn boren_10_does_not_watch_while_the_chip_sleeps_but_boren_11_does() {
    for (boren, resets) in [(2u16, false), (3, true)] {
        let mut sys = system_with(vec![0x0063, 0x0000], boren, false, true); // SLEEP
        sys.set_supply(ramp(&[(0, 5.0), (10 * MS, 5.0), (10 * MS + US, 3.0), (10 * MS + 400 * US, 3.0), (10 * MS + 401 * US, 5.0)])).unwrap();
        run_to(&mut sys, 5 * MS);
        assert!(sys.cpu.halted, "dormido");
        run_to(&mut sys, 10_300 * US);
        assert_eq!(sys.in_reset(), resets, "BOREN = {boren}");
    }
}

#[test]
fn time_passes_while_held_and_the_clock_starts_at_zero() {
    let mut sys = system(3, false, true); // realistic_startup está apagado: se enciende para ver que set_supply vuelve a la hora 0
    sys.cpu.time = SimTime(5 * MS); // lo que dejó el arranque anterior
    sys.set_supply(ramp(&[(0, 0.0)])).unwrap();
    assert_eq!(sys.cpu.time, SimTime::ZERO);
    let c0 = sys.cpu.cycles;
    for _ in 0..100 {
        assert_eq!(sys.step(), 1);
    }
    assert_eq!(sys.cpu.cycles - c0, 100, "cada paso en reset es un ciclo de reloj");
    assert_eq!(sys.cpu.time.ps(), 100 * sys.tcy_ps());
}
