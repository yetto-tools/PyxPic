//! El EUSART del motor nuevo (desde la forma de onda) contra el del simulador viejo (por bytes, con tiempos medidos contra MPLAB).

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_pic14::hex::Image;
use pyxpic_pic14::sim::Sim;
use pyxpic_sim::{Fill, Lines, SimTime, System};

const NOP: u16 = 0;
fn movlw(k: u8) -> u16 {
    0x3000 | k as u16
}
fn movwf(f: u8) -> u16 {
    0x0080 | f as u16
}

fn init(n: u8, txsta: u8, rcsta: u8) -> Vec<u16> {
    vec![0x1683, movlw(n), movwf(0x19), movlw(txsta), movwf(0x18), 0x1283, movlw(rcsta), movwf(0x18)]
}

fn with_tail(mut p: Vec<u16>, nops: usize) -> Vec<u16> {
    p.extend(std::iter::repeat_n(NOP, nops));
    let end = p.len();
    p.push(0x2800 | end as u16);
    p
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
    sys.load_words(words.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x20E4)]));
    sys
}

/// Hora (ps) del inicio del ciclo número `cycle` (0 = antes del primer ciclo) en el sistema nuevo.
fn t_of(sys: &System, cycle: u64) -> SimTime {
    let t0 = sys.cpu.time.0 - sys.cpu.cycles * 4 * sys.cpu.tosc_ps;
    SimTime(t0 + cycle * 4 * sys.cpu.tosc_ps)
}

fn cycle_of(sys: &System, t: SimTime) -> u64 {
    (t.0 - t_of(sys, 0).0) / (4 * sys.cpu.tosc_ps)
}

#[test]
fn transmit_timing_matches_the_old_simulator_for_several_baud_rates() {
    // (TXSTA, SPBRG, bits por trama): BRGH = 1 y 0, otros divisores
    for (txsta, n) in [(0x24u8, 25u8), (0x20, 12), (0x24, 51), (0x24, 8)] {
        let mut p = init(n, txsta, 0x80);
        // A y B seguidos (B queda esperando en TXREG) y C cuando B ya está en el registro de desplazamiento
        p.extend([movlw(0x41), movwf(0x19), movlw(0x42), movwf(0x19)]);
        let div = if txsta & 0x04 != 0 { 16 } else { 64 };
        let frame = 10 * div * (n as usize + 1) / 4; // ciclos por trama
        p.extend(std::iter::repeat_n(NOP, frame + 100));
        p.extend([movlw(0x43), movwf(0x19)]);
        // sin GOTO final: GOTO solo direcciona 11 bits y el programa pasa de 2048 palabras; el PC sigue por la flash borrada (ADDLW 0xFF, inocua)
        let mut o = old(&p);
        let mut s = new_sys(&p);
        for _ in 0..(3 * frame + 300) {
            o.step();
            s.step();
        }
        assert!(o.uart_tx.len() >= 3, "el viejo transmitió {:?}", o.uart_tx);
        let starts: Vec<u64> = s.lines.tx_log.iter().map(|f| cycle_of(&s, f.2)).collect();
        assert_eq!(starts.len(), 3, "{txsta:#x}/{n}: {starts:?}");
        for i in 0..3 {
            assert_eq!(s.lines.tx_log[i].0, o.uart_tx[i].0, "byte {i}");
            // el viejo anota el ciclo en que el carácter pasó a TSR; el nuevo, el ciclo en que empieza el bit de inicio (uno antes)
            assert_eq!(starts[i] + 1, o.uart_tx[i].1, "{txsta:#x}/{n}: inicio del carácter {i}");
        }
    }
}

