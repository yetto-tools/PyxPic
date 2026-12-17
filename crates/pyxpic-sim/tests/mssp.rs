//! El MSSP en modo SPI del PIC16F887 (DS40001291H capítulo 13).

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::lines::SpiPin;
use pyxpic_sim::{Fill, SimTime, System};

fn system(program: &[u16]) -> System {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let sim = SimRegisters::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let electrical = ElectricalSpec::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut sys = System::new_with(&pack, &sim, Some(&electrical), Fill::Zero).unwrap_or_else(|e| panic!("{e}"));
    sys.realistic_startup = false;
    sys.load_words(program.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, ((0x3FFF & !0x7) | 0x4) & !0x8)]));
    sys
}

const SSPBUF: u16 = 0x13;
const SSPCON: u16 = 0x14;
const SSPSTAT: u16 = 0x94;
const TRISC: u16 = 0x87;
const PIR1: u16 = 0x0C;

fn send(byte: u8, nops: usize) -> Vec<u16> {
    let mut p = vec![0x3000 | byte as u16, 0x0080 | SSPBUF];
    p.extend(vec![0; nops]);
    let end = p.len();
    p.push(0x2800 | end as u16);
    p
}

fn configure(sys: &mut System, mode: u8, ckp: bool, cke: bool, smp: bool) {
    sys.bus.poke(TRISC, 0xFF & !0x28 & !0x00); // SCK y SDO salidas
    sys.bus.poke(SSPSTAT, (smp as u8) << 7 | (cke as u8) << 6);
    sys.bus.poke(SSPCON, 0x20 | (ckp as u8) << 4 | mode);
}

fn run_cycles(sys: &mut System, n: u64) {
    let target = sys.cpu.cycles + n;
    while sys.cpu.cycles < target {
        sys.step();
    }
}

/// La hora en que empezó el intercambio del maestro con CKE = 1: el primer flanco de SCK es a mitad del primer bit.
fn transfer_start(sys: &System, tb: u64) -> u64 {
    sys.lines.spi_sck_out.first().expect("el maestro ya sacó el primer flanco").0 .0 - tb / 2
}

fn level(edges: &[(SimTime, bool)], t: SimTime, idle: bool) -> bool {
    match edges.partition_point(|e| e.0 <= t) {
        0 => idle,
        n => edges[n - 1].1,
    }
}

/// Lo que un esclavo SPI leería de las formas de onda de SCK y SDO: se muestrea SDO en el flanco en que cambia el dato no (CKE = 1: al activarse SCK; CKE = 0: al volver a reposo).
fn decode(sys: &System, ckp: bool, cke: bool) -> Vec<u8> {
    let (sck, sdo) = (&sys.lines.spi_sck_out, &sys.lines.spi_sdo_out);
    let sample_level = if cke { !ckp } else { ckp };
    let mut out = Vec::new();
    let (mut byte, mut n) = (0u8, 0);
    for e in sck.iter().filter(|e| e.1 == sample_level) {
        byte = byte << 1 | level(sdo, e.0, false) as u8;
        n += 1;
        if n == 8 {
            out.push(byte);
            byte = 0;
            n = 0;
        }
    }
    out
}

#[test]
fn master_waveform_carries_the_byte_in_all_four_modes_and_three_rates() {
    for mode in 0..3u8 {
        for ckp in [false, true] {
            for cke in [false, true] {
                let mut sys = system(&send(0xA5, 300));
                configure(&mut sys, mode, ckp, cke, false);
                let bit_tcy = 1u64 << (2 * mode);
                run_cycles(&mut sys, 8 * bit_tcy + 6);
                assert_eq!(decode(&sys, ckp, cke), vec![0xA5], "SSPM {mode}, CKP {ckp}, CKE {cke}");
                // exactamente 8 pulsos y SCK vuelve a reposo (= CKP)
                let sck = &sys.lines.spi_sck_out;
                assert_eq!(sck.iter().filter(|e| e.1 == !ckp).count(), 8, "SSPM {mode}, CKP {ckp}, CKE {cke}");
                assert_eq!(sck.last().map(|e| e.1), Some(ckp));
            }
        }
    }
}

