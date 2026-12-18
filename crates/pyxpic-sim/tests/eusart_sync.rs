//! El EUSART síncrono del PIC16F887 (DS40001291H 12.4): maestro y esclavo, con el reloj en CK (RC6) y el dato en DT (RC7).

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

fn movlw(k: u16) -> u16 {
    0x3000 | (k & 0xFF)
}
fn movwf(f: u16) -> u16 {
    0x0080 | f
}

const TXSTA: u16 = 0x98;
const RCSTA: u16 = 0x18;
const SPBRG: u16 = 0x99;
const TXREG: u16 = 0x19;
const RCREG: u16 = 0x1A;
const PIR1: u16 = 0x0C;

/// SPBRG = 3 (un bit = 4 ciclos = 4 µs a 4 MHz), TXSTA y RCSTA como se pide, y después `tail` (instrucciones en banco 0).
fn program(txsta: u16, rcsta: u16, tail: &[u16]) -> Vec<u16> {
    let mut p = vec![0x1683, movlw(3), movwf(SPBRG & 0x7F), movlw(txsta), movwf(TXSTA & 0x7F), 0x1283, movlw(rcsta), movwf(RCSTA)];
    p.extend(tail);
    p.extend(vec![0; 500]);
    let end = p.len() as u16;
    p.push(0x2800 | (end & 0x7FF));
    p
}

fn run(sys: &mut System, cycles: usize) {
    for _ in 0..cycles {
        sys.step();
    }
}

const CK: usize = 2 * 8 + 6;
const DT: usize = 2 * 8 + 7;

fn level_at(h: &[(SimTime, Option<bool>)], t: SimTime) -> Option<bool> {
    match h.partition_point(|e| e.0 <= t) {
        0 => None,
        n => h[n - 1].1,
    }
}

/// Lo que un esclavo vería: se muestrea DT en cada flanco de vuelta de CK (hacia el reposo) y se agrupan 8 bits, LSb primero.
fn decode(sys: &System, idle: bool) -> Vec<u8> {
    let ck = &sys.lines.pin_out[CK];
    let dt = &sys.lines.pin_out[DT];
    let (mut out, mut byte, mut n) = (Vec::new(), 0u8, 0);
    for w in ck.windows(2) {
        // flanco de vuelta: de activo (≠ reposo) a reposo
        if w[0].1 == Some(!idle) && w[1].1 == Some(idle) {
            let l = level_at(dt, w[1].0) == Some(true);
            byte |= (l as u8) << n;
            n += 1;
            if n == 8 {
                out.push(byte);
                byte = 0;
                n = 0;
            }
        }
    }
    out
}

#[test]
fn master_transmit_clocks_the_bits_out_lsb_first_on_dt_with_ck_idle_per_sckp() {
    for sckp in [false, true] {
        let mut sys = system(&program(0xB0, 0x80, &[movlw(0xA5), movwf(TXREG)])); // CSRC | TXEN | SYNC; SPEN
        if sckp {
            sys.bus.poke(0x187, 0x10); // BAUDCTL.SCKP
        }
        run(&mut sys, 120);
        assert_eq!(decode(&sys, sckp), vec![0xA5], "SCKP {sckp}");
        // CK vuelve y queda en su nivel de reposo
        assert_eq!(sys.lines.pin_out[CK].last().map(|e| e.1), Some(Some(sckp)));
        // cada pulso dura 4 µs (un bit = SPBRG + 1 ciclos)
        let rises: Vec<u64> = sys.lines.pin_out[CK].windows(2).filter(|w| w[0].1 == Some(sckp) && w[1].1 == Some(!sckp)).map(|w| w[1].0 .0).collect();
        assert_eq!(rises.len(), 8, "ocho pulsos");
        assert!(rises.windows(2).all(|w| w[1] - w[0] == 4_000_000), "un bit cada 4 µs: {rises:?}");
    }
}

