//! El oscilador interno del PIC16F887 (DS40001291H sección 4.5): reloj del reset, cambio de frecuencia con su tiempo físico y bits HTS/LTS/OSTS.

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::{Fill, System};

const HTS: u8 = 0x04;
const LTS: u8 = 0x02;
const OSTS: u8 = 0x08;
const OSCCON: u16 = 0x8F;

fn system(config: u16, program: &[u16]) -> System {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let sim = SimRegisters::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let electrical = ElectricalSpec::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut sys = System::new_with(&pack, &sim, Some(&electrical), Fill::Zero).unwrap_or_else(|e| panic!("{e}"));
    let words: Vec<(u32, u16)> = program.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, config)]).collect();
    sys.load_words(words);
    sys
}

/// CONFIG1 con FOSC = INTRC_NOCLKOUT (100) y todo lo demás en 1: WDTE = 1 queda activado; `wdt` lo apaga si es false.
fn internal_config(wdt: bool) -> u16 {
    let base = (0x3FFF & !0x7) | 0x4; // FOSC = 100
    if wdt {
        base
    } else {
        base & !0x8 // WDTE = 0
    }
}

/// BSF RP0 ; MOVLW `ircf` << 4 ; MOVWF OSCCON ; BCF RP0 ; y `nops` NOP
fn write_osccon(value: u8, nops: usize) -> Vec<u16> {
    let mut p = vec![0x1683, 0x3000 | value as u16, 0x0080 | (OSCCON & 0x7F), 0x1283];
    p.extend(std::iter::repeat_n(0u16, nops));
    p
}

fn tosc_ps(sys: &System) -> u64 {
    sys.cpu.tosc_ps
}

fn run(sys: &mut System, steps: usize) {
    for _ in 0..steps {
        sys.step();
    }
}

#[test]
fn after_reset_the_internal_oscillator_runs_at_4_mhz_with_hts_set() {
    let sys = system(internal_config(false), &[]);
    let v = sys.bus.peek(OSCCON);
    assert_eq!(v >> 4 & 7, 6, "IRCF = 110 tras el reset");
    assert_eq!(v & (HTS | LTS | OSTS), HTS, "HFINTOSC estable, LFINTOSC apagado (sin perro guardián), corriendo del interno");
    assert_eq!(tosc_ps(&sys), 250_000);
}

#[test]
fn an_external_clock_configuration_leaves_the_clock_alone_and_osts_set() {
    // FOSC = EXTRC_CLKOUT (111): el oscilador interno no es el reloj del sistema
    let mut sys = system(0x3FFF & !0x8, &write_osccon(0x70, 4));
    assert_eq!(sys.bus.peek(OSCCON) & OSTS, OSTS, "corre del oscilador primario");
    run(&mut sys, 8);
    assert_eq!(tosc_ps(&sys), 250_000, "escribir IRCF no cambia un reloj externo");
}

#[test]
fn switching_between_hfintosc_frequencies_takes_a_sync_not_a_startup() {
    // 4 MHz -> 8 MHz: T_viejo + T_nuevo = 0,375 µs, menos que lo que falta del ciclo de la escritura más el siguiente
    let mut sys = system(internal_config(false), &write_osccon(0x70, 6));
    run(&mut sys, 3); // BSF, MOVLW, MOVWF: la escritura termina el ciclo y el cambio aún no se aplicó
    assert_eq!(tosc_ps(&sys), 250_000, "hasta que el conmutador sincroniza, el reloj es el anterior");
    run(&mut sys, 2);
    assert_eq!(tosc_ps(&sys), 125_000, "8 MHz");
    assert_eq!(sys.bus.peek(OSCCON) & (HTS | LTS), HTS, "el HFINTOSC no se apagó: HTS sigue en 1");
    assert_eq!(sys.bus.peek(OSCCON) >> 4 & 7, 7);
}

#[test]
fn switching_to_31_khz_and_back_follows_the_datasheet_timing() {
    // 4 MHz -> 31 kHz sin perro guardián: se espera la sincronización (≈ 32,5 µs, acotada por 2·TOSC del más lento) y entonces HTS = 0, LTS = 1
    let mut prog = write_osccon(0x00, 60);
    prog.extend(write_osccon(0x70, 4)); // y de vuelta a 8 MHz
    let mut sys = system(internal_config(false), &prog);
    run(&mut sys, 3);
    assert_eq!(sys.bus.peek(OSCCON) & (HTS | LTS), HTS, "recién escrito: sigue en HFINTOSC");
    run(&mut sys, 20);
    assert_eq!(tosc_ps(&sys), 250_000, "a los 23 µs todavía no terminó la sincronización de 32,5 µs");
    run(&mut sys, 20);
    assert_eq!(tosc_ps(&sys), 32_258_064, "31 kHz (nominal)");
    assert_eq!(sys.bus.peek(OSCCON) & (HTS | LTS), LTS);
    assert!(sys.warnings.iter().any(|w| w.contains("31 kHz") && w.contains("LFINTOSC")), "el arranque del LFINTOSC no está en el datasheet y se avisa: {:?}", sys.warnings);
    // de vuelta: a 31 kHz un ciclo dura 129 µs, más que el arranque del HFINTOSC (6 µs típico) y la sincronización: el cambio se aplica en el ciclo siguiente
    let at = sys.cpu.pc as usize;
    assert!(at < 64 + 4, "{at}");
    while sys.cpu.pc < 66 {
        sys.step();
    }
    run(&mut sys, 4);
    assert_eq!(tosc_ps(&sys), 125_000);
    assert_eq!(sys.bus.peek(OSCCON) & (HTS | LTS), HTS);
}

#[test]
fn the_watchdog_keeps_lfintosc_running_so_lts_stays_set() {
    let sys = system(internal_config(true), &[]);
    assert_eq!(sys.bus.peek(OSCCON) & (HTS | LTS), HTS | LTS, "con el perro guardián el LFINTOSC no se apaga");
}
