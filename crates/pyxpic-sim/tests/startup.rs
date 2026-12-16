//! Arranque del oscilador al despertar de SLEEP y al encender (DS40001291H 4.5, 4.6 y 14.4): HFINTOSC (OS10), OST de 1024 periodos, PWRT.
//! El arranque en frío del LFINTOSC **no está en el datasheet**: es un parámetro que llega de una medida (prueba de banco T20) y, mientras falte, se avisa.

use std::path::PathBuf;

use pyxpic_device::{Cite, DevicePack, ElectricalSpec, Param, SimRegisters};
use pyxpic_sim::{Fill, System};

fn parts() -> (DevicePack, SimRegisters, ElectricalSpec) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    (DevicePack::load(&dir).unwrap(), SimRegisters::load(&dir).unwrap(), ElectricalSpec::load(&dir).unwrap())
}

/// CONFIG1: `fosc` (0..7), PWRTE (`pwrt`: true = habilitado = bit en 0), WDTE = 0.
fn config(fosc: u16, pwrt: bool) -> u16 {
    let mut c = 0x3FFF & !0x7 & !0x8;
    c |= fosc;
    if pwrt {
        c &= !0x10;
    }
    c
}

const INTE: u16 = 0x1400 | 4 << 7 | 0x0B;
const SLEEP: u16 = 0x0063;

/// BSF INTE ; [OSCCON <- osccon] ; SLEEP ; NOP ; GOTO $
fn sleeper(osccon: Option<u8>) -> Vec<u16> {
    let mut p = vec![INTE];
    if let Some(v) = osccon {
        p.extend([0x1683, 0x3000 | v as u16, 0x0080 | 0x0F, 0x1283]); // BSF RP0 ; MOVLW v ; MOVWF OSCCON ; BCF RP0
        p.extend(std::iter::repeat_n(0u16, 70)); // deja que el reloj termine de cambiar
    }
    p.extend([SLEEP, 0x0000]);
    let end = p.len();
    p.push(0x2800 | end as u16);
    p
}

fn build(electrical: &ElectricalSpec, cfg: u16, program: &[u16]) -> System {
    let (pack, sim, _) = parts();
    let mut sys = System::new_with(&pack, &sim, Some(electrical), Fill::Zero).unwrap();
    sys.load_words(program.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, cfg)]));
    sys
}

/// Duerme, deja pasar un rato, levanta INTF desde fuera y cuenta los ciclos que el núcleo tarda en volver a ejecutar.
fn wake_cycles(sys: &mut System) -> u64 {
    while !sys.cpu.halted {
        assert!(sys.cpu.cycles < 5_000);
        sys.step();
    }
    for _ in 0..50 {
        sys.step();
    }
    let (a, b) = sys.bus.bit_of("INTF").unwrap();
    sys.bus.hw_set(a, 1 << b, 1 << b);
    let from = sys.cpu.cycles;
    while sys.cpu.halted {
        sys.step();
        assert!(sys.cpu.cycles < from + 10_000);
    }
    sys.cpu.cycles - from
}

#[test]
fn waking_with_the_hfintosc_takes_its_startup_time() {
    // 4 MHz, 1 µs por ciclo: TIOSC ST típico a 5 V = 6 µs (OS10): 1 ciclo en notar la causa (como sin modelo) más 6 de arranque
    let (_, _, e) = parts();
    let mut sys = build(&e, config(4, false), &sleeper(None));
    assert_eq!(wake_cycles(&mut sys), 1 + 6);
    // sin modelar el arranque (como el simulador viejo) despierta de inmediato
    let mut sys = build(&e, config(4, false), &sleeper(None));
    sys.realistic_startup = false;
    assert_eq!(wake_cycles(&mut sys), 1);
}

#[test]
fn waking_with_the_lfintosc_off_uses_the_measured_startup_and_warns_while_it_is_missing() {
    // OSCCON = 0x01: IRCF = 000 (31 kHz), SCS = 1; el perro guardián apagado: el LFINTOSC se apaga al dormir
    let (_, _, e) = parts();
    let mut sys = build(&e, config(4, false), &sleeper(Some(0x01)));
    let without = wake_cycles(&mut sys);
    assert_eq!(without, 1, "sin el dato no se inventa un retardo");
    assert!(sys.warnings.iter().any(|w| w.contains("LFINTOSC") && w.contains("T20")), "{:?}", sys.warnings);

    // con una medida de 300 µs (a 31 kHz un ciclo dura 129 µs): 3 ciclos de arranque además del de detección
    let mut with = e.clone();
    with.params.insert(
        "osc.lfintosc_start_us".into(),
        Param { unit: "µs".into(), min: None, typ: Some(300.0), max: None, conditions: Some("medida de prueba".into()), cite: Cite { doc: "MEDIDA-T20".into(), page: 1, table: None } },
    );
    let mut sys = build(&with, config(4, false), &sleeper(Some(0x01)));
    assert_eq!(wake_cycles(&mut sys), 1 + 3);
    assert!(sys.warnings.iter().all(|w| !w.contains("T20")), "con el dato ya no se avisa: {:?}", sys.warnings);
}

#[test]
fn the_watchdog_keeps_the_lfintosc_on_so_waking_has_no_extra_delay() {
    // con WDTE = 1 el LFINTOSC sigue encendido dormido: despierta sin arranque
    let (_, _, e) = parts();
    let cfg = config(4, false) | 0x8; // WDTE = 1
    let mut sys = build(&e, cfg, &sleeper(Some(0x01)));
    assert_eq!(wake_cycles(&mut sys), 1);
}

#[test]
fn an_external_crystal_waits_1024_periods_for_the_ost_when_waking() {
    // HS (010) a 20 MHz: 1024 · 50 ns = 51,2 µs; un ciclo dura 200 ns => 256 ciclos de arranque
    let (_, _, e) = parts();
    let mut sys = build(&e, config(2, false), &sleeper(None));
    sys.set_clock_hz(20_000_000);
    assert_eq!(wake_cycles(&mut sys), 1 + 256);
}

#[test]
fn power_up_waits_for_the_pwrt_when_enabled_and_for_the_oscillator() {
    let (_, _, e) = parts();
    // interno con PWRT habilitado: 65 ms típicos (reset.tpwrt_ms) + 6 µs del HFINTOSC
    let sys = build(&e, config(4, true), &[]);
    assert_eq!(sys.power_on_delay_ps(), 65_000_000_000 + 6_000_000);
    assert_eq!(sys.cpu.time.0, sys.power_on_delay_ps(), "la primera instrucción empieza después");
    // sin PWRT solo el arranque del oscilador
    let sys = build(&e, config(4, false), &[]);
    assert_eq!(sys.power_on_delay_ps(), 6_000_000);
    // cristal HS: OST = 1024 TOSC (a 4 MHz de partida 250 ns => 256 µs), sin arranque del HFINTOSC
    let sys = build(&e, config(2, false), &[]);
    assert_eq!(sys.power_on_delay_ps(), 1024 * 250_000);
}
