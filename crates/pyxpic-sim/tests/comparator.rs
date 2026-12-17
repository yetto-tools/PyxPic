//! Los comparadores, CVREF, la referencia fija y el latch SR del PIC16F887 (DS40001291H capítulo 8).

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::{ErrorProfile, Fill, SimTime, System, TimingProfile};

fn system_cfg(config: u16, program: &[u16]) -> System {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let sim = SimRegisters::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let electrical = ElectricalSpec::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut sys = System::new_with(&pack, &sim, Some(&electrical), Fill::Zero).unwrap_or_else(|e| panic!("{e}"));
    sys.load_words(program.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, config)]));
    sys
}

/// FOSC = INTRC_NOCLKOUT, WDTE = 0.
fn system(program: &[u16]) -> System {
    system_cfg(((0x3FFF & !0x7) | 0x4) & !0x8, program)
}

const NOP: u16 = 0;
fn nops(n: usize) -> Vec<u16> {
    let mut p = vec![NOP; n];
    let end = p.len();
    p.push(0x2800 | end as u16);
    p
}

const CM1CON0: u16 = 0x107;
const CM2CON0: u16 = 0x108;
const CM2CON1: u16 = 0x109;
const SRCON: u16 = 0x185;
const VRCON: u16 = 0x097;
const PIR2: u16 = 0x00D;

const C1ON: u8 = 0x80;
const C1OE: u8 = 0x20;
const C1POL: u8 = 0x10;
const C1R: u8 = 0x04;

/// Pines (canales de AnalogEnv = número ANn): C1IN+ = RA3/AN3, C2IN+ = RA2/AN2, C12IN0- = RA0/AN0, C12IN1- = RA1/AN1.
const AN_C1_POS: usize = 3;
const AN_C2_POS: usize = 2;
const AN_NEG0: usize = 0;
const AN_NEG1: usize = 1;

fn c1out(sys: &System) -> bool {
    sys.bus.peek(CM1CON0) & 0x40 != 0
}
fn c1if(sys: &System) -> bool {
    sys.bus.peek(PIR2) & 0x20 != 0
}

fn run_us(sys: &mut System, us: f64) {
    let t = SimTime(sys.cpu.time.0 + (us * 1e6) as u64);
    while sys.cpu.time < t {
        assert!(sys.cpu.cycles < 5_000_000);
        sys.step();
    }
}

#[test]
fn the_output_follows_the_inputs_and_the_polarity_inverts_it() {
    let mut sys = system(&nops(400));
    sys.analog.set_input(AN_C1_POS, 2.0, 0.0);
    sys.analog.set_input(AN_NEG0, 1.0, 0.0);
    sys.bus.poke(CM1CON0, C1ON); // C1ON, CH = 00 (C12IN0-), C1R = 0 (C1IN+)
    run_us(&mut sys, 30.0);
    assert!(c1out(&sys), "V+ > V-: C1OUT = 1 (tabla 8-1)");
    sys.analog.set_input(AN_C1_POS, 0.5, 0.0);
    run_us(&mut sys, 30.0);
    assert!(!c1out(&sys), "V+ < V-: C1OUT = 0");
    sys.bus.poke(CM1CON0, C1ON | C1POL);
    run_us(&mut sys, 30.0);
    assert!(c1out(&sys), "con C1POL = 1 la salida se invierte");
    // el espejo MC1OUT de CM2CON1 copia la salida
    assert_eq!(sys.bus.peek(CM2CON1) >> 7 & 1, 1);
    // apagado, la salida es 0
    sys.bus.poke(CM1CON0, C1POL);
    run_us(&mut sys, 30.0);
    assert!(!c1out(&sys));
}

#[test]
fn the_channel_bits_pick_the_inverting_input() {
    let mut sys = system(&nops(300));
    sys.analog.set_input(AN_C1_POS, 1.5, 0.0);
    sys.analog.set_input(AN_NEG0, 2.0, 0.0);
    sys.analog.set_input(AN_NEG1, 1.0, 0.0);
    sys.bus.poke(CM1CON0, C1ON); // CH = 00: C12IN0- (2,0 V)
    run_us(&mut sys, 30.0);
    assert!(!c1out(&sys));
    sys.bus.poke(CM1CON0, C1ON | 0x01); // CH = 01: C12IN1- (1,0 V)
    run_us(&mut sys, 30.0);
    assert!(c1out(&sys));
}