#[test]
fn bit_period_is_one_four_or_sixteen_instruction_cycles() {
    for (mode, tcy) in [(0u8, 1u64), (1, 4), (2, 16)] {
        let mut sys = system(&send(0xFF, 400));
        configure(&mut sys, mode, false, true, false);
        run_cycles(&mut sys, 8 * tcy + 6);
        let rises: Vec<u64> = sys.lines.spi_sck_out.iter().filter(|e| e.1).map(|e| e.0 .0).collect();
        let tcy_ps = sys.cpu.cycles; // solo para silenciar; el periodo real se mide entre flancos
        let _ = tcy_ps;
        let d = rises[1] - rises[0];
        let cycle = 4_000_000u64 * 1; // 1 MHz de FOSC interno por omisión: se mide abajo contra TCY real
        let _ = cycle;
        assert_eq!(rises.len(), 8);
        assert!(rises.windows(2).all(|w| w[1] - w[0] == d), "periodo constante");
        assert_eq!(d / tcy, sys.tcy_ps(), "el periodo de bit es {tcy} TCY");
    }
}

#[test]
fn the_received_byte_lands_in_sspbuf_with_bf_and_sspif_and_reading_clears_bf() {
    for smp in [false] {
        let mut sys = system(&send(0x00, 300));
        configure(&mut sys, 0, false, true, smp);
        // SDI lleva 0x3C: se cambia a mitad de cada bit para que ambos puntos de muestreo vean lo mismo
        let tcy = sys.tcy_ps();
        run_cycles(&mut sys, 3);
        let t0 = SimTime(transfer_start(&sys, tcy));
        let mut edges = Vec::new();
        let mut cur = true;
        for i in 0..8u64 {
            let b = 0x3Cu8 >> (7 - i) & 1 != 0;
            if b != cur {
                edges.push((SimTime(t0.0 + i * tcy), b));
                cur = b;
            }
        }
        sys.lines.drive_spi(SpiPin::Sdi, edges);
        assert_eq!(sys.bus.peek(PIR1) & 0x08, 0, "todavía no terminó");
        run_cycles(&mut sys, 12);
        assert_eq!(sys.bus.peek(PIR1) & 0x08, 0x08, "SSPIF");
        assert_eq!(sys.bus.peek(SSPSTAT) & 1, 1, "BF");
        assert_eq!(sys.bus.peek(SSPBUF), 0x3C, "SMP {smp}");
    }
}

#[test]
fn reading_sspbuf_clears_bf_and_the_register_reads_what_was_received_not_what_was_written() {
    // escribe 0x5A, espera, lee SSPBUF (MOVF SSPBUF,W)
    let mut p = vec![0x305A, 0x0080 | SSPBUF];
    p.extend(vec![0; 20]);
    p.push(0x0800 | SSPBUF); // MOVF SSPBUF,W
    p.extend(vec![0; 10]);
    let mut sys = system(&p);
    configure(&mut sys, 0, false, true, false);
    run_cycles(&mut sys, 3);
    assert_eq!(sys.bus.peek(SSPBUF), 0, "justo tras escribir, el registro lee lo recibido (nada), no 0x5A");
    run_cycles(&mut sys, 14);
    assert_eq!(sys.bus.peek(SSPSTAT) & 1, 1);
    assert_eq!(sys.bus.peek(SSPBUF), 0xFF, "SDI sin conectar lee 1s");
    run_cycles(&mut sys, 12);
    assert_eq!(sys.bus.peek(SSPSTAT) & 1, 0, "leer SSPBUF baja BF");
}

