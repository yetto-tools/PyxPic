//! El ADC del PIC16F887 (DS40001291H capítulo 9): valores, tiempos de la tabla 17-11, carga del condensador de muestreo y errores.

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::{ErrorProfile, Fill, System};

const ADRESH: u16 = 0x1E;
const ADRESL: u16 = 0x9E;
const ADCON0: u16 = 0x1F;

fn system(program: &[u16]) -> System {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let sim = SimRegisters::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let electrical = ElectricalSpec::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut sys = System::new_with(&pack, &sim, Some(&electrical), Fill::Zero).unwrap_or_else(|e| panic!("{e}"));
    // FOSC = INTRC_NOCLKOUT (100), WDTE = 0
    let config = ((0x3FFF & !0x7) | 0x4) & !0x8;
    let words: Vec<(u32, u16)> = program.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, config)]).collect();
    sys.load_words(words);
    sys
}

const MOVLW: u16 = 0x3000;
const MOVWF: u16 = 0x0080;
const NOP: u16 = 0x0000;
const BSF_GO: u16 = 0x1400 | 1 << 7 | 0x1F;
const BCF_GO: u16 = 0x1000 | 1 << 7 | 0x1F;

/// MOVLW `adcon0` ; MOVWF ADCON0 ; `acq` NOP ; BSF GO ; `tail` NOP ; GOTO $
fn conversion(adcon0: u8, acq: usize, tail: usize) -> (Vec<u16>, usize) {
    let mut p = vec![MOVLW | adcon0 as u16, MOVWF | ADCON0];
    p.extend(std::iter::repeat_n(NOP, acq));
    let go_at = p.len();
    p.push(BSF_GO);
    p.extend(std::iter::repeat_n(NOP, tail));
    let end = p.len();
    p.push(0x2800 | end as u16);
    (p, go_at)
}

/// Corre hasta que el flag ADIF se levante; devuelve (ciclo del BSF GO, ciclo del ADIF).
fn run_to_adif(sys: &mut System, go_at: usize) -> (u64, u64) {
    let mut go_cycle = 0;
    while sys.events.iter().all(|e| e.0 != "ADIF") {
        assert!(sys.cpu.cycles < 5_000, "no terminó la conversión");
        sys.step();
        if go_cycle == 0 && sys.cpu.pc as usize > go_at {
            go_cycle = sys.cpu.cycles;
        }
    }
    (go_cycle, sys.events.iter().find(|e| e.0 == "ADIF").unwrap().1)
}

#[test]
fn an_ideal_conversion_of_half_scale_gives_512_and_a_typical_one_adds_the_offset_error() {
    // ADCS = 01 (FOSC/8: TAD = 2 µs a 4 MHz), CHS = 0, ADON = 1; 20 ciclos de adquisición
    let (prog, go_at) = conversion(0x41, 20, 40);
    for (profile, code) in [(ErrorProfile::Ideal, 512u16), (ErrorProfile::Typical, 513)] {
        let mut sys = system(&prog);
        sys.analog.adc_errors = profile;
        sys.analog.set_input(0, 2.5, 0.0);
        run_to_adif(&mut sys, go_at);
        // justificado a la izquierda (ADFM = 0)
        assert_eq!((sys.bus.peek(ADRESH), sys.bus.peek(ADRESL)), ((code >> 2) as u8, ((code & 3) << 6) as u8), "{profile:?}");
        assert_eq!(sys.bus.peek(ADCON0) & 0x02, 0, "GO/DONE baja al terminar");
    }
}

#[test]
fn the_conversion_ends_tgo_plus_11_tad_after_go() {
    // 4 MHz: TGO = TOSC/2 = 0,125 µs, TAD = 2 µs: GO se escribe en Q4 (0,75 µs del ciclo) y la conversión termina a los 0,125 + 22 µs => 22,875 µs después => ADIF en el ciclo 22
    let (prog, go_at) = conversion(0x41, 20, 40);
    let mut sys = system(&prog);
    sys.analog.set_input(0, 1.0, 0.0);
    let (go, adif) = run_to_adif(&mut sys, go_at);
    assert_eq!(adif - go, 22);
}