#[test]
fn a_worst_case_offset_flips_a_close_comparison_that_an_ideal_comparator_gets_right() {
    // V+ = 0,995 V frente a V- = 1,000 V: −5 mV. Con +10 mV de offset (máximo de CM01) la salida pasa a 1
    let read = |profile: ErrorProfile| {
        let mut sys = system(&nops(300));
        sys.analog.adc_errors = profile;
        sys.analog.set_input(AN_C1_POS, 0.995, 0.0);
        sys.analog.set_input(AN_NEG0, 1.0, 0.0);
        sys.bus.poke(CM1CON0, C1ON);
        run_us(&mut sys, 30.0);
        c1out(&sys)
    };
    assert!(!read(ErrorProfile::Ideal));
    assert!(read(ErrorProfile::WorstCase));
    // un chip concreto: el mismo (offset reproducible con la semilla) y dentro de ±10 mV
    assert_eq!(read(ErrorProfile::Sampled(3)), read(ErrorProfile::Sampled(3)));
}

#[test]
fn the_response_time_delays_the_output_by_whole_cycles_at_high_clock_rates() {
    // 20 MHz: un ciclo dura 200 ns. Subiendo: 200 ns típico (≤ 2 ciclos) y 1000 ns máximo (≥ 5 ciclos)
    let cycles_to_rise = |timing: TimingProfile| {
        let mut sys = system(&nops(400));
        sys.analog.timing = timing;
        sys.analog.set_input(AN_C1_POS, 0.5, 0.0);
        sys.analog.set_input(AN_NEG0, 1.0, 0.0);
        sys.bus.poke(CM1CON0, C1ON);
        sys.set_clock_hz(20_000_000);
        run_us(&mut sys, 30.0); // asentamiento de la polarización
        assert!(!c1out(&sys));
        sys.analog.set_input(AN_C1_POS, 2.0, 0.0);
        let from = sys.cpu.cycles;
        while !c1out(&sys) {
            sys.step();
            assert!(sys.cpu.cycles < from + 100);
        }
        sys.cpu.cycles - from
    };
    assert!(cycles_to_rise(TimingProfile::Typical) <= 2, "{}", cycles_to_rise(TimingProfile::Typical));
    assert!(cycles_to_rise(TimingProfile::WorstCase) >= 5, "{}", cycles_to_rise(TimingProfile::WorstCase));
}

#[test]
fn bias_settling_holds_the_output_for_about_a_microsecond_after_enabling() {
    // 20 MHz: tras encender, durante ~1 µs la salida no se actualiza
    let mut sys = system(&nops(200));
    sys.analog.set_input(AN_C1_POS, 2.0, 0.0);
    sys.analog.set_input(AN_NEG0, 1.0, 0.0);
    sys.set_clock_hz(20_000_000);
    sys.bus.poke(CM1CON0, C1ON);
    sys.step();
    sys.step();
    assert!(!c1out(&sys), "la polarización todavía no se asentó");
    run_us(&mut sys, 3.0);
    assert!(c1out(&sys));
}

