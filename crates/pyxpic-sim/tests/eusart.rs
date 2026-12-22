//! El EUSART asíncrono del PIC16F887 (DS40001291H capítulo 12) con la señal de los pines como forma de onda.

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::{Fill, Lines, SimTime, System};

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
const BCF_RP0: u16 = 0x1283;
const TXREG: u8 = 0x19;
const PIR1_TXIF_BIT: u8 = 4;
const PIR1_RCIF_BIT: u8 = 5;

/// 9600 baudios a 4 MHz: BRGH = 1, SPBRG = 25 (104 µs por bit, +0,16 %).
const BIT_9600_PS: f64 = 16.0 * 26.0 * 250_000.0;

/// Configura el EUSART: SPBRG (banco 1), TXSTA (banco 1), RCSTA (banco 0).
fn init(n: u8, txsta: u8, rcsta: u8) -> Vec<u16> {
    vec![BSF_RP0, movlw(n), movwf(0x19), movlw(txsta), movwf(0x18), BCF_RP0, movlw(rcsta), movwf(0x18)]
}

const TX_ON_8N1: u8 = 0x24; // TXEN, BRGH
const RX_ON_8N1: u8 = 0x90; // SPEN, CREN

fn with_tail(mut p: Vec<u16>, nops: usize) -> Vec<u16> {
    p.extend(std::iter::repeat_n(NOP, nops));
    let end = p.len();
    p.push(0x2800 | end as u16);
    p
}

fn run_until(sys: &mut System, t: SimTime) {
    while sys.cpu.time < t {
        assert!(sys.cpu.cycles < 2_000_000);
        sys.step();
    }
}

fn pir1(sys: &System) -> u8 {
    sys.bus.peek(0x0C)
}
fn rcsta(sys: &System) -> u8 {
    sys.bus.peek(0x18)
}
fn txsta(sys: &System) -> u8 {
    sys.bus.peek(0x98)
}

fn ms(sys: &System, n: f64) -> SimTime {
    SimTime(sys.cpu.time.0 + (n * 1e9) as u64)
}

#[test]
fn transmitting_two_bytes_gives_a_waveform_that_decodes_to_them() {
    let mut p = init(25, TX_ON_8N1, 0x80);
    p.extend([movlw(0x41), movwf(TXREG), movlw(0x42), movwf(TXREG)]);
    let p = with_tail(p, 5000);
    let mut sys = system(&p);
    let t = ms(&sys, 3.0);
    run_until(&mut sys, t);
    assert_eq!(sys.lines.decode_tx(BIT_9600_PS, false), vec![(0x41, false), (0x42, false)]);
    // el segundo carácter empieza justo al terminar el bit de parada del primero (en el siguiente TCY)
    let (a, b) = (sys.lines.tx_log[0].2, sys.lines.tx_log[1].2);
    let frame = (10.0 * BIT_9600_PS) as u64;
    assert!(b.0 >= a.0 + frame && b.0 < a.0 + frame + 1_000_000, "inicio del segundo: {} ps tras el primero, trama {frame}", b.0 - a.0);
}

#[test]
fn txif_and_trmt_follow_the_datasheet_timing() {
    // MOVLW ; MOVWF TXREG ; MOVLW ; MOVWF TXREG (con el registro de desplazamiento ocupado) ; NOP ...
    let mut p = init(25, TX_ON_8N1, 0x80);
    let first = p.len();
    p.extend([movlw(0x41), movwf(TXREG), movlw(0x42), movwf(TXREG), NOP, NOP, NOP]);
    let p = with_tail(p, 50);
    let mut sys = system(&p);
    while (sys.cpu.pc as usize) < first {
        sys.step();
    }
    let flags = |s: &System| (pir1(s) >> PIR1_TXIF_BIT & 1, txsta(s) >> 1 & 1); // (TXIF, TRMT)
    assert_eq!(flags(&sys), (1, 1), "transmisor encendido y vacío");
    sys.step(); // MOVLW
    sys.step(); // MOVWF TXREG: el carácter pasa al registro de desplazamiento
    assert_eq!(flags(&sys), (1, 0), "TXREG vacío otra vez (TXIF = 1), TRMT = 0 desde que se escribe");
    sys.step(); // MOVLW
    sys.step(); // MOVWF TXREG con el registro de desplazamiento ocupado: queda esperando
    assert_eq!(flags(&sys).0, 1, "TXIF todavía vale 1 justo tras la escritura: es válido a partir del segundo ciclo (p.150)");
    sys.step(); // NOP
    assert_eq!(flags(&sys), (0, 0), "segundo ciclo: TXIF = 0, hay un carácter esperando en TXREG");
    // al terminar el primer carácter pasa el segundo y TXIF vuelve a 1
    let t = ms(&sys, 1.3);
    run_until(&mut sys, t);
    assert_eq!(pir1(&sys) >> PIR1_TXIF_BIT & 1, 1);
}