#[test]
fn back_to_back_bytes_are_sent_without_a_gap_and_txif_trmt_follow_the_shift_register() {
    let mut sys = system(&program(0xB0, 0x80, &[movlw(0x11), movwf(TXREG), movlw(0x22), movwf(TXREG)]));
    run(&mut sys, 13);
    assert_eq!(sys.bus.peek(TXSTA) & 0x02, 0, "TRMT = 0 mientras envía");
    run(&mut sys, 150);
    assert_eq!(decode(&sys, false), vec![0x11, 0x22]);
    let starts: Vec<u64> = sys.lines.tx_log.iter().map(|e| e.2 .0).collect();
    assert_eq!(starts.len(), 2);
    assert_eq!(starts[1] - starts[0], 8 * 4_000_000, "el segundo carácter empieza justo al terminar el primero");
    assert_eq!(sys.bus.peek(TXSTA) & 0x02, 0x02, "TRMT = 1 al terminar");
}

#[test]
fn master_single_receive_generates_exactly_one_characters_worth_of_clock_and_clears_sren() {
    let mut sys = system(&program(0x90, 0xA0, &[])); // CSRC | SYNC sin TXEN; SPEN | SREN
    run(&mut sys, 14);
    let t0 = sys.lines.pin_out[CK].iter().find(|e| e.1 == Some(true)).expect("el maestro empezó a dar reloj").0 .0;
    // el esclavo pone 0x3C (LSb primero) en DT, válido en cada flanco de vuelta
    for i in 0..8u64 {
        // el dato cambia 1 µs después del flanco principal y vale en el de vuelta (a los 2 µs)
        sys.lines.drive_pin('C', 7, SimTime(t0 + i * 4_000_000 + 1_000_000), Some(0x3Cu8 >> i & 1 != 0));
    }
    run(&mut sys, 60);
    assert_eq!(sys.bus.peek(PIR1) & 0x20, 0x20, "RCIF");
    assert_eq!(sys.bus.peek(RCREG), 0x3C);
    assert_eq!(sys.bus.peek(RCREG - 0x1A + 0x18) & 0x20, 0, "SREN se borra solo");
    assert_eq!(sys.lines.pin_out[CK].iter().filter(|e| e.1 == Some(true)).count(), 8, "ocho pulsos y ni uno más");
}

#[test]
fn continuous_receive_keeps_clocking_stops_at_once_when_cren_clears_and_discards_the_partial_character() {
    let mut sys = system(&program(0x90, 0x90 & !0x20 | 0x10, &[])); // CREN (bit 4)
    run(&mut sys, 14);
    let t0 = sys.lines.pin_out[CK].iter().find(|e| e.1 == Some(true)).unwrap().0 .0;
    for i in 0..64u64 {
        sys.lines.drive_pin('C', 7, SimTime(t0 + i * 4_000_000), Some(i % 2 == 0));
    }
    run(&mut sys, 75);
    assert!(sys.lines.pin_out[CK].iter().filter(|e| e.1 == Some(true)).count() >= 16, "el reloj sigue con CREN");
    assert_eq!(sys.bus.peek(PIR1) & 0x20, 0x20);
    // se apaga CREN a mitad de un carácter: el reloj se para y no hay carácter nuevo
    run(&mut sys, 6);
    sys.bus.poke(RCSTA, 0x80);
    run(&mut sys, 2);
    let t_off = sys.cpu.time.0;
    assert!(sys.lines.pin_out[CK].iter().all(|e| e.0 .0 <= t_off + 1_000_000), "no quedan flancos de reloj programados por adelantado");
    assert_eq!(sys.lines.pin_out[CK].last().map(|e| e.1), Some(Some(false)), "CK queda en reposo");
    let pulses = sys.lines.pin_out[CK].iter().filter(|e| e.1 == Some(true)).count();
    run(&mut sys, 100);
    assert_eq!(sys.lines.pin_out[CK].iter().filter(|e| e.1 == Some(true)).count(), pulses, "el reloj no sigue");
}

#[test]
fn a_third_character_in_continuous_receive_sets_oerr_and_stops_receiving() {
    let mut sys = system(&program(0x90, 0x90 & !0x20 | 0x10, &[]));
    run(&mut sys, 14);
    let t0 = sys.lines.pin_out[CK].iter().find(|e| e.1 == Some(true)).unwrap().0 .0;
    for i in 0..64u64 {
        sys.lines.drive_pin('C', 7, SimTime(t0 + i * 4_000_000), Some(true));
    }
    run(&mut sys, 150);
    assert_eq!(sys.bus.peek(RCSTA) & 0x02, 0x02, "OERR con el FIFO de dos lleno");
}