#[test]
fn the_interrupt_flag_follows_the_mismatch_edge_not_every_change() {
    // MOVF CM1CON0,W en el medio rearma el latch de desajuste
    let mut p = vec![NOP; 100];
    p.extend([0x1283, 0x1703]); // banco 2: BCF RP0 ; BSF RP1
    let read_at = p.len();
    p.push(0x0800 | 0x07); // MOVF CM1CON0,W
    p.extend(vec![NOP; 200]);
    let end = p.len();
    p.push(0x2800 | end as u16);
    let mut sys = system(&p);
    sys.analog.set_input(AN_C1_POS, 0.5, 0.0);
    sys.analog.set_input(AN_NEG0, 1.0, 0.0);
    sys.bus.poke(CM1CON0, C1ON);
    run_us(&mut sys, 30.0);
    assert!(!c1out(&sys) && !c1if(&sys), "salida 0 y sin bandera");
    // 0 -> 1: el desajuste aparece y sube C1IF
    sys.analog.set_input(AN_C1_POS, 2.0, 0.0);
    run_us(&mut sys, 10.0);
    assert!(c1out(&sys) && c1if(&sys), "C1IF por el flanco del desajuste");
    // el programa la borra; 1 -> 0 vuelve a la lectura anterior (0): el desajuste desaparece, NO sube
    sys.bus.poke(PIR2, sys.bus.peek(PIR2) & !0x20);
    sys.analog.set_input(AN_C1_POS, 0.5, 0.0);
    run_us(&mut sys, 10.0);
    assert!(!c1out(&sys));
    assert!(!c1if(&sys), "la vuelta al estado anterior no levanta la bandera");
    // 0 -> 1 otra vez: desajuste de nuevo, sube
    sys.analog.set_input(AN_C1_POS, 2.0, 0.0);
    run_us(&mut sys, 10.0);
    assert!(c1if(&sys));
    // el programa borra la bandera pero el desajuste sigue (la salida sigue en 1): NO vuelve a subir (8.4: sube por el flanco del desajuste, no por su nivel)
    sys.bus.poke(PIR2, sys.bus.peek(PIR2) & !0x20);
    run_us(&mut sys, 20.0);
    assert!(c1out(&sys) && !c1if(&sys), "con el desajuste persistente la bandera borrada no se vuelve a levantar sola");
    while (sys.cpu.pc as usize) <= read_at {
        sys.step();
    }
    // la lectura (MOVF CM1CON0) rearmó el latch con salida 1: ahora el desajuste está en 0 y un cambio a 0 sí levanta la bandera
    sys.analog.set_input(AN_C1_POS, 0.5, 0.0);
    run_us(&mut sys, 10.0);
    assert!(!c1out(&sys) && c1if(&sys), "tras leer CMxCON0 el cambio vuelve a levantar la bandera");
}

#[test]
fn a_comparator_input_outside_the_common_mode_range_warns() {
    let mut sys = system(&nops(300));
    sys.analog.set_input(AN_C1_POS, 4.2, 0.0); // por encima de VDD − 1,5 V = 3,5 V
    sys.analog.set_input(AN_NEG0, 1.0, 0.0);
    sys.bus.poke(CM1CON0, C1ON);
    run_us(&mut sys, 30.0);
    assert!(sys.warnings.iter().any(|w| w.contains("modo común") && w.contains("CM02")), "{:?}", sys.warnings);
}

// ------------------------------------------------------------------ CVREF y referencia fija, vistos por el ADC (canales 14 y 15)
const MOVLW: u16 = 0x3000;
fn movlw(k: u8) -> u16 {
    MOVLW | k as u16
}

/// Convierte el canal `ch` con el ADC (FOSC/8, ADON) y deja el resultado a la izquierda en ADRESH:ADRESL.
fn adc_channel(ch: u8, wait_nops: usize) -> Vec<u16> {
    let adcon0 = 0x41 | (ch << 2);
    let mut p = vec![movlw(adcon0), 0x0080 | 0x1F];
    p.extend(std::iter::repeat_n(NOP, wait_nops));
    p.push(0x1400 | 1 << 7 | 0x1F); // BSF ADCON0,GO
    p.extend(std::iter::repeat_n(NOP, 60));
    let end = p.len();
    p.push(0x2800 | end as u16);
    p
}

fn adc_code(sys: &System) -> u16 {
    (sys.bus.peek(0x1E) as u16) << 2 | (sys.bus.peek(0x9E) >> 6) as u16
}