#[test]
fn a_waveform_on_rx_is_received_with_rcif_and_the_byte_in_rcreg() {
    let p = with_tail(init(25, 0x24, RX_ON_8N1), 4000);
    let mut sys = system(&p);
    let start = ms(&sys, 0.5);
    sys.lines.drive_rx(Lines::frame(start, BIT_9600_PS, 0xA7, None, true));
    let t = ms(&sys, 2.0);
    run_until(&mut sys, t);
    assert_eq!(pir1(&sys) >> PIR1_RCIF_BIT & 1, 1, "RCIF");
    assert_eq!(sys.bus.peek(0x1A), 0xA7);
    assert_eq!(rcsta(&sys) & 0x06, 0, "sin FERR ni OERR");
}

#[test]
fn reading_rcreg_pops_the_fifo_and_clears_rcif() {
    // MOVF RCREG,W ; MOVWF 0x70 tras recibir
    let mut p = init(25, 0x24, RX_ON_8N1);
    p.extend(std::iter::repeat_n(NOP, 1200)); // espera
    let rd = p.len();
    p.extend([0x0800 | 0x1A, movwf(0x70)]);
    let p = with_tail(p, 10);
    let mut sys = system(&p);
    sys.lines.drive_rx(Lines::frame(ms(&sys, 0.2), BIT_9600_PS, 0x3C, None, true));
    while (sys.cpu.pc as usize) < rd {
        sys.step();
    }
    assert_eq!(pir1(&sys) >> PIR1_RCIF_BIT & 1, 1);
    sys.step();
    sys.step();
    sys.step();
    assert_eq!(sys.bus.peek(0x70), 0x3C);
    assert_eq!(pir1(&sys) >> PIR1_RCIF_BIT & 1, 0, "el FIFO quedó vacío");
}

#[test]
fn a_zero_stop_bit_sets_ferr_for_that_character_only() {
    let p = with_tail(init(25, 0x24, RX_ON_8N1), 6000);
    let mut sys = system(&p);
    let t0 = ms(&sys, 0.2);
    let mut edges = Lines::frame(t0, BIT_9600_PS, 0x55, None, false); // sin bit de parada
    edges.extend(Lines::frame(SimTime(t0.0 + (12.0 * BIT_9600_PS) as u64), BIT_9600_PS, 0x66, None, true));
    sys.lines.drive_rx(edges);
    let t = ms(&sys, 1.8);
    run_until(&mut sys, t);
    // el primero está arriba del FIFO: FERR = 1
    assert_eq!(rcsta(&sys) >> 2 & 1, 1, "FERR del carácter 0x55");
    assert_eq!(sys.bus.peek(0x1A), 0x55);
}

#[test]
fn a_third_complete_character_overruns_and_stops_reception_until_cren_is_cleared() {
    let mut p = init(25, 0x24, RX_ON_8N1);
    p.extend(std::iter::repeat_n(NOP, 6000));
    let clear_cren = p.len();
    p.extend([0x1000 | 4 << 7 | 0x18]); // BCF RCSTA,CREN
                                        // el FIFO no se vacía al apagar CREN: se leen los dos caracteres que tenía antes de volver a recibir
    p.extend([0x0800 | 0x1A, 0x0800 | 0x1A]);
    let set_cren = p.len();
    p.extend([0x1400 | 4 << 7 | 0x18]); // BSF RCSTA,CREN
    let p = with_tail(p, 3000);
    let mut sys = system(&p);
    let t0 = ms(&sys, 0.2);
    let mut edges = Vec::new();
    for (i, b) in [0x11u8, 0x22, 0x33].iter().enumerate() {
        edges.extend(Lines::frame(SimTime(t0.0 + (i as f64 * 11.0 * BIT_9600_PS) as u64), BIT_9600_PS, *b, None, true));
    }
    sys.lines.drive_rx(edges);
    while (sys.cpu.pc as usize) < clear_cren {
        sys.step();
    }
    assert_eq!(rcsta(&sys) >> 1 & 1, 1, "OERR: el tercero llegó con el FIFO lleno");
    assert_eq!(sys.bus.peek(0x1A), 0x11, "los dos primeros se pueden leer");
    sys.step(); // BCF CREN
    sys.step();
    assert_eq!(rcsta(&sys) >> 1 & 1, 0, "apagar CREN borra OERR");
    // y al volver a encender CREN se recibe de nuevo
    while (sys.cpu.pc as usize) <= set_cren {
        sys.step();
    }
    let t1 = ms(&sys, 0.3);
    sys.lines.drive_rx(Lines::frame(t1, BIT_9600_PS, 0x44, None, true));
    let t = ms(&sys, 1.5);
    run_until(&mut sys, t);
    assert_eq!(sys.bus.peek(0x1A), 0x44, "con CREN encendido otra vez se recibe");
}