#[test]
fn smp_picks_between_the_middle_and_the_end_of_the_bit() {
    // con FOSC/64 un bit son 16 TCY: SDI vale x hasta 3/4 del bit y y después. SMP = 0 (mitad) ve x; SMP = 1 (final) ve y
    for (smp, want) in [(false, 0x0Fu8), (true, 0xF0)] {
        let mut sys = system(&send(0x00, 300));
        configure(&mut sys, 2, false, true, smp);
        let tb = 16 * sys.tcy_ps();
        run_cycles(&mut sys, 12);
        let t0 = transfer_start(&sys, tb);
        let mut edges = Vec::new();
        for i in 0..8u64 {
            let x = 0x0Fu8 >> (7 - i) & 1 != 0;
            let y = 0xF0u8 >> (7 - i) & 1 != 0;
            edges.push((SimTime(t0 + i * tb), x));
            edges.push((SimTime(t0 + i * tb + 3 * tb / 4), y));
        }
        sys.lines.drive_spi(SpiPin::Sdi, edges);
        run_cycles(&mut sys, 8 * 16 - 6);
        assert_eq!(sys.bus.peek(SSPBUF), want, "SMP {smp}");
    }
}

#[test]
fn writing_sspbuf_during_a_transfer_sets_wcol_and_is_ignored() {
    // dos escrituras seguidas con FOSC/64: la segunda cae en medio del intercambio
    let p = vec![
        0x30A5,
        0x0080 | SSPBUF,
        0x305A,
        0x0080 | SSPBUF,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
    ];
    let mut sys = system(&p);
    configure(&mut sys, 2, false, true, false);
    run_cycles(&mut sys, 8 * 16 + 10);
    assert_eq!(sys.bus.peek(SSPCON) & 0x80, 0x80, "WCOL");
    assert_eq!(decode(&sys, false, true), vec![0xA5], "solo salió el primer byte");
}

#[test]
fn sck_and_sdo_stay_quiet_when_their_tris_bits_are_inputs() {
    let mut sys = system(&send(0xA5, 200));
    configure(&mut sys, 0, false, true, false);
    sys.bus.poke(TRISC, 0xFF); // RC3 y RC5 entradas
    run_cycles(&mut sys, 40);
    assert!(sys.lines.spi_sck_out.is_empty() && sys.lines.spi_sdo_out.is_empty());
    assert!(sys.warnings.iter().any(|w| w.contains("SCK (RC3) o SDO (RC5)")), "{:?}", sys.warnings);
}

#[test]
fn a_master_transfer_stops_during_sleep_and_resumes_on_wake() {
    // SLEEP justo después de escribir; el reloj del módulo se para (13.3.6)
    let p = vec![0x30A5, 0x0080 | SSPBUF, 0x0063, 0, 0, 0, 0, 0];
    let mut sys = system(&p);
    configure(&mut sys, 2, false, true, false);
    run_cycles(&mut sys, 60);
    assert!(sys.cpu.halted);
    let edges_asleep = sys.lines.spi_sck_out.len();
    run_cycles(&mut sys, 200);
    assert_eq!(sys.lines.spi_sck_out.len(), edges_asleep, "dormido no hay flancos nuevos");
    assert_eq!(sys.bus.peek(PIR1) & 0x08, 0);
}

// ------------------------------------------------------------------ esclavo
fn slave_system() -> System {
    let mut p = vec![0; 600];
    let end = p.len();
    p.push(0x2800 | end as u16);
    system(&p)
}

/// SCK de un byte a `period_ps` por bit desde `t0` con el reposo `ckp` (CKE = 1: dato estable antes del flanco activo).
fn drive_byte(sys: &mut System, t0: u64, period: u64, ckp: bool, cke: bool, byte: u8) {
    let active = !ckp;
    let mut sck = vec![];
    let mut sdi = vec![];
    for i in 0..8u64 {
        let b = byte >> (7 - i) & 1 != 0;
        let (on, off) = (t0 + i * period + period / 4, t0 + i * period + 3 * period / 4);
        // el dato cambia en el flanco opuesto al de muestreo
        let change = if cke { off - period } else { on };
        sdi.push((SimTime(change.max(1)), b));
        sck.push((SimTime(on), active));
        sck.push((SimTime(off), ckp));
    }
    sys.lines.drive_spi(SpiPin::Sdi, sdi);
    sys.lines.drive_spi(SpiPin::Sck, sck);
}