#[test]
fn cvref_follows_equation_8_1_in_both_ranges_and_the_adc_can_read_it() {
    // VDD = 5 V. VRR = 0 (alto), VR = 8: 5/4 + 8·5/32 = 2,5 V -> 512. VRR = 1 (bajo), VR = 12: 12/24 · 5 = 2,5 V -> 512. VRR = 0, VR = 0: 1,25 V -> 256
    for (vrcon, expect) in [(0x80 | 0x08, 512u16), (0x80 | 0x20 | 12, 512), (0x80, 256), (0x80 | 0x20 | 24 / 2, 512)] {
        let mut sys = system(&adc_channel(14, 40));
        sys.analog.adc_errors = ErrorProfile::Ideal;
        sys.bus.poke(VRCON, vrcon);
        for _ in 0..140 {
            sys.step();
        }
        assert_eq!(adc_code(&sys), expect, "VRCON = {vrcon:#04x}");
    }
}

#[test]
fn cvref_is_off_without_vren_and_the_adc_reads_zero_and_says_why() {
    let mut sys = system(&adc_channel(14, 40));
    sys.analog.adc_errors = ErrorProfile::Ideal;
    for _ in 0..140 {
        sys.step();
    }
    assert_eq!(adc_code(&sys), 0);
    assert!(sys.warnings.iter().any(|w| w.contains("canal 14") && w.contains("VREN")), "{:?}", sys.warnings);
}

#[test]
fn the_fixed_reference_is_on_while_the_hfintosc_runs_even_with_fvren_clear() {
    // 0,6 V / 5 V · 1024 = 123
    let mut sys = system(&adc_channel(15, 40));
    sys.analog.adc_errors = ErrorProfile::Ideal;
    for _ in 0..140 {
        sys.step();
    }
    assert!((122..=124).contains(&adc_code(&sys)), "0,6 V de 5 V son 123 cuentas: {}", adc_code(&sys));
    // con un reloj externo el HFINTOSC está apagado: la referencia fija solo se enciende con FVREN
    let mut ext = system_cfg(0x3FFF & !0x8, &adc_channel(15, 40)); // FOSC = EXTRC_CLKOUT, WDTE = 0
    ext.analog.adc_errors = ErrorProfile::Ideal;
    for _ in 0..140 {
        ext.step();
    }
    assert_eq!(adc_code(&ext), 0, "sin HFINTOSC ni FVREN no hay referencia fija");
}

#[test]
fn cvref_takes_its_settling_time_to_follow_a_change() {
    // 20 MHz: CVREF pasa de 0 a la mitad de VDD; durante los 10 µs de CV04 el ADC todavía vería el valor anterior
    let mut sys = system(&nops(500));
    sys.set_clock_hz(20_000_000);
    sys.bus.poke(VRCON, 0x80 | 0x08); // 2,5 V
    sys.step();
    assert_eq!(sys.lines.cvref_v, 0.0, "todavía asentándose");
    run_us(&mut sys, 12.0);
    assert!((sys.lines.cvref_v - 2.5).abs() < 1e-9, "{}", sys.lines.cvref_v);
}

#[test]
fn a_comparator_can_use_cvref_or_the_fixed_reference_as_its_positive_input() {
    // C1R = 1: C1RSEL = 1 -> CVREF (2,5 V); C1RSEL = 0 -> referencia fija (0,6 V). V- = 1,0 V
    let mut sys = system(&nops(500));
    sys.analog.set_input(AN_NEG0, 1.0, 0.0);
    sys.bus.poke(VRCON, 0x80 | 0x08);
    sys.bus.poke(CM2CON1, 0x20 | 0x02); // C1RSEL = 1 (bit 5; el bit 4 es C2RSEL)
    sys.bus.poke(CM1CON0, C1ON | C1R);
    run_us(&mut sys, 40.0);
    assert!(c1out(&sys), "CVREF 2,5 V > 1,0 V");
    sys.bus.poke(CM2CON1, 0x02); // C1RSEL = 0: la fija
    run_us(&mut sys, 40.0);
    assert!(!c1out(&sys), "0,6 V < 1,0 V");
}

