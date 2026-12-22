//! M3n: los anchos y periodos mínimos de T0CKI y T1CKI (DS40001291H p.254, parámetros 40-47) según la configuración del temporizador y el reloj del chip, medidos con la hora
//! exacta de cada flanco (no con el nivel al final del ciclo). Un pulso o un periodo más corto que el mínimo da un aviso de «comportamiento no garantizado»; el contador no lo
//! descarta por su cuenta (no se sabe qué hace el hardware).

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::{Fill, SimTime, System};

const OPTION: u16 = 0x81;
const T1CON: u16 = 0x10;
const TMR0: u16 = 0x01;
const TMR1L: u16 = 0x0E;

fn system(hz: u64) -> System {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap();
    let sim = SimRegisters::load(&dir).unwrap();
    let e = ElectricalSpec::load(&dir).unwrap();
    let mut sys = System::new_with(&pack, &sim, Some(&e), Fill::Zero).unwrap();
    sys.realistic_startup = false;
    let mut p = vec![0u16; 600];
    p.push(0x2800 | 600);
    // EC (reloj externo): la frecuencia la fija la prueba y un reinicio no la cambia
    sys.load_words(p.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x3FD3 & !0x0300 | 0x0000)]));
    sys.set_clock_hz(hz);
    sys
}

#[derive(Copy, Clone)]
enum Cfg {
    /// T0CKI sin preescalador.
    T0,
    /// T0CKI con preescalador 1:2.
    T0Pre,
    /// T0CKI con el preescalador PS<2:0> dado (1:2 · 2^PS).
    T0Ps(u8),
    /// T1CKI síncrono sin preescalador.
    T1,
    /// T1CKI síncrono con preescalador 1:2.
    T1Pre,
    /// T1CKI asíncrono sin preescalador.
    T1Async,
}

/// Tres pulsos altos de `high_ps` separados por `low_ps` bajos, desde 10 µs; devuelve los avisos de la señal y lo contado.
fn train(cfg: Cfg, hz: u64, high_ps: u64, low_ps: u64) -> (Vec<String>, u8) {
    let mut sys = system(hz);
    let (port, bit, name) = match cfg {
        Cfg::T0 | Cfg::T0Pre | Cfg::T0Ps(_) => ('A', 4, "T0CKI"),
        _ => ('C', 0, "T1CKI"),
    };
    match cfg {
        Cfg::T0 => sys.bus.poke(OPTION, 0x28),
        Cfg::T0Pre => sys.bus.poke(OPTION, 0x20),
        Cfg::T0Ps(ps) => sys.bus.poke(OPTION, 0x20 | ps),
        Cfg::T1 => sys.bus.poke(T1CON, 0x03),
        Cfg::T1Pre => sys.bus.poke(T1CON, 0x13),
        Cfg::T1Async => sys.bus.poke(T1CON, 0x07),
    }
    let mut t = 10_000_000u64;
    sys.lines.drive_pin(port, bit, SimTime(0), Some(false));
    for _ in 0..3 {
        sys.lines.drive_pin(port, bit, SimTime(t), Some(true));
        sys.lines.drive_pin(port, bit, SimTime(t + high_ps), Some(false));
        t += high_ps + low_ps;
    }
    while sys.cpu.time.ps() < t + 5_000_000 {
        sys.step();
    }
    let counted = match cfg {
        Cfg::T0 | Cfg::T0Pre | Cfg::T0Ps(_) => sys.bus.peek(TMR0),
        _ => sys.bus.peek(TMR1L),
    };
    (sys.warnings.iter().filter(|w| w.starts_with(name)).cloned().collect(), counted)
}

const NS: u64 = 1_000;

#[test]
fn a_t0cki_pulse_without_prescaler_needs_half_a_cycle_plus_20_ns_at_every_clock() {
    // TCY = 4/Fosc: 1 MHz 4 µs (2 020 ns), 4 MHz 1 µs (520 ns), 8 MHz 500 ns (270 ns), 16 MHz 250 ns (145 ns), 20 MHz 200 ns (120 ns)
    for (hz, min_ns) in [(1_000_000u64, 2020u64), (4_000_000, 520), (8_000_000, 270), (16_000_000, 145), (20_000_000, 120)] {
        // periodos largos: solo cuenta el ancho
        let long = 20_000 * NS;
        let (w, _) = train(Cfg::T0, hz, min_ns * NS, long);
        assert!(w.is_empty(), "{hz} Hz: justo el mínimo ({min_ns} ns) es válido: {w:?}");
        let (w, n) = train(Cfg::T0, hz, min_ns * NS - 1, long);
        assert_eq!(w.len(), 1, "{hz} Hz: 1 ps menos del mínimo avisa: {w:?}");
        assert!(w[0].contains("alto") && w[0].contains("parámetros 40, 41 y 42") && w[0].contains("no garantizado"), "{}", w[0]);
        assert_eq!(n, 3, "el contador sigue contando el pulso corto: no se sabe si el hardware lo descarta");
    }
}