#[test]
fn the_rc_clock_adds_a_tcy_before_the_adc_clock_starts() {
    // ADCS = 11: TAD ≈ 4 µs a 5 V; 0,75 + 0,125 + 1 (TCY del reloj RC, AD134) + 44 µs => 45,875 µs
    let (prog, go_at) = conversion(0xC1, 20, 80);
    let mut sys = system(&prog);
    sys.analog.set_input(0, 1.0, 0.0);
    let (go, adif) = run_to_adif(&mut sys, go_at);
    assert_eq!(adif - go, 45);
}

#[test]
fn a_short_acquisition_through_a_high_impedance_source_leaves_part_of_the_previous_channel() {
    // CHOLD no se descarga entre conversiones. Canal 0 a 4,0 V (fuente ideal), luego canal 1 a 1,0 V con 1 MΩ: τ = 10 pF · (1k + 7k + 1M) ≈ 10 µs
    // y solo hay ≈ 2 µs de adquisición: queda 1 + 3·e^(-0,2) = 3,456 V en el condensador
    let mut p = vec![MOVLW | 0x41, MOVWF | ADCON0]; // canal 0, ADON
    p.extend(std::iter::repeat_n(NOP, 25));
    p.push(BSF_GO);
    p.extend(std::iter::repeat_n(NOP, 30)); // termina
    let mid = p.len();
    p.extend([MOVLW | 0x45, MOVWF | ADCON0]); // canal 1 (CHS = 0001 -> bits 5:2 = 0001 => 0x04), ADON
    p.extend([NOP, BSF_GO]); // 2 ciclos de adquisición
    p.extend(std::iter::repeat_n(NOP, 40));
    let end = p.len();
    p.push(0x2800 | end as u16);
    let mut sys = system(&p);
    sys.analog.adc_errors = ErrorProfile::Ideal;
    sys.analog.set_input(0, 4.0, 0.0);
    sys.analog.set_input(1, 1.0, 1_000_000.0);
    while (sys.cpu.pc as usize) < mid {
        sys.step();
    }
    assert_eq!((sys.bus.peek(ADRESH) as u16) << 2 | (sys.bus.peek(ADRESL) >> 6) as u16, 819, "4,0 V / 5 V · 1024");
    while (sys.cpu.pc as usize) < end {
        sys.step();
    }
    let code = (sys.bus.peek(ADRESH) as u16) << 2 | (sys.bus.peek(ADRESL) >> 6) as u16;
    // v_hold tras ≈ 2 µs: la constante exacta depende de los ciclos de la adquisición; se acepta ±15 códigos alrededor de 3,456 V = 707
    assert!((692..=722).contains(&code), "{code}");
    assert!(code > 300, "con adquisición larga leería 205 (1 V); queda mucho de los 4 V anteriores: {code}");
    assert!(sys.warnings.iter().any(|w| w.contains("adquisición") && w.contains("ecuación 9-1")), "{:?}", sys.warnings);
}

#[test]
fn clearing_go_aborts_the_conversion_without_touching_the_result() {
    let mut p = vec![MOVLW | 0x41, MOVWF | ADCON0];
    p.extend(std::iter::repeat_n(NOP, 20));
    p.push(BSF_GO);
    p.extend(std::iter::repeat_n(NOP, 5));
    p.push(BCF_GO);
    p.extend(std::iter::repeat_n(NOP, 60));
    let end = p.len();
    p.push(0x2800 | end as u16);
    let mut sys = system(&p);
    sys.analog.set_input(0, 2.5, 0.0);
    sys.bus.poke(ADRESH, 0x5A);
    while (sys.cpu.pc as usize) < end {
        sys.step();
    }
    assert_eq!(sys.bus.peek(ADRESH), 0x5A, "el resultado no cambia");
    assert!(sys.events.iter().all(|e| e.0 != "ADIF"), "no hay ADIF");
}

