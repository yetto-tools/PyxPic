//! Regresiones de la auditoría de fidelidad (DS40001291H §7.1 y §13.3.2, errata DS80000302K punto 2): Timer2 apagado y borrado de los divisores.

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::{Fill, System};

fn system(program: &[u16]) -> System {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap();
    let sim = SimRegisters::load(&dir).unwrap();
    let electrical = ElectricalSpec::load(&dir).unwrap();
    let mut sys = System::new_with(&pack, &sim, Some(&electrical), Fill::Zero).unwrap();
    sys.realistic_startup = false;
    sys.load_words(program.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, ((0x3FFF & !0x7) | 0x4) & !0x8)]));
    sys
}

const SSPBUF: u16 = 0x13;
const SSPCON: u16 = 0x14;
const SSPSTAT: u16 = 0x94;
const TRISC: u16 = 0x87;
const PIR1: u16 = 0x0C;
const T2CON: u16 = 0x12;
const TMR2: u16 = 0x11;
const PR2: u16 = 0x92;

fn movlw(k: u8) -> u16 {
    0x3000 | k as u16
}
fn movwf(f: u16) -> u16 {
    0x0080 | (f & 0x7F)
}
const BSF_RP0: u16 = 0x1683;
const BCF_RP0: u16 = 0x1283;
const NOP: u16 = 0;

fn cycles(sys: &mut System, n: u64) {
    let end = sys.cpu.cycles + n;
    while sys.cpu.cycles < end {
        sys.step();
    }
}

// ---------------------------------------------------------------- SPI con Timer2 apagado

/// SSPM = 0011 (TMR2/2), CKE = 1, PR2 = 3, T2CON = `t2con` y luego se carga SSPBUF.
fn spi_with_t2con(t2con: u8) -> System {
    let mut p = vec![BSF_RP0, movlw(3), movwf(PR2), movlw(0xD7), movwf(TRISC), movlw(0x40), movwf(SSPSTAT), BCF_RP0, movlw(0x23), movwf(SSPCON), movlw(t2con), movwf(T2CON), movlw(0xA5), movwf(SSPBUF)];
    p.extend(vec![NOP; 200]);
    system(&p)
}

fn sck_edges(sys: &System) -> usize {
    sys.lines.spi_sck_out.len()
}
fn bf_sspif(sys: &System) -> (bool, bool) {
    (sys.bus.peek(SSPSTAT) & 1 != 0, sys.bus.peek(PIR1) & 0x08 != 0)
}

#[test]
fn spi_tmr2_mode_needs_timer2_running() {
    // con T2CON = 0x04 (TMR2ON): 8 bits de 8 ciclos (PR2 = 3: 2·4·1 TCY) = 64 ciclos
    let mut on = spi_with_t2con(0x04);
    cycles(&mut on, 100);
    assert_eq!(sck_edges(&on), 16, "reloj activo: 8 pulsos");
    assert_eq!(bf_sspif(&on), (true, true));
    // con Timer2 parado no hay reloj: ni un flanco, ni BF ni SSPIF, por mucho que se espere
    let mut off = spi_with_t2con(0x00);
    cycles(&mut off, 400);
    assert_eq!(sck_edges(&off), 0, "sin Timer2 no hay SCK");
    assert_eq!(bf_sspif(&off), (false, false));
}

#[test]
fn spi_tmr2_mode_pauses_when_timer2_stops_and_resumes_where_it_was() {
    let mut sys = spi_with_t2con(0x04);
    cycles(&mut sys, 40); // a mitad del byte
    let edges = sck_edges(&sys);
    assert!(edges > 0 && edges < 16, "{edges}");
    sys.bus.poke(T2CON, 0x00); // Timer2 parado
    cycles(&mut sys, 300);
    assert_eq!(sck_edges(&sys), edges, "parado: no avanza");
    assert_eq!(bf_sspif(&sys), (false, false));
    sys.bus.poke(T2CON, 0x04);
    cycles(&mut sys, 100);
    assert_eq!(sck_edges(&sys), 16, "al volver el reloj termina el byte");
    assert_eq!(bf_sspif(&sys), (true, true));
}

