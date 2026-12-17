//! Los módulos CCP del motor nuevo contra el simulador viejo: inicio de cada periodo de PWM y ciclo de trabajo enganchado, ciclo del `match` de comparación y valor capturado.
//! (El viejo escribe el nivel del pin una vez por ciclo; el nuevo da los flancos con resolución de TOSC: eso no se compara, está en `pyxpic-sim/tests/ccp.rs`.)

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_pic14::hex::Image;
use pyxpic_pic14::sim::Sim;
use pyxpic_sim::{Fill, SimTime, System};

const NOP: u16 = 0;
fn movlw(k: u8) -> u16 {
    0x3000 | k as u16
}
fn movwf(f: u8) -> u16 {
    0x0080 | f as u16
}

fn with_tail(mut p: Vec<u16>, nops: usize) -> Vec<u16> {
    p.extend(std::iter::repeat_n(NOP, nops));
    let end = p.len();
    p.push(0x2800 | end as u16);
    p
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

fn image(words: &[u16]) -> Image {
    let mut img = Image::new();
    img.extend(0, words).unwrap();
    img.set(0x2007, 0x20E4).unwrap();
    img
}

fn cycle_of(sys: &System, t: SimTime) -> u64 {
    (t.0 - (sys.cpu.time.0 - sys.cpu.cycles * 4 * sys.cpu.tosc_ps)) / (4 * sys.cpu.tosc_ps)
}

#[test]
fn pwm_period_starts_and_latched_duty_match_the_old_simulator() {
    // (PR2, T2CON, CCPR1L, DC1B) con los tres preescaladores y distintos ciclos de trabajo
    for (pr2, t2con, l, dcb) in [(99u8, 0x04u8, 50u8, 0u8), (99, 0x05, 25, 2), (49, 0x07, 10, 1), (199, 0x04, 255, 3), (9, 0x04, 0, 0)] {
        let p = vec![0x1683, movlw(pr2), movwf(0x12), movlw(0xFB), movwf(0x07), 0x1283, movlw(l), movwf(0x15), movlw(0x0C | dcb << 4), movwf(0x17), movlw(t2con), movwf(0x12)];
        let p = with_tail(p, 4000);
        // modo dispositivo: es el que aplica la corrección medida en MPLAB (al encender Timer2 el ciclo de la escritura no cuenta); `Sim::new` empieza un ciclo antes
        let mut old = Sim::device(&image(&p));
        let mut new = new_sys(&p);
        for _ in 0..3500 {
            old.step();
            new.step();
        }
        let o: Vec<(u64, u16)> = old.pwm_events.iter().filter(|e| e.ccp == 1).map(|e| (e.cycle, e.duty)).collect();
        let n: Vec<(u64, u16)> = new.lines.pwm_log.iter().filter(|e| e.0 == 0).map(|e| (cycle_of(&new, e.1), e.2)).collect();
        assert!(o.len() >= 2, "el viejo no vio periodos con PR2 = {pr2}, T2CON = {t2con:#x}");
        let k = o.len().min(n.len());
        assert_eq!(&n[..k], &o[..k], "PR2 = {pr2}, T2CON = {t2con:#x}, CCPR1L = {l}, DC1B = {dcb}");
    }
}

/// Comparación en modo dispositivo del viejo (solo ahí actúa): TMR1 encendido, CCPR1 = `ccpr`.
fn compare_program(ccpr: u16, mode: u8) -> Vec<u16> {
    with_tail(vec![movlw(ccpr as u8), movwf(0x15), movlw((ccpr >> 8) as u8), movwf(0x16), movlw(mode), movwf(0x17), movlw(0x01), movwf(0x10)], 700)
}

#[test]
fn compare_match_cycle_and_special_event_match_the_old_simulator() {
    for (ccpr, mode) in [(100u16, 0x08u8), (37, 0x0A), (60, 0x0B)] {
        let p = compare_program(ccpr, mode);
        let mut old = Sim::device(&image(&p));
        let mut new = new_sys(&p);
        let (mut o_cycles, mut n_cycles) = (Vec::new(), Vec::new());
        let (mut o_prev, mut n_prev) = (0u8, 0u8);
        for _ in 0..600 {
            old.step();
            new.step();
            let (o, n) = (old.read(0x0C) >> 2 & 1, new.bus.peek(0x0C) >> 2 & 1);
            if o == 1 && o_prev == 0 {
                o_cycles.push(old.cycles);
            }
            if n == 1 && n_prev == 0 {
                n_cycles.push(new.cpu.cycles);
            }
            // el programa no borra CCP1IF: se borra desde fuera para ver cada repetición del evento especial
            if o == 1 {
                old.write(0x0C, old.read(0x0C) & !0x04);
            }
            if n == 1 {
                new.bus.poke(0x0C, new.bus.peek(0x0C) & !0x04);
            }
            (o_prev, n_prev) = (0, 0);
        }
        assert!(!o_cycles.is_empty(), "el viejo no hizo match con {mode:#x}");
        let k = o_cycles.len().min(n_cycles.len());
        assert_eq!(&n_cycles[..k], &o_cycles[..k], "CCPR1 = {ccpr}, modo {mode:#x}: ciclo de CCP1IF");
        assert_eq!(n_cycles.len(), o_cycles.len(), "mismo número de coincidencias");
    }
}

#[test]
fn capture_copies_the_same_tmr1_value_as_the_old_simulator() {
    let p = with_tail(vec![movlw(0x05), movwf(0x17), movlw(0x01), movwf(0x10)], 1500);
    let mut old = Sim::device(&image(&p));
    let mut new = new_sys(&p);
    // flancos de subida en RC2 en los ciclos 200, 450 y 900
    let cycles = [200u64, 450, 900];
    old.set_input('C', 2, Some(false));
    for (i, c) in cycles.iter().enumerate() {
        old.schedule_input(*c, 'C', 2, Some(true));
        old.schedule_input(*c + 50, 'C', 2, Some(false));
        let t = |cy: u64| SimTime(new.cpu.time.0 + cy * 1_000_000);
        new.lines.drive_ccp_in(0, [(t(*c), true), (t(*c + 50), false)]);
        let _ = i;
    }
    let mut seen = Vec::new();
    for _ in 0..1200 {
        old.step();
        new.step();
        let o = (old.read(0x15), old.read(0x16));
        let n = (new.bus.peek(0x15), new.bus.peek(0x16));
        if seen.last() != Some(&(o, n)) {
            seen.push((o, n));
        }
    }
    for (o, n) in &seen {
        assert_eq!(n, o, "CCPR1 (L, H) nuevo {n:?} viejo {o:?}");
    }
    assert!(seen.len() >= 4, "tres capturas distintas: {seen:?}");
}