#[test]
fn the_five_short_pulses_of_the_spec_are_judged_by_each_configuration() {
    // 4 MHz (TCY = 1 µs). Anchos de 5, 10, 15, 20 y 30 ns; periodo largo.
    let long = 20_000 * NS;
    let flagged = |cfg: Cfg, w_ns: u64| !train(cfg, 4_000_000, w_ns * NS, long).0.is_empty();
    for w in [5u64, 10, 15, 20, 30] {
        // sin preescalador (T0, T1 síncrono): todos quedan por debajo de 520 ns
        assert!(flagged(Cfg::T0, w) && flagged(Cfg::T1, w), "{w} ns");
        // T0CKI con preescalador: mínimo de 10 ns; 5 avisa y el resto no
        assert_eq!(flagged(Cfg::T0Pre, w), w < 10, "T0 con preescalador, {w} ns");
        // T1CKI síncrono con preescalador: 15 ns
        assert_eq!(flagged(Cfg::T1Pre, w), w < 15, "T1 síncrono con preescalador, {w} ns");
        // T1CKI asíncrono: 30 ns
        assert_eq!(flagged(Cfg::T1Async, w), w < 30, "T1 asíncrono, {w} ns");
    }
}

#[test]
fn the_minimum_periods_follow_the_prescaler_and_the_synchronization() {
    // T0CKI sin preescalador a 4 MHz: periodo mínimo TCY + 40 ns = 1 040 ns
    let (hz, w) = (4_000_000u64, 520 * NS);
    let (a, _) = train(Cfg::T0, hz, w, 1_040 * NS - w);
    assert!(a.is_empty(), "{a:?}");
    // (sin preescalador el periodo mínimo es justo el doble del ancho mínimo: 1 ps menos acorta también el pulso bajo)
    let (a, _) = train(Cfg::T0, hz, w, 1_040 * NS - w - 1);
    assert!(a.iter().any(|m| m.contains("periodo de 1039.999 ns")), "{a:?}");
    // con preescalador 1:2: el mayor de 20 ns o (TCY + 40 ns)/2 = 520 ns
    let (a, _) = train(Cfg::T0Pre, hz, 260 * NS, 520 * NS - 260 * NS);
    assert!(a.is_empty(), "{a:?}");
    let (a, _) = train(Cfg::T0Pre, hz, 260 * NS, 520 * NS - 260 * NS - 1);
    assert_eq!(a.len(), 1, "solo el periodo, los anchos de 260 ns bastan con preescalador (10 ns): {a:?}");
    assert!(a[0].contains("periodo"), "{a:?}");
    // T1CKI asíncrono: 60 ns de periodo con 30 ns de ancho
    let (a, _) = train(Cfg::T1Async, hz, 30 * NS, 30 * NS);
    assert!(a.is_empty(), "{a:?}");
    let (a, _) = train(Cfg::T1Async, hz, 30 * NS, 30 * NS - 1);
    assert!(a.iter().any(|m| m.contains("periodo")), "{a:?}");
    // a 20 MHz (TCY = 200 ns) el periodo sincrono sin preescalador baja a 240 ns y el ancho a 120 ns
    let (a, _) = train(Cfg::T1, 20_000_000, 120 * NS, 120 * NS);
    assert!(a.is_empty(), "{a:?}");
    let (a, _) = train(Cfg::T1, 20_000_000, 120 * NS, 120 * NS - 1);
    assert!(a.iter().any(|m| m.contains("periodo")), "{a:?}");
}

#[test]
fn the_internal_clock_and_a_driven_pin_are_not_judged() {
    // con el reloj interno (T0CS = 0) la señal de RA4 no es el reloj del temporizador
    let mut sys = system(4_000_000);
    sys.bus.poke(OPTION, 0x08);
    sys.lines.drive_pin('A', 4, SimTime(0), Some(false));
    sys.lines.drive_pin('A', 4, SimTime(10_000_000), Some(true));
    sys.lines.drive_pin('A', 4, SimTime(10_000_005), Some(false));
    for _ in 0..40 {
        sys.step();
    }
    assert!(sys.warnings.iter().all(|w| !w.starts_with("T0CKI")), "{:?}", sys.warnings);
}

#[test]
fn a_large_prescaler_at_20_mhz_leaves_only_the_20_ns_floor_of_the_period() {
    // 1:128 a 20 MHz: (TCY + 40 ns)/128 = 1,9 ns, así que manda el suelo de 20 ns; el ancho mínimo con preescalador es 10 ns
    let (a, _) = train(Cfg::T0Ps(6), 20_000_000, 10 * NS, 10 * NS);
    assert!(a.is_empty(), "20 ns de periodo con 10 ns de ancho es el límite: {a:?}");
    let (a, _) = train(Cfg::T0Ps(6), 20_000_000, 10 * NS, 10 * NS - 1);
    assert!(a.iter().any(|m| m.contains("periodo")) && a.iter().any(|m| m.contains("bajo")), "{a:?}");
    // con 1:2 el cociente (200 + 40)/2 = 120 ns es el que manda, no el suelo
    let (a, _) = train(Cfg::T0Ps(0), 20_000_000, 60 * NS, 60 * NS - 1);
    assert!(a.iter().any(|m| m.contains("periodo")), "{a:?}");
    let (a, _) = train(Cfg::T0Ps(0), 20_000_000, 60 * NS, 60 * NS);
    assert!(a.is_empty(), "{a:?}");
}