#[test]
fn the_fixed_rate_modes_do_not_depend_on_timer2() {
    // FOSC/4, /16 y /64 (SSPM = 0000, 0001, 0010) con Timer2 apagado transmiten igual
    for (m, tcy) in [(0u8, 1u64), (1, 4), (2, 16)] {
        let mut p = vec![BSF_RP0, movlw(0xD7), movwf(TRISC), movlw(0x40), movwf(SSPSTAT), BCF_RP0, movlw(0x20 | m), movwf(SSPCON), movlw(0xA5), movwf(SSPBUF)];
        p.extend(vec![NOP; 300]);
        let mut sys = system(&p);
        cycles(&mut sys, 8 * tcy + 20);
        assert_eq!(sck_edges(&sys), 16, "SSPM {m}");
        assert_eq!(bf_sspif(&sys), (true, true), "SSPM {m}");
    }
}

// ---------------------------------------------------------------- Timer2: escribir TMR2 o T2CON borra preescalador y postescalador

/// PR2 = 3, T2CON = 0x1C (1:1, post 1:4) y `at10` en la instrucción 10 (contada desde el arranque del programa); devuelve el primer ciclo con TMR2IF.
fn first_tmr2if(at10: u16, nops_before: usize) -> u64 {
    let mut p = vec![BSF_RP0, movlw(3), movwf(PR2), BCF_RP0, movlw(0x1C), movwf(T2CON)];
    p.extend(vec![NOP; nops_before]);
    p.push(at10);
    p.extend(vec![NOP; 100]);
    let mut sys = system(&p);
    for _ in 0..200 {
        sys.step();
        if sys.bus.peek(PIR1) & 0x02 != 0 {
            return sys.cpu.cycles;
        }
    }
    panic!("TMR2IF no llegó");
}

#[test]
fn writing_t2con_or_tmr2_clears_both_dividers() {
    let base = first_tmr2if(NOP, 6);
    // la escritura de T2CON con el mismo valor (instrucción 13 = ciclo 14) reinicia las cuatro coincidencias: la bandera no puede llegar antes de 4 períodos después
    let mut p = vec![BSF_RP0, movlw(3), movwf(PR2), BCF_RP0, movlw(0x1C), movwf(T2CON)];
    p.extend(vec![NOP; 6]);
    p.extend([movwf(T2CON)]);
    p.extend(vec![NOP; 100]);
    let mut sys = system(&p);
    let write_cycle = 6 + 6 + 1 + 1; // 6 de preparación + 6 NOP + MOVWF (ya cargado W = 0x1C)
    let mut first = 0;
    for _ in 0..200 {
        sys.step();
        if sys.bus.peek(PIR1) & 0x02 != 0 {
            first = sys.cpu.cycles;
            break;
        }
    }
    // TMR2 conserva su valor: la primera coincidencia puede llegar enseguida, pero hacen falta cuatro (la primera parcial y tres períodos completos de 4 ciclos)
    assert!(first >= write_cycle as u64 + 3 * 4, "TMR2IF en el ciclo {first}: debían hacer falta 4 coincidencias nuevas tras la escritura del ciclo {write_cycle}");
    assert!(first > base, "la escritura retrasa la bandera ({first} contra {base})");
}

#[test]
fn clrf_tmr2_also_clears_the_postscaler() {
    let mut p = vec![BSF_RP0, movlw(3), movwf(PR2), BCF_RP0, movlw(0x1C), movwf(T2CON)];
    p.extend(vec![NOP; 6]);
    p.push(0x0191); // CLRF TMR2 (0x11)
    p.extend(vec![NOP; 100]);
    let mut sys = system(&p);
    let write_cycle = 6 + 6 + 1;
    let mut first = 0;
    for _ in 0..200 {
        sys.step();
        if sys.bus.peek(PIR1) & 0x02 != 0 {
            first = sys.cpu.cycles;
            break;
        }
    }
    assert!(first >= write_cycle as u64 + 4 * 4 - 3, "TMR2IF en el ciclo {first}");
    let _ = TMR2;
}
