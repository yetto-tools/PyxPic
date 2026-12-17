//! Los relojes externos de Timer0 (T0CKI, RA4) y Timer1 (T1CKI, RC0) del PIC16F887.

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
    sys
}

fn nops() -> Vec<u16> {
    let mut p = vec![0; 300];
    p.push(0x2800 | 300);
    p
}

const OPTION: u16 = 0x81;
const TMR0: u16 = 0x01;
const INTCON: u16 = 0x0B;
const T1CON: u16 = 0x10;
const TMR1L: u16 = 0x0E;

/// `n` pulsos altos de 2 µs cada 4 µs desde `t0_us`; con `leave_high` el último queda sin bajar.
fn pulses(sys: &mut System, port: char, bit: u8, t0_us: u64, n: u64, leave_high: bool) {
    for k in 0..n {
        let t = (t0_us + 4 * k) * 1_000_000;
        sys.lines.drive_pin(port, bit, SimTime(t), Some(true));
        if !(leave_high && k == n - 1) {
            sys.lines.drive_pin(port, bit, SimTime(t + 2_000_000), Some(false));
        }
    }
}

fn run(sys: &mut System, cycles: usize) {
    for _ in 0..cycles {
        sys.step();
    }
}

#[test]
fn timer0_counts_the_selected_edge_of_t0cki() {
    for (t0se, want) in [(false, 7u8), (true, 6)] {
        let mut sys = system(&nops());
        sys.bus.poke(OPTION, 0x28 | if t0se { 0x10 } else { 0 }); // T0CS = 1, PSA = 1
        pulses(&mut sys, 'A', 4, 10, 7, true); // 7 subidas, 6 bajadas
        run(&mut sys, 60);
        assert_eq!(sys.bus.peek(TMR0), want, "T0SE {t0se}");
    }
}

#[test]
fn timer0_prescaler_divides_the_external_edges_and_overflow_sets_t0if() {
    let mut sys = system(&nops());
    sys.bus.poke(OPTION, 0x20 | 0x01); // T0CS = 1, PSA = 0, 1:4
    pulses(&mut sys, 'A', 4, 10, 8, false);
    run(&mut sys, 60);
    assert_eq!(sys.bus.peek(TMR0), 2, "8 flancos entre 4");
    let mut sys = system(&nops());
    sys.bus.poke(OPTION, 0x28);
    sys.bus.poke(TMR0, 0xFE);
    pulses(&mut sys, 'A', 4, 10, 2, false);
    run(&mut sys, 40);
    assert_eq!(sys.bus.peek(TMR0), 0);
    assert_eq!(sys.bus.peek(INTCON) & 4, 4, "T0IF al desbordar");
}

#[test]
fn timer0_counts_a_pulse_shorter_than_an_instruction_cycle_and_ignores_the_pin_with_the_internal_clock() {
    let mut sys = system(&nops());
    sys.bus.poke(OPTION, 0x28);
    sys.lines.drive_pin('A', 4, SimTime(10_000_000), Some(true));
    sys.lines.drive_pin('A', 4, SimTime(10_100_000), Some(false)); // 100 ns
    run(&mut sys, 30);
    assert_eq!(sys.bus.peek(TMR0), 1);
    let mut sys = system(&nops());
    sys.bus.poke(OPTION, 0x08); // T0CS = 0, PSA = 1: reloj interno
    pulses(&mut sys, 'A', 4, 10, 5, false);
    run(&mut sys, 30);
    assert_eq!(sys.bus.peek(TMR0), 30, "cuenta ciclos, no flancos");
}

#[test]
fn timer1_counts_rising_edges_of_t1cki_with_its_prescaler() {
    for (t1con, want) in [(0x03u8, 6u8), (0x13, 3)] {
        let mut sys = system(&nops());
        sys.bus.poke(T1CON, t1con);
        pulses(&mut sys, 'C', 0, 10, 6, false);
        run(&mut sys, 60);
        assert_eq!(sys.bus.peek(TMR1L), want, "T1CON {t1con:#04x}");
    }
}

#[test]
fn timer1_counts_in_sleep_only_with_the_asynchronous_external_clock() {
    for (t1con, want) in [(0x07u8, 6u8), (0x03, 0)] {
        let mut p = vec![0x0063]; // SLEEP
        p.extend([0; 20]);
        let mut sys = system(&p);
        sys.bus.poke(T1CON, t1con);
        pulses(&mut sys, 'C', 0, 30, 6, false);
        run(&mut sys, 80);
        assert!(sys.cpu.halted);
        assert_eq!(sys.bus.peek(TMR1L), want, "T1CON {t1con:#04x}");
    }
}