#[test]
fn a_bit_clock_error_inside_the_sampling_margin_still_decodes_and_outside_it_fails() {
    let decode = |scale: f64| {
        let p = with_tail(init(25, 0x24, RX_ON_8N1), 4000);
        let mut sys = system(&p);
        sys.lines.drive_rx(Lines::frame(ms(&sys, 0.2), BIT_9600_PS * scale, 0x5A, None, true));
        let t = ms(&sys, 2.0);
        run_until(&mut sys, t);
        (sys.bus.peek(0x1A), rcsta(&sys) >> 2 & 1, pir1(&sys) >> PIR1_RCIF_BIT & 1)
    };
    assert_eq!(decode(1.03), (0x5A, 0, 1), "+3 %: dentro del margen");
    assert_eq!(decode(0.97), (0x5A, 0, 1), "-3 %");
    let far = decode(1.10);
    assert_ne!(far, (0x5A, 0, 1), "+10 %: el muestreo cae fuera del bit y se pierde o falla el formato: {far:?}");
}

#[test]
fn a_glitch_shorter_than_half_a_bit_on_the_start_bit_aborts_without_error() {
    let p = with_tail(init(25, 0x24, RX_ON_8N1), 3000);
    let mut sys = system(&p);
    let t = ms(&sys, 0.3);
    sys.lines.drive_rx([(t, false), (SimTime(t.0 + 5_000_000), true)]); // 5 µs en bajo (un bit dura 104 µs)
    let t = ms(&sys, 1.5);
    run_until(&mut sys, t);
    assert_eq!(pir1(&sys) >> PIR1_RCIF_BIT & 1, 0, "no hay carácter");
    assert_eq!(rcsta(&sys) & 0x06, 0, "ni error");
}

#[test]
fn nine_bit_characters_carry_tx9d_and_address_detection_filters_by_the_ninth_bit() {
    // TX9: el noveno bit sale en el cable; RX9 + ADDEN: solo pasa el que lo trae en 1
    let mut p = init(25, TX_ON_8N1 | 0x40 | 0x01, 0x80); // TX9 y TX9D = 1
    p.extend([movlw(0x5A), movwf(TXREG)]);
    let p = with_tail(p, 3000);
    let mut sys = system(&p);
    let t = ms(&sys, 1.5);
    run_until(&mut sys, t);
    assert_eq!(sys.lines.decode_tx(BIT_9600_PS, true), vec![(0x5A, true)], "TX9D sale como noveno bit");
    // una trama de 11 bits dura 11 bits
    let edges = &sys.lines.tx_edges;
    assert!(edges.len() >= 2);

    let p = with_tail(init(25, 0x24, 0x80 | 0x40 | 0x10 | 0x08), 6000); // SPEN, RX9, CREN, ADDEN
    let mut sys = system(&p);
    let t0 = ms(&sys, 0.2);
    let mut e = Lines::frame(t0, BIT_9600_PS, 0x01, Some(false), true); // dato: se ignora
    e.extend(Lines::frame(SimTime(t0.0 + (12.0 * BIT_9600_PS) as u64), BIT_9600_PS, 0x02, Some(true), true)); // dirección: pasa
    sys.lines.drive_rx(e);
    let t = ms(&sys, 3.0);
    run_until(&mut sys, t);
    assert_eq!(sys.bus.peek(0x1A), 0x02, "solo pasó el carácter con el noveno bit en 1");
    assert_eq!(rcsta(&sys) & 1, 1, "RX9D = 1");
}

