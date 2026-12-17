//! La capa digital de los puertos del PIC16F887 (DS40001291H capítulo 3): lectura de pines, pull-ups, ANSEL, INT y cambio de nivel en PORTB.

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
    sys.bus.poke(0x189, 0); // ANSELH = 0: PORTB digital
    sys
}

const PORTB: u16 = 0x06;
const TRISB: u16 = 0x86;
const INTCON: u16 = 0x0B;

fn prog(words: &[u16]) -> Vec<u16> {
    let mut p = words.to_vec();
    p.extend([0; 40]);
    let end = p.len() as u16;
    p.push(0x2800 | end);
    p
}

fn steps(sys: &mut System, n: usize) {
    for _ in 0..n {
        sys.step();
    }
}

const READ_B: [u16; 2] = [0x0800 | PORTB, 0x00A0]; // MOVF PORTB,W ; MOVWF 0x20

#[test]
fn portb_reads_the_pins_driven_from_outside() {
    let mut sys = system(&prog(&READ_B));
    sys.lines.drive_pin('B', 1, SimTime(1), Some(true));
    sys.lines.drive_pin('B', 3, SimTime(1), Some(true));
    steps(&mut sys, 3);
    assert_eq!(sys.bus.peek(0x20), 0b0000_1010);
}

#[test]
fn a_floating_input_reads_zero_and_warns_but_a_weak_pullup_reads_one() {
    let mut sys = system(&prog(&READ_B));
    steps(&mut sys, 3);
    assert_eq!(sys.bus.peek(0x20), 0);
    assert!(sys.warnings.iter().any(|w| w.contains("RB0") && w.contains("flotante")), "{:?}", sys.warnings);
    let mut sys = system(&prog(&READ_B));
    sys.bus.poke(0x81, 0x7F); // RBPU = 0
    sys.bus.poke(0x95, 0b0000_0110); // WPUB<2:1>
    steps(&mut sys, 3);
    assert_eq!(sys.bus.peek(0x20), 0b0000_0110, "solo los pines con WPUB");
    // una salida no tiene pull-up
    let mut sys = system(&prog(&READ_B));
    sys.bus.poke(0x81, 0x7F);
    sys.bus.poke(0x95, 0xFF);
    sys.bus.poke(TRISB, 0xFD); // RB1 salida con latch 0
    steps(&mut sys, 3);
    assert_eq!(sys.bus.peek(0x20), 0b1111_1101);
}

#[test]
fn an_analog_pin_always_reads_zero_even_when_driven() {
    let mut sys = system(&prog(&READ_B));
    sys.bus.poke(0x189, 0b0000_0100); // ANS10 = RB1/AN10
    sys.lines.drive_pin('B', 1, SimTime(1), Some(true));
    sys.lines.drive_pin('B', 2, SimTime(1), Some(true));
    steps(&mut sys, 3);
    assert_eq!(sys.bus.peek(0x20), 0b0000_0100, "RB1 analógico lee 0, RB2 digital lee 1");
}

#[test]
fn bsf_on_an_output_that_reads_zero_clears_its_latch_the_classic_rmw_problem() {
    // RB1 es salida con latch 1 pero está en modo analógico (lee 0): BSF PORTB,0 lee 0 en RB1 y lo escribe de vuelta
    let mut sys = system(&prog(&[0x1406])); // BSF PORTB,0
    sys.bus.poke(TRISB, 0xFD);
    sys.bus.poke(0x189, 0b0000_0100);
    sys.bus.poke(PORTB, 0b0000_0010);
    steps(&mut sys, 3);
    assert_eq!(sys.bus.peek(PORTB) & 0b11, 0b01, "RB0 se puso, RB1 se borró");
}

#[test]
fn output_levels_are_recorded_as_waveforms_and_pin_level_follows_the_latch() {
    let mut sys = system(&prog(&[0, 0, 0x0186 /* CLRF PORTB */]));
    sys.bus.poke(TRISB, 0xFE);
    sys.bus.poke(PORTB, 1);
    steps(&mut sys, 2);
    assert!(sys.lines.pin_level('B', 0));
    steps(&mut sys, 4);
    assert!(!sys.lines.pin_level('B', 0));
    let h = &sys.lines.pin_out[8];
    assert_eq!(h.iter().map(|e| e.1).collect::<Vec<_>>(), vec![Some(true), Some(false)], "{h:?}");
}