// ------------------------------------------------------------------ latch SR y pines
#[test]
fn the_sr_latch_is_set_by_c1_and_reset_by_c2_with_reset_dominant() {
    let mut sys = system(&nops(600));
    sys.analog.set_input(AN_C1_POS, 2.0, 0.0);
    sys.analog.set_input(AN_C2_POS, 0.5, 0.0);
    sys.analog.set_input(AN_NEG0, 1.0, 0.0);
    sys.bus.poke(SRCON, 0x20 | 0x10); // C1SEN y C2REN
    sys.bus.poke(CM1CON0, C1ON); // C1: 2,0 > 1,0 = 1
    sys.bus.poke(CM2CON0, C1ON); // C2: 0,5 < 1,0 = 0
    sys.bus.poke(CM1CON0, C1ON | C1OE);
    // con SR0 = 1 el pin C1OUT lleva Q
    sys.bus.poke(SRCON, 0x40 | 0x20 | 0x10);
    sys.bus.poke(0x85, 0xFF & !0x10); // TRISA4 = 0 (RA4 es C1OUT)
    run_us(&mut sys, 40.0);
    assert!(sys.lines.cmp_out[0].last().is_some_and(|e| e.1), "C1 puso el latch: el pin con SR0 = 1 vale 1: {:?}", sys.lines.cmp_out[0]);
    // C2 sube: borra, y el borrado manda aunque C1 siga poniendo
    sys.analog.set_input(AN_C2_POS, 2.0, 0.0);
    run_us(&mut sys, 40.0);
    assert!(sys.lines.cmp_out[0].last().is_some_and(|e| !e.1), "el borrado manda: {:?}", sys.lines.cmp_out[0]);
}

#[test]
fn pulss_and_pulsr_set_and_reset_the_latch_and_clear_themselves() {
    // SRCON es el registro 185h (banco 3); escribir PULSS (bit 3) pone el latch y el bit se borra solo
    let mut p = vec![0x1683, 0x1703, movlw(0x40 | 0x08), 0x0080 | 0x05]; // BSF RP0 ; BSF RP1 ; MOVLW SR0|PULSS ; MOVWF SRCON
    p.extend(vec![NOP; 100]);
    let reset_at = p.len();
    p.extend([movlw(0x40 | 0x04), 0x0080 | 0x05]); // SR0 | PULSR
    p.extend(vec![NOP; 100]);
    let end = p.len();
    p.push(0x2800 | end as u16);
    let mut sys = system(&p);
    sys.bus.poke(CM1CON0, C1ON | C1OE);
    sys.bus.poke(0x85, 0xFF & !0x10);
    while (sys.cpu.pc as usize) < reset_at {
        sys.step();
    }
    assert!(sys.lines.cmp_out[0].last().is_some_and(|e| e.1), "PULSS puso el latch");
    assert_eq!(sys.bus.peek(SRCON) & 0x0C, 0, "PULSS y PULSR se borran solos");
    while (sys.cpu.pc as usize) < end {
        sys.step();
    }
    assert!(sys.lines.cmp_out[0].last().is_some_and(|e| !e.1), "PULSR lo borró");
}

#[test]
fn the_comparator_stays_active_during_sleep_and_can_wake_the_core() {
    // C1IE y PEIE: un cambio de la salida despierta (8.5)
    let mut p = vec![0x0063, NOP]; // SLEEP ; NOP (la configuración va por el bus)
    p.extend(vec![NOP; 50]);
    let mut sys = system(&p);
    sys.analog.set_input(AN_C1_POS, 0.5, 0.0);
    sys.analog.set_input(AN_NEG0, 1.0, 0.0);
    sys.bus.poke(CM1CON0, C1ON);
    sys.bus.poke(0x8D, 0x20); // PIE2: C1IE
    sys.bus.poke(0x0B, 0x40); // INTCON: PEIE (GIE = 0)
    run_us(&mut sys, 30.0);
    assert!(sys.cpu.halted, "duerme");
    sys.analog.set_input(AN_C1_POS, 2.0, 0.0);
    run_us(&mut sys, 30.0);
    assert!(!sys.cpu.halted, "el comparador despertó al núcleo");
    assert!(c1if(&sys));
}