#[test]
fn clearing_spen_resets_the_eusart() {
    let mut p = init(25, 0x24, RX_ON_8N1);
    p.extend(std::iter::repeat_n(NOP, 1500));
    let off = p.len();
    p.extend([BCF_RP0, 0x1000 | 7 << 7 | 0x18]); // BCF RCSTA,SPEN
    let p = with_tail(p, 10);
    let mut sys = system(&p);
    sys.lines.drive_rx(Lines::frame(ms(&sys, 0.2), BIT_9600_PS, 0x77, None, true));
    while (sys.cpu.pc as usize) < off {
        sys.step();
    }
    assert_eq!(pir1(&sys) >> PIR1_RCIF_BIT & 1, 1);
    for _ in 0..4 {
        sys.step();
    }
    assert_eq!(pir1(&sys) >> PIR1_RCIF_BIT & 1, 0, "SPEN = 0 vacía el FIFO");
    assert_eq!(txsta(&sys) >> 1 & 1, 1, "TRMT = 1");
}

#[test]
fn the_bit_time_follows_brgh_brg16_and_spbrg() {
    // 4 MHz: BRGH = 0, SPBRG = 12: 64 · 13 · 250 ns = 208 µs; mismo carácter con BRGH = 1 y SPBRG = 25: 104 µs
    for (txsta, n, bit_us) in [(0x20u8, 12u8, 208.0), (0x24, 25, 104.0), (0x24, 103, 416.0)] {
        let mut p = init(n, txsta, 0x80);
        p.extend([movlw(0xFF), movwf(TXREG)]);
        let p = with_tail(p, 3000);
        let mut sys = system(&p);
        let t = ms(&sys, 6.0);
        run_until(&mut sys, t);
        let e = &sys.lines.tx_edges;
        // 0xFF: inicio (baja), 8 unos y parada: un flanco de bajada y uno de subida, separados por exactamente 1 bit (el inicio)
        assert_eq!(e.len(), 2, "{e:?}");
        let width_us = (e[1].0 .0 - e[0].0 .0) as f64 / 1e6;
        assert!((width_us - bit_us).abs() < 0.001, "BRGH/SPBRG {txsta:#x}/{n}: {width_us} µs, esperado {bit_us}");
    }
}

const BSF_RP1: u16 = 0x1703;
const BCF_RP1: u16 = 0x1303;
const BAUDCTL_ABDEN: u16 = 0x1407; // BSF BAUDCTL,ABDEN (banco 3)
const BAUDCTL_WUE: u16 = 0x1487; // BSF BAUDCTL,WUE
const SELF_GOTO: fn(usize) -> u16 = |at| 0x2800 | at as u16;

fn baudctl(sys: &System) -> u8 {
    sys.bus.peek(0x187)
}

#[test]
fn sendb_makes_the_next_txreg_write_a_break_of_thirteen_zero_bits_and_the_hardware_clears_it() {
    let mut p = init(25, TX_ON_8N1 | 0x08, 0x80);
    p.extend([movlw(0x00), movwf(TXREG), movlw(0x55), movwf(TXREG)]);
    let p = with_tail(p, 4000);
    let mut sys = system(&p);
    let t = ms(&sys, 0.2);
    run_until(&mut sys, t);
    assert_eq!(txsta(&sys) >> 3 & 1, 1, "SENDB sigue puesto mientras se envía la ruptura");
    let t = ms(&sys, 3.5);
    run_until(&mut sys, t);
    let e = sys.lines.tx_edges.clone();
    let b = BIT_9600_PS;
    let w = |i: usize| (e[i + 1].0 .0 - e[i].0 .0) as f64 / b;
    assert!(!e[0].1 && e[1].1, "{e:?}");
    assert!((w(0) - 13.0).abs() < 0.01, "la ruptura dura 13 bits en 0: {}", w(0));
    // el 0x55 empieza justo tras la parada de la ruptura: un bit de parada (1) después de los 13 ceros
    assert!((w(1) - 1.0).abs() < 0.01, "parada de la ruptura: {}", w(1));
    assert_eq!(txsta(&sys) >> 3 & 1, 0, "SENDB se borra solo al terminar la parada");
    assert_eq!(sys.lines.decode_tx(b, false).last(), Some(&(0x55, false)));
}