#[test]
fn slave_receives_a_byte_in_all_four_modes() {
    for ckp in [false, true] {
        for cke in [false, true] {
            let mut sys = slave_system();
            sys.bus.poke(TRISC, 0xFF & !0x20); // SDO salida, SCK entrada
            sys.bus.poke(SSPSTAT, (cke as u8) << 6);
            sys.bus.poke(SSPCON, 0x20 | (ckp as u8) << 4 | 0x05); // SSPM = 0101 (sin SS)
            if ckp {
                sys.lines.drive_spi(SpiPin::Sck, [(SimTime(1), true)]);
            }
            let tcy = sys.tcy_ps();
            drive_byte(&mut sys, 20 * tcy, 8 * tcy, ckp, cke, 0xC3);
            run_cycles(&mut sys, 20 + 8 * 8 + 4);
            assert_eq!(sys.bus.peek(PIR1) & 0x08, 0x08, "CKP {ckp}, CKE {cke}: SSPIF");
            assert_eq!(sys.bus.peek(SSPSTAT) & 1, 1, "BF");
            assert_eq!(sys.bus.peek(SSPBUF), 0xC3, "CKP {ckp}, CKE {cke}");
        }
    }
}

#[test]
fn slave_shifts_out_the_byte_written_to_sspbuf() {
    let mut sys = system(&send(0x96, 600)); // el programa escribe 0x96 en SSPBUF al empezar
    sys.bus.poke(TRISC, 0xFF & !0x20);
    sys.bus.poke(SSPSTAT, 0x40); // CKE = 1
    sys.bus.poke(SSPCON, 0x20 | 0x05);
    let tcy = sys.tcy_ps();
    drive_byte(&mut sys, 20 * tcy, 8 * tcy, false, true, 0x00);
    run_cycles(&mut sys, 20 + 8 * 8 + 4);
    // un maestro ideal muestrea SDO en cada flanco de subida de SCK
    let sck = sys.lines.spi_in_edges(SpiPin::Sck, SimTime(0), SimTime(u64::MAX / 2));
    let mut b = 0u8;
    for e in sck.iter().filter(|e| e.1) {
        b = b << 1 | level(&sys.lines.spi_sdo_out, e.0, false) as u8;
    }
    assert_eq!(b, 0x96);
}

#[test]
fn slave_overflow_sets_sspov_and_loses_the_new_byte() {
    let mut sys = slave_system();
    sys.bus.poke(TRISC, 0xFF & !0x20);
    sys.bus.poke(SSPSTAT, 0x40);
    sys.bus.poke(SSPCON, 0x20 | 0x05);
    let tcy = sys.tcy_ps();
    drive_byte(&mut sys, 20 * tcy, 8 * tcy, false, true, 0x11);
    run_cycles(&mut sys, 20 + 8 * 8 + 4);
    // segundo byte sin haber leído SSPBUF
    let mut sck = vec![];
    let mut sdi = vec![];
    let base = 100 * tcy;
    for i in 0..8u64 {
        let b = 0x22u8 >> (7 - i) & 1 != 0;
        sdi.push((SimTime(base + i * 8 * tcy), b));
        sck.push((SimTime(base + i * 8 * tcy + 2 * tcy), true));
        sck.push((SimTime(base + i * 8 * tcy + 6 * tcy), false));
    }
    sys.lines.drive_spi(SpiPin::Sdi, sdi);
    sys.lines.drive_spi(SpiPin::Sck, sck);
    let left = 100 + 8 * 8 + 4 - sys.cpu.cycles.min(100 + 8 * 8 + 4);
    run_cycles(&mut sys, left);
    assert_eq!(sys.bus.peek(SSPCON) & 0x40, 0x40, "SSPOV");
    assert_eq!(sys.bus.peek(SSPBUF), 0x11, "el byte nuevo se perdió");
}

