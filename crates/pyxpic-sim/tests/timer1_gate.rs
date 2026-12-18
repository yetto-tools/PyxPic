//! La compuerta de Timer1 del PIC16F887 (DS40001291H 6.6 y 8.8.1): el pin T1G o la salida del comparador C2, con `T1GINV`, `TMR1GE`, `T1GSS` y `C2SYNC`.

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::{Fill, SimTime, System};

fn system() -> System {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let sim = SimRegisters::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let e = ElectricalSpec::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut sys = System::new_with(&pack, &sim, Some(&e), Fill::Zero).unwrap_or_else(|e| panic!("{e}"));
    sys.realistic_startup = false;
    let mut p = vec![0; 600];
    let end = p.len() as u16;
    p.push(0x2800 | end);
    sys.load_words(p.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, ((0x3FFF & !0x7) | 0x4) & !0x8)]));
    sys.bus.poke(0x189, 0);
    sys
}

const T1CON: u16 = 0x10;
const TMR1L: u16 = 0x0E;
const CM2CON1: u16 = 0x109;
const CM2CON0: u16 = 0x108;

fn run(sys: &mut System, cycles: usize) {
    for _ in 0..cycles {
        sys.step();
    }
}

fn count(sys: &System) -> u16 {
    u16::from(sys.bus.peek(0x0F)) << 8 | u16::from(sys.bus.peek(TMR1L))
}

/// RB5 (T1G) con el nivel `lvl` a partir de `us` microsegundos desde ahora.
fn t1g(sys: &mut System, us: u64, lvl: bool) {
    let t = sys.cpu.time.0 + us * 1_000_000;
    sys.lines.drive_pin('B', 5, SimTime(t), Some(lvl));
}

#[test]
fn the_t1g_pin_gates_the_timer_active_low_by_default_and_active_high_with_t1ginv() {
    for (inv, counts_when_high) in [(false, false), (true, true)] {
        let mut sys = system();
        sys.bus.poke(CM2CON1, 0x02); // T1GSS = 1: pin T1G
        sys.bus.poke(T1CON, 0x41 | if inv { 0x80 } else { 0 }); // TMR1GE, TMR1ON
        t1g(&mut sys, 1, !counts_when_high);
        run(&mut sys, 5);
        let a = count(&sys);
        run(&mut sys, 20);
        assert_eq!(count(&sys), a, "compuerta cerrada: no cuenta (T1GINV {inv})");
        t1g(&mut sys, 1, counts_when_high);
        run(&mut sys, 3);
        let b = count(&sys);
        run(&mut sys, 20);
        assert_eq!(count(&sys) - b, 20, "compuerta abierta: cuenta un ciclo cada vez (T1GINV {inv})");
    }
}

#[test]
fn without_tmr1ge_the_gate_is_ignored() {
    let mut sys = system();
    sys.bus.poke(CM2CON1, 0x02);
    sys.bus.poke(T1CON, 0x01 | 0x80); // sin TMR1GE
    t1g(&mut sys, 1, false); // con INV = 1 la compuerta estaría cerrada
    run(&mut sys, 5);
    let a = count(&sys);
    run(&mut sys, 20);
    assert_eq!(count(&sys) - a, 20);
}

#[test]
fn comparator_c2_gates_the_timer_when_t1gss_is_clear_and_the_synchronized_output_lags_by_a_prescaler_period() {
    for sync in [false, true] {
        let mut sys = system();
        // C2: C2IN+ (AN2) frente a C12IN0- (AN0); V+ alto -> C2OUT = 1
        sys.analog.adc_errors = pyxpic_sim::analog::ErrorProfile::Ideal;
        sys.analog.set_input(0, 1.0, 0.0);
        sys.analog.set_input(2, 2.0, 0.0);
        sys.bus.poke(CM2CON0, 0x80); // C2ON
        sys.bus.poke(CM2CON1, if sync { 0x01 } else { 0x00 }); // T1GSS = 0; C2SYNC
        sys.bus.poke(T1CON, 0xC1 | 0x30); // T1GINV (cuenta con C2OUT alto), TMR1GE, prescaler 1:8, TMR1ON
        run(&mut sys, 100);
        assert_eq!(sys.bus.peek(CM2CON0) & 0x40, 0x40, "C2OUT = 1");
        let open = count(&sys);
        assert!(open > 5, "con C2OUT alto cuenta: {open}");
        // C2 baja
        sys.analog.set_input(2, 0.5, 0.0);
        run(&mut sys, 12);
        let closed_at = count(&sys);
        run(&mut sys, 100);
        assert_eq!(count(&sys), closed_at, "con C2OUT bajo no cuenta (C2SYNC {sync})");
    }
}

#[test]
fn c2sync_latches_the_output_after_the_prescaler_so_one_more_increment_can_slip_through_but_raw_c2_stops_at_once() {
    // con el preescalador en 1:8 el enganche se actualiza cada 8 ciclos: tras bajar C2 puede entrar un incremento más con C2SYNC y ninguno sin él
    let extra = |sync: bool, offset: usize| {
        let mut sys = system();
        sys.analog.adc_errors = pyxpic_sim::analog::ErrorProfile::Ideal;
        sys.analog.set_input(0, 1.0, 0.0);
        sys.analog.set_input(2, 2.0, 0.0);
        sys.bus.poke(CM2CON0, 0x80);
        sys.bus.poke(CM2CON1, if sync { 0x01 } else { 0x00 });
        sys.bus.poke(T1CON, 0xF1); // T1GINV, TMR1GE, 1:8, ON
        run(&mut sys, 100 + offset);
        sys.analog.set_input(2, 0.5, 0.0);
        run(&mut sys, 3); // la salida del comparador tarda en bajar
        let before = count(&sys);
        run(&mut sys, 40);
        count(&sys) - before
    };
    let raw: Vec<u16> = (0..8).map(|o| extra(false, o)).collect();
    let synced: Vec<u16> = (0..8).map(|o| extra(true, o)).collect();
    assert!(raw.iter().all(|&e| e <= 1), "sin sincronizar, la compuerta cierra enseguida: {raw:?}");
    assert!(synced.iter().any(|&e| e == 1), "con C2SYNC se cuela un incremento según la fase: {synced:?}");
    assert!(synced.iter().all(|&e| e <= 2), "y nunca más de uno o dos: {synced:?}");
}