#[test]
fn slave_receives_with_the_external_clock_and_sends_one_bit_per_leading_edge() {
    // recibe: CSRC = 0, CREN
    let mut rx = system(&program(0x10, 0x90, &[]));
    let t0 = 60_000_000u64;
    for i in 0..8u64 {
        rx.lines.drive_pin('C', 7, SimTime(t0 + i * 8_000_000), Some(0x35u8 >> i & 1 != 0));
        rx.lines.drive_pin('C', 6, SimTime(t0 + i * 8_000_000 + 2_000_000), Some(true)); // flanco principal (SCKP = 0)
        rx.lines.drive_pin('C', 6, SimTime(t0 + i * 8_000_000 + 6_000_000), Some(false));
        // de vuelta: se muestrea
    }
    run(&mut rx, 150);
    assert_eq!(rx.bus.peek(PIR1) & 0x20, 0x20, "RCIF");
    assert_eq!(rx.bus.peek(RCREG), 0x35);
    // envía: CSRC = 0, TXEN, TXREG = 0x96
    let mut tx = system(&program(0x30, 0x80, &[movlw(0x96), movwf(TXREG)]));
    for i in 0..8u64 {
        tx.lines.drive_pin('C', 6, SimTime(t0 + i * 8_000_000), Some(true));
        tx.lines.drive_pin('C', 6, SimTime(t0 + i * 8_000_000 + 4_000_000), Some(false));
    }
    run(&mut tx, 150);
    let dt = &tx.lines.pin_out[DT];
    let mut byte = 0u8;
    for i in 0..8u64 {
        let l = level_at(dt, SimTime(t0 + i * 8_000_000 + 4_000_000)) == Some(true);
        byte |= (l as u8) << i;
    }
    assert_eq!(byte, 0x96);
    assert_eq!(tx.bus.peek(TXSTA) & 0x02, 0x02, "TRMT = 1: el registro de desplazamiento se vació");
}

#[test]
fn the_synchronous_slave_receives_while_the_core_sleeps_and_wakes_it() {
    let mut sys = system(&program(0x10, 0x90, &[0x0063, 0])); // SLEEP
    sys.bus.poke(0x8C, 0x20); // PIE1.RCIE
    sys.bus.poke(0x0B, 0x40); // PEIE
    let t0 = 100_000_000u64;
    for i in 0..8u64 {
        sys.lines.drive_pin('C', 7, SimTime(t0 + i * 8_000_000), Some(0x81u8 >> i & 1 != 0));
        sys.lines.drive_pin('C', 6, SimTime(t0 + i * 8_000_000 + 2_000_000), Some(true));
        sys.lines.drive_pin('C', 6, SimTime(t0 + i * 8_000_000 + 6_000_000), Some(false));
    }
    run(&mut sys, 40);
    assert!(sys.cpu.halted);
    run(&mut sys, 200);
    assert!(!sys.cpu.halted, "el carácter recibido durmiendo despertó al núcleo");
    assert_eq!(sys.bus.peek(RCREG), 0x81);
}

#[test]
fn the_synchronous_slave_ignores_sren_and_needs_cren_to_receive() {
    let mut sys = system(&program(0x10, 0xA0, &[])); // SREN sin CREN
    let t0 = 60_000_000u64;
    for i in 0..8u64 {
        sys.lines.drive_pin('C', 7, SimTime(t0 + i * 8_000_000), Some(true));
        sys.lines.drive_pin('C', 6, SimTime(t0 + i * 8_000_000 + 2_000_000), Some(true));
        sys.lines.drive_pin('C', 6, SimTime(t0 + i * 8_000_000 + 6_000_000), Some(false));
    }
    run(&mut sys, 150);
    assert_eq!(sys.bus.peek(PIR1) & 0x20, 0, "sin CREN el esclavo no recibe");
}