#[test]
fn the_tad_out_of_range_is_reported_with_the_datasheet_limits() {
    // ADCS = 00 (FOSC/2): TAD = 0,5 µs a 4 MHz, por debajo de 1,6 µs (AD130)
    let (prog, go_at) = conversion(0x01, 20, 20);
    let mut sys = system(&prog);
    sys.analog.set_input(0, 1.0, 0.0);
    run_to_adif(&mut sys, go_at);
    assert!(sys.warnings.iter().any(|w| w.contains("TAD") && w.contains("AD130")), "{:?}", sys.warnings);
}

#[test]
fn the_rc_clock_keeps_converting_in_sleep_and_wakes_the_core() {
    // ADIE y PEIE habilitados (GIE = 0): al terminar ADIF despierta; ADCS = 11 convierte dormido
    let mut p = vec![
        0x1683,                 // BSF RP0
        0x1400 | 6 << 7 | 0x0C, // BSF PIE1,6 (ADIE)
        0x1283,                 // BCF RP0
        0x1400 | 6 << 7 | 0x0B, // BSF INTCON,6 (PEIE)
        MOVLW | 0xC1,
        MOVWF | ADCON0,
    ];
    p.extend(std::iter::repeat_n(NOP, 20));
    p.push(BSF_GO);
    p.push(0x0063); // SLEEP
    p.extend([NOP, 0x0800 | ADRESH, MOVWF | 0x20]); // NOP ; MOVF ADRESH,W ; MOVWF 0x20
    let end = p.len();
    p.push(0x2800 | end as u16);
    let mut sys = system(&p);
    sys.analog.adc_errors = ErrorProfile::Ideal;
    sys.analog.set_input(0, 2.5, 0.0);
    while (sys.cpu.pc as usize) < end {
        assert!(sys.cpu.cycles < 5_000);
        sys.step();
    }
    assert_eq!(sys.bus.peek(0x20), 128, "el resultado llegó mientras dormía");
    assert!(sys.cpu.cycles > 60, "durmió hasta que terminó la conversión: {}", sys.cpu.cycles);
}

#[test]
fn a_sampled_error_profile_is_reproducible_and_stays_inside_the_datasheet_limits() {
    let (prog, go_at) = conversion(0x41, 20, 40);
    let read = |seed: u64| {
        let mut sys = system(&prog);
        sys.analog.adc_errors = ErrorProfile::Sampled(seed);
        sys.analog.set_input(0, 2.5, 0.0);
        run_to_adif(&mut sys, go_at);
        (sys.bus.peek(ADRESH) as u16) << 2 | (sys.bus.peek(ADRESL) >> 6) as u16
    };
    assert_eq!(read(7), read(7), "la misma semilla da el mismo chip");
    // offset 0..3 LSb, ganancia ±1 y INL ±1: la lectura de 512 queda entre 509 y 517
    for seed in 0..40 {
        let c = read(seed);
        assert!((509..=517).contains(&c), "semilla {seed}: {c}");
    }
    let all: std::collections::BTreeSet<u16> = (0..40).map(read).collect();
    assert!(all.len() > 2, "chips distintos deben dar lecturas distintas: {all:?}");
}

// ------------------------------------------------------------------ lo que el datasheet dice de SLEEP y de abortar (9.2.3 y 9.2.4, p.102)
const BSF_INTE: u16 = 0x1400 | 4 << 7 | 0x0B;