#[test]
fn sendb_without_a_txreg_write_sends_nothing_and_a_later_byte_is_the_break() {
    let mut p = init(25, TX_ON_8N1 | 0x08, 0x80);
    p.extend(std::iter::repeat_n(NOP, 300));
    p.extend([movlw(0xFF), movwf(TXREG)]);
    let p = with_tail(p, 4000);
    let mut sys = system(&p);
    let t = ms(&sys, 0.2);
    run_until(&mut sys, t);
    assert!(sys.lines.tx_edges.is_empty(), "solo con SENDB no sale nada");
    let t = ms(&sys, 3.0);
    run_until(&mut sys, t);
    let e = &sys.lines.tx_edges;
    assert_eq!(e.len(), 2, "el 0xFF se ignora y sale la ruptura: {e:?}");
    assert!(((e[1].0 .0 - e[0].0 .0) as f64 / BIT_9600_PS - 13.0).abs() < 0.01);
}

#[test]
fn a_received_break_gives_ferr_and_rcreg_zero() {
    let p = with_tail(init(25, 0x24, RX_ON_8N1), 4000);
    let mut sys = system(&p);
    let s = ms(&sys, 0.5);
    let rise = SimTime(s.0 + (13.0 * BIT_9600_PS) as u64);
    sys.lines.drive_rx([(s, false), (rise, true)]);
    let t = ms(&sys, 3.0);
    run_until(&mut sys, t);
    assert_eq!(pir1(&sys) >> PIR1_RCIF_BIT & 1, 1);
    assert_eq!(sys.bus.peek(0x1A), 0);
    assert_eq!(rcsta(&sys) >> 2 & 1, 1, "FERR");
}

fn abd_program(brgh_txsta: u8, n: u8) -> Vec<u16> {
    let mut p = init(n, brgh_txsta, RX_ON_8N1);
    p.extend([BSF_RP0, BSF_RP1, BAUDCTL_ABDEN, BCF_RP0, BCF_RP1]);
    with_tail(p, 100)
}

#[test]
fn abden_measures_the_sync_character_and_leaves_the_count_in_spbrgh_spbrg() {
    // 4 MHz, BRGH = 1, BRG16 = 0: reloj de autobaudios FOSC/128 = 32 µs; ocho bits de 104 µs = 26 relojes
    let mut sys = system(&abd_program(0x24, 77));
    assert_eq!(baudctl(&sys) & 1, 0);
    let t = ms(&sys, 0.1);
    run_until(&mut sys, t);
    assert_eq!(baudctl(&sys) & 1, 1, "ABDEN puesto");
    assert_eq!(baudctl(&sys) >> 6 & 1, 1, "RCIDL = 1 mientras espera el inicio");
    let start = ms(&sys, 0.5);
    sys.lines.drive_rx(Lines::frame(start, BIT_9600_PS, 0x55, None, true));
    let t = SimTime(start.0 + (BIT_9600_PS * 1.5) as u64);
    run_until(&mut sys, t);
    assert_eq!(baudctl(&sys) >> 6 & 1, 0, "RCIDL = 0 con la secuencia en marcha");
    assert_eq!(pir1(&sys) >> PIR1_RCIF_BIT & 1, 0);
    let t = ms(&sys, 2.0);
    run_until(&mut sys, t);
    assert_eq!(sys.bus.peek(0x99), 26, "SPBRG");
    assert_eq!(sys.bus.peek(0x9A), 0, "SPBRGH");
    assert_eq!(baudctl(&sys) & 1, 0, "ABDEN se borra solo");
    assert_eq!(baudctl(&sys) >> 7, 0, "sin ABDOVF");
    assert_eq!(baudctl(&sys) >> 6 & 1, 1, "RCIDL = 1");
    assert_eq!(pir1(&sys) >> PIR1_RCIF_BIT & 1, 1, "RCIF");
}

#[test]
fn abden_clock_follows_brgh() {
    // BRGH = 0: reloj FOSC/512 = 128 µs; ocho bits de 208 µs (SPBRG = 12 · 64 · 13 · 250 ns) = 13 relojes
    let bit = 64.0 * 13.0 * 250_000.0;
    let mut sys = system(&abd_program(0x20, 77));
    let start = ms(&sys, 0.5);
    sys.lines.drive_rx(Lines::frame(start, bit, 0x55, None, true));
    let t = ms(&sys, 6.0);
    run_until(&mut sys, t);
    assert_eq!(sys.bus.peek(0x99), 13);
    assert_eq!(baudctl(&sys) & 1, 0);
}

