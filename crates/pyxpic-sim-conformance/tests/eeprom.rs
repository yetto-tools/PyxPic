//! La EEPROM de datos del motor nuevo contra la del simulador viejo: mismo contenido, mismas reglas de la secuencia, WRERR en un reinicio y mismo tiempo de escritura
//! (con el máximo de D122, que es el que usa el viejo): EEIF sube en el mismo ciclo.

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_pic14::hex::Image;
use pyxpic_pic14::sim::Sim;
use pyxpic_sim::{Fill, ResetKind, System, TimingProfile};

const NOP: u16 = 0;
fn movlw(k: u8) -> u16 {
    0x3000 | k as u16
}
fn movwf(f: u8) -> u16 {
    0x0080 | f as u16
}
const BANK2: [u16; 2] = [0x1283, 0x1703]; // BCF RP0 ; BSF RP1
const BANK3: [u16; 2] = [0x1683, 0x1703]; // BSF RP0 ; BSF RP1
const BSF_WR: u16 = 0x1400 | 1 << 7 | 0x0C;
const BSF_WREN: u16 = 0x1400 | 2 << 7 | 0x0C;

fn write_program(addr: u8, val: u8, with_sequence: bool) -> (Vec<u16>, usize) {
    let mut p: Vec<u16> = BANK2.to_vec();
    p.extend([movlw(addr), movwf(0x0D), movlw(val), movwf(0x0C)]);
    p.extend(BANK3);
    p.push(BSF_WREN);
    if with_sequence {
        p.extend([movlw(0x55), movwf(0x0D), movlw(0xAA), movwf(0x0D)]);
    }
    p.push(BSF_WR);
    p.extend(std::iter::repeat_n(NOP, 30));
    let end = p.len();
    p.push(0x2800 | end as u16);
    (p, end)
}

fn old(words: &[u16]) -> Sim {
    let mut img = Image::new();
    img.extend(0, words).unwrap();
    Sim::new(&img)
}

fn new_sys(words: &[u16]) -> System {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap();
    let sim = SimRegisters::load(&dir).unwrap();
    let e = ElectricalSpec::load(&dir).unwrap();
    let mut sys = System::new_with(&pack, &sim, Some(&e), Fill::Zero).unwrap();
    sys.realistic_startup = false;
    sys.analog.timing = TimingProfile::WorstCase; // el viejo usa TDEW máximo (6 ms)
    sys.load_words(words.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x20E4)]));
    sys
}

#[test]
fn a_full_write_gives_the_same_byte_and_the_same_eeif_cycle() {
    let (p, end) = write_program(7, 0xA5, true);
    let mut o = old(&p);
    let mut n = new_sys(&p);
    let mut old_eeif = None;
    while (o.pc as usize) < end || old_eeif.is_none() {
        o.step();
        if old_eeif.is_none() && o.read(0x0D) & 0x10 != 0 {
            old_eeif = Some(o.cycles);
        }
        assert!(o.cycles < 20_000);
    }
    while n.events.iter().all(|e| e.0 != "EEIF") {
        n.step();
        assert!(n.cpu.cycles < 20_000);
    }
    let new_eeif = n.events.iter().find(|e| e.0 == "EEIF").unwrap().1;
    assert_eq!(n.eeprom().unwrap()[7], o.eeprom[7]);
    assert_eq!(o.eeprom[7], 0xA5);
    assert_eq!(new_eeif, old_eeif.unwrap(), "mismo ciclo de EEIF");
    assert_eq!(n.bus.peek(0x18C) & 0x0B, o.read(0x18C) & 0x0B, "WRERR, WR y RD igual");
}

#[test]
fn without_the_unlock_sequence_neither_writes_and_both_say_so() {
    let (p, end) = write_program(2, 0x22, false);
    let mut o = old(&p);
    let mut n = new_sys(&p);
    while (o.pc as usize) < end {
        o.step();
    }
    while (n.cpu.pc as usize) < end {
        n.step();
    }
    assert_eq!((n.eeprom().unwrap()[2], o.eeprom[2]), (0xFF, 0xFF));
    assert_eq!(n.bus.peek(0x18C) & 0x02, o.read(0x18C) & 0x02, "WR queda en 0 en los dos");
    assert!(!o.eeprom_violations.is_empty());
    assert!(n.warnings.iter().any(|w| w.contains("falta la secuencia")));
}

#[test]
fn a_reset_in_the_middle_sets_wrerr_and_keeps_the_old_byte_in_both() {
    let (p, _) = write_program(6, 0x66, true);
    let mut o = old(&p);
    let mut n = new_sys(&p);
    for _ in 0..30 {
        o.step();
        n.step();
    }
    o.reset();
    n.reset(ResetKind::Mclr, Fill::Zero);
    n.step();
    assert_eq!(n.bus.peek(0x18C) & 0x08, o.read(0x18C) & 0x08, "WRERR");
    assert_eq!(o.read(0x18C) & 0x08, 0x08);
    assert_eq!((n.eeprom().unwrap()[6], o.eeprom[6]), (0xFF, 0xFF));
}