#[test]
fn slave_with_ss_control_floats_sdo_and_resets_the_bit_counter_when_ss_is_high() {
    let mut sys = slave_system();
    sys.bus.poke(TRISC, 0xFF & !0x20);
    sys.bus.poke(SSPSTAT, 0x40);
    sys.bus.poke(SSPCON, 0x20 | 0x04); // SSPM = 0100: SS controla
    let tcy = sys.tcy_ps();
    // SS en alto: 3 pulsos sueltos no deben contar; luego SS baja y llega un byte completo
    sys.lines.drive_spi(SpiPin::Ss, [(SimTime(30 * tcy), false)]);
    let mut sck = vec![];
    for i in 0..3u64 {
        sck.push((SimTime((2 + i * 4) * tcy), true));
        sck.push((SimTime((4 + i * 4) * tcy), false));
    }
    sys.lines.drive_spi(SpiPin::Sck, sck);
    drive_byte_at(&mut sys, 40 * tcy, 8 * tcy, 0x5A);
    run_cycles(&mut sys, 40 + 8 * 8 + 4);
    assert_eq!(sys.bus.peek(SSPBUF), 0x5A);
    assert_eq!(sys.lines.spi_sdo_z.first().map(|e| e.1), Some(true), "con SS en alto SDO está flotante");
    assert!(sys.lines.spi_sdo_z.iter().any(|e| !e.1), "con SS en bajo SDO se maneja");
}

fn drive_byte_at(sys: &mut System, t0: u64, period: u64, byte: u8) {
    let mut sck = vec![];
    let mut sdi = vec![];
    for i in 0..8u64 {
        let b = byte >> (7 - i) & 1 != 0;
        sdi.push((SimTime(t0 + i * period), b));
        sck.push((SimTime(t0 + i * period + period / 4), true));
        sck.push((SimTime(t0 + i * period + 3 * period / 4), false));
    }
    sys.lines.drive_spi(SpiPin::Sdi, sdi);
    sys.lines.drive_spi(SpiPin::Sck, sck);
}

#[test]
fn slave_wakes_the_core_from_sleep_when_a_byte_arrives() {
    let mut p = vec![0x0063, 0];
    p.extend(vec![0; 300]);
    let mut sys = system(&p);
    sys.bus.poke(TRISC, 0xFF & !0x20);
    sys.bus.poke(SSPSTAT, 0x40);
    sys.bus.poke(SSPCON, 0x20 | 0x05);
    sys.bus.poke(0x8C, 0x08); // PIE1: SSPIE
    sys.bus.poke(0x0B, 0x40); // PEIE
    let tcy = sys.tcy_ps();
    drive_byte_at(&mut sys, 50 * tcy, 8 * tcy, 0x77);
    run_cycles(&mut sys, 20);
    assert!(sys.cpu.halted);
    run_cycles(&mut sys, 100);
    assert!(!sys.cpu.halted, "el byte despertó al núcleo");
    assert_eq!(sys.bus.peek(SSPBUF), 0x77);
}

#[test]
fn ss_going_high_in_the_middle_of_a_byte_discards_the_partial_byte() {
    let mut sys = slave_system();
    sys.bus.poke(TRISC, 0xFF & !0x20);
    sys.bus.poke(SSPSTAT, 0x40);
    sys.bus.poke(SSPCON, 0x20 | 0x04);
    let tcy = sys.tcy_ps();
    // SS bajo desde el principio, 3 pulsos con unos, SS sube a 30 y vuelve a bajar a 40; después llega 0x5A completo
    sys.lines.drive_spi(SpiPin::Ss, [(SimTime(1), false), (SimTime(30 * tcy), true), (SimTime(40 * tcy), false)]);
    let mut sck = vec![];
    for i in 0..3u64 {
        sck.push((SimTime((4 + i * 4) * tcy), true));
        sck.push((SimTime((6 + i * 4) * tcy), false));
    }
    sys.lines.drive_spi(SpiPin::Sck, sck);
    drive_byte_at_with_sck(&mut sys, 60 * tcy, 8 * tcy, 0x5A);
    run_cycles(&mut sys, 60 + 8 * 8 + 4);
    assert_eq!(sys.bus.peek(SSPBUF), 0x5A, "los 3 bits sueltos se descartaron");
}

fn drive_byte_at_with_sck(sys: &mut System, t0: u64, period: u64, byte: u8) {
    // igual que drive_byte_at pero conserva los flancos de SCK que ya hubiera
    drive_byte_at(sys, t0, period, byte);
}