#[test]
fn abden_overflow_sets_abdovf_and_keeps_the_low_sixteen_bits() {
    // BRG16 = 1, BRGH = 1: reloj FOSC/32 = 8 µs; bits de 80 ms: ocho bits = 80 000 relojes = 65 536 + 14 464
    let mut p = init(77, 0x24, RX_ON_8N1);
    p.extend([BSF_RP0, BSF_RP1, 0x1587, BAUDCTL_ABDEN, BCF_RP0, BCF_RP1]); // BRG16 y ABDEN
    let mut sys = system(&with_tail(p, 100));
    let t = ms(&sys, 0.1);
    run_until(&mut sys, t);
    let bit = 80.0e9;
    let start = ms(&sys, 0.5);
    sys.lines.drive_rx(Lines::frame(start, bit, 0x55, None, true));
    // a medio camino el contador ya desbordó
    let t = SimTime(start.0 + (8.2 * bit) as u64);
    run_until(&mut sys, t);
    assert_eq!(baudctl(&sys) >> 7, 1, "ABDOVF sube al desbordar, antes del quinto flanco");
    assert_eq!(baudctl(&sys) & 1, 1, "la secuencia sigue en marcha");
    let t = SimTime(start.0 + (10.0 * bit) as u64);
    run_until(&mut sys, t);
    assert_eq!(baudctl(&sys) & 1, 0);
    assert_eq!(baudctl(&sys) >> 7, 1);
    assert_eq!((sys.bus.peek(0x9A) as u16) << 8 | sys.bus.peek(0x99) as u16, 14_464);
}

#[test]
fn wue_sets_rcif_on_the_first_falling_edge_and_clears_itself_on_the_next_rising_edge() {
    let mut p = init(25, 0x24, RX_ON_8N1);
    p.extend([BSF_RP0, BSF_RP1, BAUDCTL_WUE, BCF_RP0, BCF_RP1]);
    // espera ≈ 3,8 ms con dos contadores y después lee RCREG dos veces
    p.extend([movlw(0), movwf(0x30), movwf(0x31), movlw(5), movwf(0x31)]);
    let l = p.len();
    p.extend([0x0BB0, SELF_GOTO(l), 0x0BB1, SELF_GOTO(l)]);
    let at = p.len();
    p.extend([0x081A, 0x00A0, 0x081A, 0x00A1, SELF_GOTO(at + 4)]);
    let mut sys = system(&p);
    let t = ms(&sys, 0.3);
    run_until(&mut sys, t);
    assert_eq!(baudctl(&sys) >> 1 & 1, 1, "WUE puesto");
    let fall = ms(&sys, 0.5);
    let rise = SimTime(fall.0 + (13.0 * BIT_9600_PS) as u64);
    sys.lines.drive_rx([(fall, false), (rise, true)]);
    sys.lines.drive_rx(Lines::frame(SimTime(rise.0 + (2.0 * BIT_9600_PS) as u64), BIT_9600_PS, 0x3C, None, true));
    let t = SimTime(fall.0 + 20_000_000);
    run_until(&mut sys, t);
    assert_eq!(pir1(&sys) >> PIR1_RCIF_BIT & 1, 1, "RCIF en el flanco de bajada");
    assert_eq!(baudctl(&sys) >> 1 & 1, 1, "WUE sigue puesto hasta el flanco de subida");
    let t = SimTime(rise.0 + 20_000_000);
    run_until(&mut sys, t);
    assert_eq!(baudctl(&sys) >> 1 & 1, 0, "WUE se borra con el flanco de subida");
    let t = ms(&sys, 6.0);
    run_until(&mut sys, t);
    assert_eq!(sys.bus.peek(0x20), 0, "el primer RCREG es el de despertar");
    assert_eq!(sys.bus.peek(0x21), 0x3C, "y el carácter que sigue a la ruptura se recibe entero");
}