#[test]
fn int_sets_intf_on_the_selected_edge() {
    for rising in [true, false] {
        let mut sys = system(&prog(&[]));
        sys.bus.poke(0x81, if rising { 0xFF } else { 0xBF }); // INTEDG
        sys.lines.drive_pin('B', 0, SimTime(1), Some(!rising));
        steps(&mut sys, 5);
        assert_eq!(sys.bus.peek(INTCON) & 2, 0, "sin flanco todavía (rising {rising})");
        sys.lines.drive_pin('B', 0, SimTime(sys.cpu.time.0 + 100_000), Some(rising));
        steps(&mut sys, 3);
        assert_eq!(sys.bus.peek(INTCON) & 2, 2, "INTF con el flanco elegido (rising {rising})");
    }
    // el flanco contrario no la sube
    let mut sys = system(&prog(&[]));
    sys.bus.poke(0x81, 0xFF);
    sys.lines.drive_pin('B', 0, SimTime(1), Some(true));
    steps(&mut sys, 5);
    sys.bus.poke(INTCON, 0);
    sys.lines.drive_pin('B', 0, SimTime(sys.cpu.time.0 + 100_000), Some(false));
    steps(&mut sys, 3);
    assert_eq!(sys.bus.peek(INTCON) & 2, 0, "con INTEDG = 1 la bajada no cuenta");
}

#[test]
fn a_glitch_shorter_than_a_cycle_still_sets_intf() {
    let mut sys = system(&prog(&[]));
    sys.bus.poke(0x81, 0xFF);
    sys.lines.drive_pin('B', 0, SimTime(1), Some(false));
    steps(&mut sys, 5);
    let t = sys.cpu.time.0 + 100_000;
    sys.lines.drive_pin('B', 0, SimTime(t), Some(true));
    sys.lines.drive_pin('B', 0, SimTime(t + 50_000), Some(false)); // 50 ns: un cuarto de ciclo
    steps(&mut sys, 3);
    assert_eq!(sys.bus.peek(INTCON) & 2, 2);
}

#[test]
fn interrupt_on_change_keeps_rbif_set_until_portb_is_read() {
    // lee PORTB al cabo de un rato (MOVF PORTB,W) y después borra RBIF
    let mut p = vec![0; 30];
    p.extend([0x0800 | PORTB, 0x100B]); // MOVF PORTB,W ; BCF INTCON,RBIF
    let mut sys = system(&prog(&p));
    sys.bus.poke(0x96, 0x10); // IOCB<4>
    steps(&mut sys, 3);
    assert_eq!(sys.bus.peek(INTCON) & 1, 0);
    sys.lines.drive_pin('B', 4, SimTime(sys.cpu.time.0 + 100_000), Some(true));
    steps(&mut sys, 3);
    assert_eq!(sys.bus.peek(INTCON) & 1, 1, "RBIF por el cambio");
    sys.bus.poke(INTCON, 0); // borrarla sin leer PORTB no sirve: la diferencia sigue
    steps(&mut sys, 3);
    assert_eq!(sys.bus.peek(INTCON) & 1, 1, "se vuelve a levantar mientras dura el desajuste");
    while sys.cpu.pc < 32 {
        sys.step();
    }
    steps(&mut sys, 4);
    assert_eq!(sys.bus.peek(INTCON) & 1, 0, "tras leer PORTB y borrarla queda borrada");
}

#[test]
fn pins_without_ioc_or_configured_as_outputs_do_not_set_rbif() {
    let mut sys = system(&prog(&[]));
    sys.bus.poke(0x96, 0x20); // solo IOCB<5>
    sys.lines.drive_pin('B', 4, SimTime(sys.cpu.time.0 + 100_000), Some(true));
    steps(&mut sys, 5);
    assert_eq!(sys.bus.peek(INTCON) & 1, 0, "RB4 no tiene IOCB");
    let mut sys = system(&prog(&[]));
    sys.bus.poke(0x96, 0x20);
    sys.bus.poke(TRISB, 0xDF); // RB5 salida
    sys.lines.drive_pin('B', 5, SimTime(sys.cpu.time.0 + 100_000), Some(true));
    steps(&mut sys, 5);
    steps(&mut sys, 3);
    sys.bus.poke(PORTB, 0x20); // el latch de la salida cambia (como si lo escribiera un periférico)
    steps(&mut sys, 3);
    assert_eq!(sys.bus.peek(INTCON) & 1, 0, "una salida queda fuera");
}
