//! El PIC10F200/202 (baseline) dentro de `System`: GPIO como puerto A, TRIS/OPTION, Timer0, pull-ups, perro guardián y despertar con reset.

use std::path::PathBuf;

use pyxpic_device::{DevicePack, SimRegisters};
use pyxpic_sim::{Fill, SimTime, System};

fn system(chip: &str, program: &[u16], config: Option<u16>) -> System {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices").join(chip);
    let pack = DevicePack::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let sim = SimRegisters::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut sys = System::new(&pack, &sim, Fill::Zero).unwrap_or_else(|e| panic!("{e}"));
    sys.realistic_startup = false;
    let top = (pack.memory.program.words - 1) as u32;
    // el reset empieza en la última palabra (el MOVLW del OSCCAL): se pone un NOP para no tocar W
    sys.load_words([(top, 0)]);
    sys.load_words(program.iter().enumerate().map(|(i, w)| (i as u32, *w)));
    if let Some(c) = config {
        sys.load_words([(0xFFF, c)]);
    }
    sys
}

fn movlw(k: u8) -> u16 {
    0xC00 | k as u16
}
fn movwf(f: u8) -> u16 {
    0x020 | f as u16
}
fn movf(f: u8, d: u16) -> u16 {
    0x200 | d << 5 | f as u16
}
fn bsf(f: u8, b: u16) -> u16 {
    0x500 | b << 5 | f as u16
}
fn bcf(f: u8, b: u16) -> u16 {
    0x400 | b << 5 | f as u16
}
fn goto(k: u16) -> u16 {
    0xA00 | k
}
const NOP: u16 = 0x000;
const OPTION: u16 = 0x002;
const SLEEP: u16 = 0x003;
const TRIS6: u16 = 0x006;
const GPIO: u8 = 0x06;
const STATUS: u16 = 0x03;

fn run(sys: &mut System, cycles: u64) {
    let end = sys.cpu.cycles + cycles;
    while sys.cpu.cycles < end {
        sys.step();
    }
}

/// Avanza hasta que el núcleo deja de dormir (con un tope de ciclos).
fn until_awake(sys: &mut System, limit: u64) {
    let end = sys.cpu.cycles + limit;
    while sys.cpu.halted && sys.cpu.cycles < end {
        sys.step();
    }
    assert!(!sys.cpu.halted, "no despertó en {limit} ciclos");
}

#[test]
fn the_baseline_system_builds_and_starts_at_the_last_word() {
    for (chip, last) in [("pic10f200", 0xFFu16), ("pic10f202", 0x1FF), ("pic10f206", 0x1FF)] {
        let sys = system(chip, &[], None);
        assert_eq!(sys.cpu.pc, last, "{chip}");
    }
}

#[test]
fn gpio_blinks_through_tris_and_the_pin_waveform_has_the_cycle_times() {
    // GP0..GP2 salidas (TRIS = 0b1000); bucle: GP0 = 1, GP0 = 0, GOTO
    let p = [movlw(0x08), TRIS6, bsf(GPIO, 0), bcf(GPIO, 0), goto(2)];
    let mut sys = system("pic10f200", &p, None);
    run(&mut sys, 60);
    let edges = &sys.lines.pin_out[0]; // GP0 es el pin 0 del puerto A
    assert!(edges.len() >= 6, "{edges:?}");
    let ups: Vec<u64> = edges.windows(2).filter(|w| w[1].1 == Some(true)).map(|w| w[1].0 .0).collect();
    // un periodo: BSF (1) + BCF (1) + GOTO (2) = 4 ciclos de 1 µs
    let period = ups[1] - ups[0];
    assert_eq!(period, 4_000_000, "4 ciclos a 4 MHz");
}