/// Duerme con la conversión en curso y, estando dormido, levanta INTF desde fuera (el pin INT llega con el modelo de pines).
fn sleep_and_wake(adcon0: u8) -> System {
    let mut p = vec![BSF_INTE, MOVLW | adcon0 as u16, MOVWF | ADCON0];
    p.extend(std::iter::repeat_n(NOP, 25));
    p.push(BSF_GO);
    p.push(0x0063); // SLEEP
    p.push(NOP);
    let after = p.len();
    p.push(BCF_GO); // el datasheet no dice en qué estado queda GO/DONE tras abortar: se borra para poder pedir otra
    p.push(BSF_GO); // se vuelve a pedir una conversión nada más despertar
    p.extend(std::iter::repeat_n(NOP, 60));
    let end = p.len();
    p.push(0x2800 | end as u16);
    let mut sys = system(&p);
    sys.analog.adc_errors = ErrorProfile::Ideal;
    sys.analog.set_input(0, 2.5, 0.0);
    sys.bus.poke(ADRESH, 0x5A);
    while !sys.cpu.halted {
        assert!(sys.cpu.cycles < 1_000);
        sys.step();
    }
    // el mundo exterior despierta: pasan 300 ciclos dormido y llega INTF
    for _ in 0..300 {
        sys.step();
    }
    let (a, b) = sys.bus.bit_of("INTF").unwrap();
    sys.bus.hw_set(a, 1 << b, 1 << b);
    while (sys.cpu.pc as usize) < after {
        sys.step();
    }
    let _ = end;
    sys
}

#[test]
fn sleep_with_a_clock_other_than_frc_aborts_the_conversion_and_the_result_keeps_its_old_value() {
    let sys = sleep_and_wake(0x41); // ADCS = 01 (FOSC/8)
    assert_eq!(sys.bus.peek(ADRESH), 0x5A, "ADRES conserva el valor anterior");
    assert!(sys.warnings.iter().any(|w| w.contains("GO/DONE") && w.contains("T22")), "se avisa de lo que el datasheet no dice: {:?}", sys.warnings);
    assert!(sys.events.iter().all(|e| e.0 != "ADIF"), "no hay ADIF: la conversión se abortó");
}

#[test]
fn after_waking_the_module_acquires_again_from_the_wake_up_not_from_before_sleep() {
    // se pone GO justo al despertar: el módulo estuvo apagado y la adquisición empieza de nuevo, así que es de ≈0 µs: la ecuación 9-1 se incumple
    let mut sys = sleep_and_wake(0x41);
    for _ in 0..40 {
        sys.step();
    }
    assert!(sys.warnings.iter().any(|w| w.contains("adquisición") && w.contains("ecuación 9-1")), "{:?} pc={} halted={} cycles={}", sys.warnings, sys.cpu.pc, sys.cpu.halted, sys.cpu.cycles);
}

#[test]
fn the_frc_conversion_finishes_in_sleep_and_without_adie_the_module_turns_off() {
    let sys = sleep_and_wake(0xC1); // ADCS = 11 (FRC), ADIE = 0
    assert_eq!(sys.bus.peek(ADRESH), 128, "terminó dormido: 2,5 V -> 512");
    assert!(sys.events.iter().any(|e| e.0 == "ADIF"), "ADIF sube aunque no esté habilitado");
}

#[test]
fn after_aborting_with_go_the_acquisition_resumes_only_after_two_tad() {
    // BSF GO ; 5 NOP ; BCF GO ; BSF GO: el segundo GO llega antes de que pasen los 2 TAD (4 µs) y de que se reanude la adquisición
    let mut p = vec![MOVLW | 0x41, MOVWF | ADCON0];
    p.extend(std::iter::repeat_n(NOP, 25));
    p.push(BSF_GO);
    p.extend(std::iter::repeat_n(NOP, 5));
    p.push(BCF_GO);
    p.push(BSF_GO);
    p.extend(std::iter::repeat_n(NOP, 40));
    let end = p.len();
    p.push(0x2800 | end as u16);
    let mut sys = system(&p);
    sys.analog.set_input(0, 2.5, 0.0);
    while (sys.cpu.pc as usize) < end {
        sys.step();
    }
    assert!(sys.warnings.iter().any(|w| w.contains("adquisición de 0.00 µs")), "{:?}", sys.warnings);
}
