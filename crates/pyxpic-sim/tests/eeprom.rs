//! La EEPROM de datos del PIC16F887 (DS40001291H capítulo 10): lectura, secuencia 55h/AAh, tiempo de escritura, WRERR, sueño, interrupciones y desgaste.

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::{Fill, ResetKind, System, TimingProfile};

fn system(program: &[u16]) -> System {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let sim = SimRegisters::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let electrical = ElectricalSpec::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut sys = System::new_with(&pack, &sim, Some(&electrical), Fill::Zero).unwrap_or_else(|e| panic!("{e}"));
    let config = ((0x3FFF & !0x7) | 0x4) & !0x8; // INTRC_NOCLKOUT, WDTE = 0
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
const BSF_RP1: u16 = 0x1703;
const BCF_RP0: u16 = 0x1283;
const BCF_RP1: u16 = 0x1303;
const EEDAT: u8 = 0x0C; // 10Ch (banco 2)
const EEADR: u8 = 0x0D; // 10Dh (banco 2)
const EECON1: u8 = 0x0C; // 18Ch (banco 3)
const EECON2: u8 = 0x0D; // 18Dh (banco 3)
const BSF_WR: u16 = 0x1400 | 1 << 7 | EECON1 as u16;
const BCF_WR: u16 = 0x1000 | 1 << 7 | EECON1 as u16;
const BSF_WREN: u16 = 0x1400 | 2 << 7 | EECON1 as u16;
const BSF_RD: u16 = 0x1400 | EECON1 as u16;

/// Selecciona el banco 2 (EEDAT, EEADR) o 3 (EECON1, EECON2) desde el 0.
fn bank2() -> Vec<u16> {
    vec![BCF_RP0, BSF_RP1]
}
fn bank3() -> Vec<u16> {
    vec![BSF_RP0, BSF_RP1]
}
fn bank0() -> Vec<u16> {
    vec![BCF_RP0, BCF_RP1]
}

/// Carga EEADR y EEDAT.
fn load(addr: u8, val: u8) -> Vec<u16> {
    let mut p = bank2();
    p.extend([movlw(addr), movwf(EEADR), movlw(val), movwf(EEDAT)]);
    p
}

/// La secuencia completa de escritura: WREN, 55h, AAh, WR. Devuelve también el índice de la instrucción `BSF WR`.
fn unlock_and_write() -> (Vec<u16>, usize) {
    let mut p = bank3();
    p.extend([BSF_WREN, movlw(0x55), movwf(EECON2), movlw(0xAA), movwf(EECON2)]);
    let at = p.len();
    p.push(BSF_WR);
    (p, at)
}

fn finish(mut p: Vec<u16>, tail_nops: usize) -> (Vec<u16>, usize) {
    p.extend(std::iter::repeat_n(NOP, tail_nops));
    let end = p.len();
    p.push(0x2800 | end as u16);
    (p, end)
}

fn run_to(sys: &mut System, pc: usize) {
    while (sys.cpu.pc as usize) < pc {
        assert!(sys.cpu.cycles < 50_000, "no llegó a {pc}");
        sys.step();
    }
}

fn eecon1(sys: &System) -> u8 {
    sys.bus.peek(0x18C)
}

#[test]
fn reading_copies_the_addressed_byte_to_eedat_and_clears_rd() {
    let mut p = bank2();
    p.extend([movlw(5), movwf(EEADR)]);
    p.extend(bank3());
    p.push(BSF_RD);
    p.extend(bank2());
    p.extend([0x0800 | EEDAT as u16, movwf(0x70)]); // MOVF EEDAT,W ; MOVWF 0x70
    let (p, end) = finish(p, 4);
    let mut sys = system(&p);
    sys.eeprom().unwrap()[5] = 0x3C;
    run_to(&mut sys, end);
    assert_eq!(sys.bus.peek(0x70), 0x3C);
    assert_eq!(eecon1(&sys) & 1, 0, "RD lo baja el hardware");
}

#[test]
fn an_erased_eeprom_reads_0xff() {
    let mut p = bank2();
    p.extend([movlw(200), movwf(EEADR)]);
    p.extend(bank3());
    p.push(BSF_RD);
    p.extend(bank2());
    p.extend([0x0800 | EEDAT as u16, movwf(0x70)]);
    let (p, end) = finish(p, 4);
    let mut sys = system(&p);
    run_to(&mut sys, end);
    assert_eq!(sys.bus.peek(0x70), 0xFF);
}

/// Corre una escritura completa y devuelve (sistema, ciclo del BSF WR, ciclo de EEIF).
fn write_run(timing: TimingProfile) -> (System, u64, u64) {
    let mut p = load(7, 0xA5);
    let (u, at) = unlock_and_write();
    let go_at = p.len() + at;
    p.extend(u);
    let (p, _) = finish(p, 10);
    let mut sys = system(&p);
    sys.analog.timing = timing;
    run_to(&mut sys, go_at + 1);
    let go_cycle = sys.cpu.cycles;
    while sys.events.iter().all(|e| e.0 != "EEIF") {
        assert!(sys.cpu.cycles < go_cycle + 20_000);
        sys.step();
    }
    let eeif = sys.events.iter().find(|e| e.0 == "EEIF").unwrap().1;
    (sys, go_cycle, eeif)
}

#[test]
fn a_write_takes_tdew_typical_and_sets_eeif_wr_and_the_byte() {
    // 5 ms (D122, típico) a 4 MHz = 5000 ciclos
    let (mut sys, go, eeif) = write_run(TimingProfile::Typical);
    assert_eq!(eeif - go, 5000);
    assert_eq!(sys.eeprom().unwrap()[7], 0xA5);
    assert_eq!(eecon1(&sys) & 0x02, 0, "WR baja al terminar");
    assert_eq!(eecon1(&sys) & 0x08, 0, "sin WRERR");
    assert_eq!(sys.bus.peek(0x0D) & 0x10, 0x10, "EEIF = PIR2<4>");
}

#[test]
fn the_worst_case_profile_uses_the_datasheet_maximum() {
    let (_, go, eeif) = write_run(TimingProfile::WorstCase);
    assert_eq!(eeif - go, 6000);
}

#[test]
fn wr_stays_set_during_the_write_and_the_program_cannot_clear_it() {
    let mut p = load(1, 0x11);
    let (u, at) = unlock_and_write();
    let go_at = p.len() + at;
    p.extend(u);
    p.push(BCF_WR); // el programa intenta bajar WR
    let after_bcf = p.len();
    let (p, _) = finish(p, 10);
    let mut sys = system(&p);
    run_to(&mut sys, after_bcf);
    assert_eq!(eecon1(&sys) & 0x02, 0x02, "WR sigue en 1");
    let _ = go_at;
    while sys.events.iter().all(|e| e.0 != "EEIF") {
        sys.step();
        assert!(sys.cpu.cycles < 20_000);
    }
    assert_eq!(sys.eeprom().unwrap()[1], 0x11, "y la escritura termina");
}

#[test]
fn a_write_without_the_unlock_sequence_does_nothing_and_wr_reads_zero() {
    let mut p = load(2, 0x22);
    p.extend(bank3());
    p.extend([BSF_WREN, BSF_WR]); // WREN = 1 pero sin 55h/AAh
    let (p, end) = finish(p, 6);
    let mut sys = system(&p);
    run_to(&mut sys, end);
    assert_eq!(eecon1(&sys) & 0x02, 0, "WR no se inició y queda en 0");
    assert_eq!(sys.eeprom().unwrap()[2], 0xFF);
    assert!(sys.warnings.iter().any(|w| w.contains("falta la secuencia 55h, AAh")), "{:?}", sys.warnings);
}

#[test]
fn a_write_with_wren_off_is_rejected() {
    let mut p = load(3, 0x33);
    p.extend(bank3());
    p.extend([movlw(0x55), movwf(EECON2), movlw(0xAA), movwf(EECON2), BSF_WR]); // la secuencia, pero WREN = 0
    let (p, end) = finish(p, 6);
    let mut sys = system(&p);
    run_to(&mut sys, end);
    assert_eq!(sys.eeprom().unwrap()[3], 0xFF);
    assert!(sys.warnings.iter().any(|w| w.contains("WREN = 0")), "{:?}", sys.warnings);
}

#[test]
fn an_interrupt_in_the_middle_of_the_sequence_breaks_it() {
    // 0: GOTO 6 ; 1..3: NOP ; 4: BCF INTF ; 5: RETFIE ; 6...: GIE y INTE, y la secuencia
    let mut p = vec![0x2806, NOP, NOP, NOP, 0x1000 | 1 << 7 | 0x0B, 0x0009];
    p.extend(load(4, 0x44));
    p.extend([0x1400 | 7 << 7 | 0x0B, 0x1400 | 4 << 7 | 0x0B]); // BSF INTCON,GIE ; BSF INTCON,INTE
    p.extend(bank3());
    p.extend([BSF_WREN, movlw(0x55), movwf(EECON2)]);
    let after_55 = p.len();
    p.extend([movlw(0xAA), movwf(EECON2), BSF_WR]);
    let (p, end) = finish(p, 8);
    let mut sys = system(&p);
    run_to(&mut sys, after_55);
    // llega INTF entre el 55h y el AAh
    let (a, b) = sys.bus.bit_of("INTF").unwrap();
    sys.bus.hw_set(a, 1 << b, 1 << b);
    run_to(&mut sys, end);
    assert!(sys.interrupts >= 1);
    assert_eq!(sys.eeprom().unwrap()[4], 0xFF, "la secuencia se rompió: no escribió");
    assert!(sys.warnings.iter().any(|w| w.contains("interrupción a mitad de la secuencia")), "{:?}", sys.warnings);
}

#[test]
fn a_reset_in_the_middle_of_a_write_sets_wrerr_and_keeps_the_old_byte_and_the_contents() {
    let mut p = load(6, 0x66);
    let (u, _) = unlock_and_write();
    p.extend(u);
    let (p, _) = finish(p, 30);
    let mut sys = system(&p);
    sys.eeprom().unwrap()[9] = 0x42; // otro byte: tiene que sobrevivir
    for _ in 0..30 {
        sys.step();
    }
    assert_eq!(eecon1(&sys) & 0x02, 0x02, "la escritura está en curso");
    sys.reset(ResetKind::Mclr, Fill::Zero);
    sys.step();
    assert_eq!(eecon1(&sys) & 0x08, 0x08, "WRERR = 1");
    assert_eq!(sys.eeprom().unwrap()[6], 0xFF, "el valor anterior (el datasheet no dice qué queda)");
    assert!(sys.warnings.iter().any(|w| w.contains("interrumpió una escritura")), "{:?}", sys.warnings);
    sys.reset(ResetKind::Por, Fill::Zero);
    assert_eq!(sys.eeprom().unwrap()[9], 0x42, "la EEPROM sobrevive a los reinicios, también al POR");
}

#[test]
fn the_write_goes_on_while_the_core_sleeps() {
    let mut p = vec![0x1400 | 4 << 7 | 0x0B]; // BSF INTE (para poder despertar desde fuera)
    p.extend(load(8, 0x88));
    let (u, _) = unlock_and_write();
    p.extend(u);
    p.push(0x0063); // SLEEP
    let (p, _) = finish(p, 4);
    let mut sys = system(&p);
    while !sys.cpu.halted {
        assert!(sys.cpu.cycles < 1_000);
        sys.step();
    }
    for _ in 0..5_500 {
        sys.step();
    }
    assert!(sys.cpu.halted, "sigue dormido");
    assert_eq!(sys.eeprom().unwrap()[8], 0x88, "terminó dormido");
    assert_eq!(sys.bus.peek(0x0D) & 0x10, 0x10, "EEIF sube");
}

#[test]
fn writing_a_byte_past_its_guaranteed_endurance_warns() {
    let mut p = load(10, 0x01);
    let (u, _) = unlock_and_write();
    p.extend(u);
    let (p, _) = finish(p, 10);
    let mut sys = system(&p);
    sys.eeprom_wear().unwrap()[10] = 100_000; // D120: 100 K mínimo
    while sys.events.iter().all(|e| e.0 != "EEIF") {
        sys.step();
        assert!(sys.cpu.cycles < 20_000);
    }
    assert!(sys.warnings.iter().any(|w| w.contains("D120") && w.contains("100001")), "{:?}", sys.warnings);
}

#[test]
fn bank_helper_programs_assemble_to_the_expected_addresses() {
    // protege las constantes de este archivo: EEDAT/EEADR en 10Ch/10Dh y EECON1/EECON2 en 18Ch/18Dh
    let mut sys = system(&{
        let mut p = bank2();
        p.extend([movlw(0x5A), movwf(EEADR)]);
        p.extend(bank0());
        p.extend([NOP, NOP]);
        p
    });
    for _ in 0..6 {
        sys.step();
    }
    assert_eq!(sys.bus.peek(0x10D), 0x5A);
}