#[test]
fn an_input_pin_reads_the_external_level_and_a_floating_one_reads_zero_unless_gppu_pulls_it_up() {
    // OPTION con GPPU = 0 (pull-ups de GP0, GP1, GP3 activos) y GPWU = 1: 0xBF; GP0 de entrada (TRIS por omisión)
    let mut p = vec![movlw(0xFF), OPTION, movf(GPIO, 0), movwf(0x10)];
    p.extend([movlw(0xBF), OPTION, movf(GPIO, 0), movwf(0x11), NOP, NOP, NOP, NOP, movf(GPIO, 0), movwf(0x12), goto(14)]);
    let mut sys = system("pic10f200", &p, None);
    run(&mut sys, 6); // el reset ejecuta la última palabra (1 ciclo) y después las cuatro primeras instrucciones
    assert_eq!(sys.bus.peek(0x10) & 0x0F, 0x00, "sin pull-up ni señal: lee 0");
    run(&mut sys, 4);
    assert_eq!(sys.bus.peek(0x11) & 0x0B, 0x0B, "GPPU = 0: GP0, GP1 y GP3 suben; GP2 no tiene pull-up");
    assert_eq!(sys.bus.peek(0x11) & 0x04, 0);
    // el exterior tira de GP1 a 0
    let t = sys.cpu.time;
    sys.lines.drive_pin('A', 1, t, Some(false));
    run(&mut sys, 12);
    assert_eq!(sys.bus.peek(0x12) & 0x0B, 0x09, "GP1 a 0 desde fuera");
}

#[test]
fn timer0_counts_with_the_prescaler_and_the_option_register() {
    // OPTION = 0xC7: T0CS = 0 (reloj interno), PSA = 0 (preescalador a Timer0), PS = 111 (1:256)
    let p = [movlw(0xC7), OPTION, goto(2)];
    let mut sys = system("pic10f200", &p, None);
    run(&mut sys, 600);
    // ~598 ciclos desde OPTION con un preescalador 1:256: dos incrementos
    assert_eq!(sys.bus.peek(0x01), 2);
    // con PSA = 1 (preescalador al WDT) cuenta cada ciclo
    let p = [movlw(0xCF), OPTION, goto(2)];
    let mut sys = system("pic10f200", &p, None);
    run(&mut sys, 102);
    assert_eq!(sys.bus.peek(0x01), 101, "un incremento por ciclo desde el ciclo en que OPTION escribe (inclusive)");
}

#[test]
fn a_pin_change_wakes_from_sleep_with_a_reset_and_gpwuf() {
    // GPWU = 0 (despertar por cambio), GPPU = 1; se lee GPIO (referencia) y se duerme; RAM[10] = 0x5A debe sobrevivir
    let p = [movlw(0x5A), movwf(0x10), movlw(0x7F), OPTION, movf(GPIO, 0), SLEEP, NOP, NOP];
    let mut sys = system("pic10f200", &p, None);
    run(&mut sys, 20);
    assert!(sys.cpu.halted, "dormido");
    assert_eq!(sys.bus.peek(STATUS as u16) & 0x18, 0x10, "SLEEP: TO = 1, PD = 0");
    let t = SimTime(sys.cpu.time.0 + 50_000_000);
    sys.lines.drive_pin('A', 1, t, Some(true));
    until_awake(&mut sys, 100);
    let st = sys.bus.peek(STATUS as u16);
    assert_eq!(st & 0x80, 0x80, "GPWUF = 1");
    assert_eq!(st & 0x18, 0x10, "TO = 1, PD = 0");
    assert_eq!(sys.bus.peek(0x10), 0x5A, "la RAM sobrevive al reset");
}

#[test]
fn without_gpwu_a_pin_change_does_not_wake() {
    let p = [movlw(0xFF), OPTION, movf(GPIO, 0), SLEEP, NOP];
    let mut sys = system("pic10f200", &p, None);
    run(&mut sys, 10);
    assert!(sys.cpu.halted);
    let t = SimTime(sys.cpu.time.0 + 10_000_000);
    sys.lines.drive_pin('A', 0, t, Some(true));
    run(&mut sys, 200);
    assert!(sys.cpu.halted && sys.bus.peek(STATUS) & 0x80 == 0, "GPWU = 1: el cambio no despierta");
}

#[test]
fn the_watchdog_wakes_from_sleep_with_a_reset_and_resets_a_running_program() {
    // WDTE = 1 en la palabra de configuración (bit 2); MCLRE y CP en 1
    let cfg = 0xFFF;
    let p = [movlw(0xD7), OPTION, SLEEP, NOP];
    let mut sys = system("pic10f200", &p, Some(cfg));
    run(&mut sys, 10);
    assert!(sys.cpu.halted);
    // el periodo nominal es de 18 ms: 18 000 ciclos de 1 µs
    until_awake(&mut sys, 30_000);
    assert_eq!(sys.wdt_resets, 1);
    assert_eq!(sys.bus.peek(STATUS) & 0x98, 0x00, "TO = 0, PD = 0, GPWUF = 0");
    // sin SLEEP ni CLRWDT el WDT reinicia el programa
    let p = [movlw(0xD7), OPTION, goto(2)];
    let mut sys = system("pic10f200", &p, Some(cfg));
    run(&mut sys, 30_000);
    assert!(sys.wdt_resets >= 1, "el WDT reinició el programa");
    assert!(sys.warnings.iter().any(|w| w.contains("perro guardián")), "{:?}", sys.warnings);
}