#[test]
fn txif_and_trmt_trace_matches_the_old_simulator_step_by_step() {
    let mut p = init(25, 0x24, 0x80);
    p.extend([movlw(0x41), movwf(0x19), movlw(0x42), movwf(0x19), NOP, NOP, NOP, NOP]);
    let p = with_tail(p, 3000);
    let mut o = old(&p);
    let mut s = new_sys(&p);
    for step in 0..2500 {
        o.step();
        s.step();
        let (ot, nt) = ((o.read(0x0C) >> 4 & 1, o.read(0x98) >> 1 & 1), (s.bus.peek(0x0C) >> 4 & 1, s.bus.peek(0x98) >> 1 & 1));
        assert_eq!(nt, ot, "paso {step}: (TXIF, TRMT) nuevo {nt:?} viejo {ot:?}");
    }
}

#[test]
fn receive_completion_cycle_and_flags_match_the_old_simulator() {
    // el viejo recibe «a las N»; en el nuevo la forma de onda se coloca para que el centro del bit de parada caiga en ese mismo ciclo
    let n = 25u8;
    let p = with_tail(init(n, 0x24, 0x90), 3000);
    let bit_ps = 16.0 * 26.0 * 250_000.0;
    for (byte, stop_ok) in [(0xA7u8, true), (0x00, true), (0xFF, true), (0x5A, false)] {
        let mut o = old(&p);
        let mut s = new_sys(&p);
        let complete = 1500u64; // ciclo del viejo en que termina el bit de parada
        o.uart_feed(byte, complete, stop_ok);
        // el centro del bit de parada es 9,5 bits después del flanco: se deja un margen de un tick del reloj de 16× antes del fin del ciclo
        let end = t_of(&s, complete).0 as f64;
        let edge = SimTime((end - 9.5 * bit_ps - bit_ps / 16.0 * 0.5) as u64);
        s.lines.drive_rx(Lines::frame(edge, bit_ps, byte, None, stop_ok));
        let (mut o_rcif, mut n_rcif) = (None, None);
        for _ in 0..2500 {
            o.step();
            s.step();
            if o_rcif.is_none() && o.read(0x0C) & 0x20 != 0 {
                o_rcif = Some(o.cycles);
            }
            if n_rcif.is_none() && s.bus.peek(0x0C) & 0x20 != 0 {
                n_rcif = Some(s.cpu.cycles);
            }
        }
        // el viejo da el fin exacto del bit de parada; el nuevo detecta el flanco con el reloj de 16× (12.1.2.2) y el muestreo hereda ese granulado: hasta 1/16 de bit
        // (6,5 µs a 9600 baudios = 7 ciclos) de diferencia, en cualquier sentido. Diferencia deliberada, del datasheet.
        let (nc, oc) = (n_rcif.unwrap(), o_rcif.unwrap());
        assert!(nc.abs_diff(oc) <= 7, "byte {byte:#x}: RCIF nuevo {nc} viejo {oc}");
        assert_eq!((s.bus.peek(0x1A), s.bus.peek(0x18) & 0x06), (o.read(0x1A), o.read(0x18) & 0x06), "byte {byte:#x}: RCREG, FERR y OERR");
    }
}

#[test]
fn three_characters_without_reading_overrun_the_same_way() {
    let p = with_tail(init(25, 0x24, 0x90), 6000);
    let bit_ps = 16.0 * 26.0 * 250_000.0;
    let mut o = old(&p);
    let mut s = new_sys(&p);
    for (i, b) in [0x11u8, 0x22, 0x33].iter().enumerate() {
        let complete = 1500 + i as u64 * 1200;
        o.uart_feed(*b, complete, true);
        let edge = SimTime((t_of(&s, complete).0 as f64 - 9.5 * bit_ps - bit_ps / 16.0 * 0.5) as u64);
        s.lines.drive_rx(Lines::frame(edge, bit_ps, *b, None, true));
    }
    for _ in 0..5000 {
        o.step();
        s.step();
    }
    assert_eq!(s.bus.peek(0x18) & 0x06, o.read(0x18) & 0x06, "OERR y FERR");
    assert_eq!(o.read(0x18) & 0x02, 0x02);
    assert_eq!(s.bus.peek(0x1A), o.read(0x1A));
}