#[test]
fn wue_wakes_the_chip_from_sleep() {
    let mut p = init(25, 0x24, RX_ON_8N1);
    p.extend([BSF_RP0, movlw(0x20), movwf(0x0C), BCF_RP0]); // PIE1.RCIE (banco 1: 0x8C)
    p.extend([0x170B, BSF_RP0, BSF_RP1, BAUDCTL_WUE, BCF_RP0, BCF_RP1]); // PEIE y WUE
    p.extend([0x0063, movlw(0xAA), movwf(0x22)]);
    let at = p.len();
    p.push(SELF_GOTO(at));
    let mut sys = system(&p);
    let t = ms(&sys, 0.3);
    run_until(&mut sys, t);
    assert_eq!(sys.bus.peek(0x22), 0, "dormido");
    let fall = ms(&sys, 0.1);
    sys.lines.drive_rx([(fall, false), (SimTime(fall.0 + (13.0 * BIT_9600_PS) as u64), true)]);
    let t = ms(&sys, 0.5);
    run_until(&mut sys, t);
    assert_eq!(sys.bus.peek(0x22), 0xAA, "la ruptura en RX despertó al chip");
    assert_eq!(pir1(&sys) >> PIR1_RCIF_BIT & 1, 1);
}

#[test]
fn wue_with_abden_measures_the_character_after_the_break() {
    let mut p = init(77, 0x24, RX_ON_8N1);
    p.extend([BSF_RP0, BSF_RP1, BAUDCTL_WUE, BAUDCTL_ABDEN, BCF_RP0, BCF_RP1]);
    let mut sys = system(&with_tail(p, 100));
    let fall = ms(&sys, 0.5);
    let rise = SimTime(fall.0 + (13.0 * BIT_9600_PS) as u64);
    sys.lines.drive_rx([(fall, false), (rise, true)]);
    sys.lines.drive_rx(Lines::frame(SimTime(rise.0 + (2.0 * BIT_9600_PS) as u64), BIT_9600_PS, 0x55, None, true));
    let t = SimTime(rise.0 + (6.0 * BIT_9600_PS) as u64);
    run_until(&mut sys, t);
    assert_eq!(baudctl(&sys) & 3, 1, "WUE ya se borró con el flanco de la ruptura; ABDEN sigue esperando el carácter");
    let t = SimTime(rise.0 + (16.0 * BIT_9600_PS) as u64);
    run_until(&mut sys, t);
    assert_eq!(sys.bus.peek(0x99), 26, "mide el 0x55, no la ruptura");
    assert_eq!(baudctl(&sys) & 3, 0);
}

#[test]
fn a_byte_that_is_overwritten_in_txreg_before_it_leaves_never_reaches_the_pin() {
    // A sale; B espera en TXREG con el registro de desplazamiento ocupado; C lo sustituye: B se pierde (y la trama de B, que ya estaba prevista, se retira)
    let mut p = init(25, TX_ON_8N1, 0x80);
    p.extend([movlw(0x41), movwf(TXREG), movlw(0x42), movwf(TXREG), movlw(0x43), movwf(TXREG)]);
    let p = with_tail(p, 5000);
    let mut sys = system(&p);
    let t = ms(&sys, 4.0);
    run_until(&mut sys, t);
    assert_eq!(sys.lines.decode_tx(BIT_9600_PS, false), vec![(0x41, false), (0x43, false)]);
    assert_eq!(sys.lines.tx_log.len(), 2, "{:?}", sys.lines.tx_log);
    // C sigue a A como si B no hubiera existido: el registro de desplazamiento no se queda ocupado con la trama retirada
    let gap = (sys.lines.tx_log[1].2 .0 - sys.lines.tx_log[0].2 .0) as f64 / BIT_9600_PS;
    assert!((gap - 10.0).abs() < 0.1, "C empieza {gap} bits después de A");
    assert!(sys.warnings.iter().any(|w| w.contains("se pierde un byte")), "{:?}", sys.warnings);
}

#[test]
fn clearing_spen_before_a_waiting_byte_starts_cancels_its_frame() {
    let mut p = init(25, TX_ON_8N1, 0x80);
    // A sale; B espera; SPEN = 0 antes de que B empiece (BCF RCSTA,7 = 0x1398)
    p.extend([movlw(0x41), movwf(TXREG), movlw(0x42), movwf(TXREG), 0x1398]);
    let p = with_tail(p, 5000);
    let mut sys = system(&p);
    let t = ms(&sys, 4.0);
    run_until(&mut sys, t);
    assert_eq!(sys.lines.decode_tx(BIT_9600_PS, false), vec![(0x41, false)]);
}