#[test]
fn timer0_counts_edges_on_t0cki_which_is_gp2() {
    // OPTION = 0xEF: T0CS = 1 (T0CKI), T0SE = 0 (flanco de subida), PSA = 1 (sin preescalador de Timer0)
    let p = [movlw(0xEF), OPTION, goto(2)];
    let mut sys = system("pic10f200", &p, None);
    run(&mut sys, 10);
    let t0 = sys.cpu.time.0;
    // GP2 entrada (TRIS por omisión); cinco pulsos de 10 µs
    for i in 0..5u64 {
        sys.lines.drive_pin('A', 2, SimTime(t0 + 20_000_000 * i + 5_000_000), Some(true));
        sys.lines.drive_pin('A', 2, SimTime(t0 + 20_000_000 * i + 15_000_000), Some(false));
    }
    run(&mut sys, 150);
    assert_eq!(sys.bus.peek(0x01), 5);
}

#[test]
fn gp2_is_not_watched_for_the_wake_up_on_change() {
    let p = [movlw(0x7F), OPTION, movf(GPIO, 0), SLEEP, NOP];
    let mut sys = system("pic10f200", &p, None);
    run(&mut sys, 10);
    assert!(sys.cpu.halted);
    let t = SimTime(sys.cpu.time.0 + 10_000_000);
    sys.lines.drive_pin('A', 2, t, Some(true));
    run(&mut sys, 200);
    // si hubiera despertado, el reset reiniciaría el programa, que vuelve a dormir: la señal es GPWUF
    assert!(sys.cpu.halted && sys.bus.peek(STATUS) & 0x80 == 0, "GP2 no despierta (solo GP0, GP1 y GP3)");
}

#[test]
fn a_change_not_yet_read_when_sleep_executes_wakes_at_once() {
    // se lee GPIO como referencia, el pin cambia durante los NOP y SLEEP encuentra la diferencia pendiente
    let mut p = vec![movlw(0x7F), OPTION, movf(GPIO, 0)];
    p.extend([NOP; 30]);
    p.extend([SLEEP, NOP]);
    let mut sys = system("pic10f200", &p, None);
    run(&mut sys, 6);
    let t = SimTime(sys.cpu.time.0 + 3_000_000);
    sys.lines.drive_pin('A', 1, t, Some(true));
    let end = sys.cpu.cycles + 200;
    let mut slept = false;
    while sys.cpu.cycles < end {
        sys.step();
        slept |= sys.cpu.halted;
        if slept && !sys.cpu.halted {
            break;
        }
    }
    assert!(slept && !sys.cpu.halted, "durmió y despertó en cuanto pudo");
    assert!(sys.cpu.cycles < 6 + 40, "{}", sys.cpu.cycles);
}

#[test]
fn a_slow_rc_edge_on_an_input_pin_reaches_the_firmware_at_the_threshold_crossing() {
    use pyxpic_sim::pin::{input_wave, Buffer, ExternalStep};
    // el programa copia GPIO a RAM[0x10] en bucle (3 ciclos por vuelta); GP1 recibe 5 V por 100 kΩ y 1 nF (τ = 100 µs) desde los 20 µs
    let p = [movf(GPIO, 0), movwf(0x10), goto(0)];
    let mut sys = system("pic10f200", &p, None);
    let at = |us: u64| SimTime(us * 1_000_000);
    let w = input_wave(Buffer::Ttl, 5.0, 1e-9, 0.0, &[ExternalStep { at: at(0), volts: 0.0, ohms: 100e3 }, ExternalStep { at: at(20), volts: 5.0, ohms: 100e3 }]);
    for (t, l) in w {
        sys.lines.drive_pin('A', 1, t, l);
    }
    // cruza VIH (2 V) a 20 + 51,08 = 71,08 µs: antes lee 0, después 1
    run(&mut sys, 65);
    assert_eq!(sys.bus.peek(0x10) & 2, 0, "a los 65 µs todavía es 0");
    run(&mut sys, 15);
    assert_eq!(sys.bus.peek(0x10) & 2, 2, "a los 80 µs ya es 1");
}
