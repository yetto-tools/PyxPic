//! PIC16F876A: pack verificado contra DS39582C, GPIO, reloj de cristal y UART.
//! El simulador modela el PIC16F887: aqui solo se usa para el nucleo, los puertos B y C y la UART, que estan en las mismas direcciones.

use std::path::PathBuf;

use pyxpic_device::DevicePack;
use pyxpic_frontend::analyze;
use pyxpic_ir::{lower, verify};
use pyxpic_pic14::codegen::Compiled;
use pyxpic_pic14::sim::Sim;
use pyxpic_pic14::{compile, CodegenError, Options};

const CONFIG_ADDR: u32 = 0x2007;

fn pack() -> DevicePack {
    let p = DevicePack::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f876a")).unwrap();
    assert_eq!(p.validate(), Vec::<String>::new());
    p
}

fn try_build(src: &str) -> Result<Compiled, CodegenError> {
    let p = pack();
    let r = analyze(src, &p.target_profile());
    let prog = r.program.unwrap_or_else(|| panic!("frontend:\n{}\n{src}", r.diagnostics.render(src, "t.py")));
    let m = lower(&prog);
    verify(&m).unwrap_or_else(|e| panic!("IR invalida: {e:?}"));
    compile(
        &m,
        &Options {
            device: p.device.name.clone(),
            program_words: p.memory.program.words,
            ram_start: 0x20,
            ram_end: 0x6F,
            config: p.config.build_words(),
            registers: p.registers.clone(),
            analog_pins: Default::default(),
            ..Options::default()
        },
    )
}

fn blink(pin: &str) -> String {
    format!("from pyxpic.device import PIC16F876A\nfrom pyxpic.periph.gpio import {pin}\nfrom pyxpic.system.time import pause\nCLOCK: Crystal\nFREQUENCY: 4MHz\n\n\ndef main() -> None:\n    {pin}.output()\n    while True:\n        {pin}.toggle()\n        pause(500)\n")
}

#[test]
fn the_pack_matches_the_datasheet_numbers() {
    let p = pack();
    assert_eq!((p.memory.program.words, p.memory.data.ram_bytes, p.memory.eeprom.bytes), (8192, 368, 256));
    assert_eq!(p.device.io_pins, 22);
    assert_eq!(p.registers.get("ADCON1").unwrap().addresses[0].0, 0x9F);
    // XT, WDT, PWRT, BOR, LVP y protecciones apagados
    assert_eq!(p.config.build_words(), vec![(CONFIG_ADDR, 0x3F39)]);
}

#[test]
fn the_blink_toggles_rb0_every_500_ms_with_a_4_mhz_crystal() {
    let c = try_build(&blink("RB0")).unwrap();
    assert_eq!(c.image.iter().find(|(a, _)| *a == CONFIG_ADDR).map(|(_, w)| w), Some(0x3F39));
    let mut sim = Sim::new(&c.image);
    let mut edges = Vec::new();
    let mut last = 0;
    for _ in 0..3 {
        let limit = sim.cycles + 600_000;
        assert!(sim.run_until(limit, |s| s.read(0x06) & 1 != last), "RB0 no cambia");
        last = sim.read(0x06) & 1;
        edges.push(sim.cycles);
    }
    assert_eq!(sim.read(0x86) & 1, 0, "TRISB0 = salida");
    for pair in edges.windows(2) {
        assert!((500_000..500_020).contains(&(pair[1] - pair[0])), "{edges:?}");
    }
}

#[test]
fn an_analog_pin_is_made_digital_with_adcon1() {
    let c = try_build(&blink("RA0")).unwrap();
    let mut sim = Sim::new(&c.image);
    sim.run_until(2_000, |s| s.read(0x85) & 1 == 0);
    assert_eq!(sim.read(0x9F), 0x06, "ADCON1: todo digital\n{}", c.listing);
    assert_eq!(sim.read(0x85) & 1, 0, "TRISA0 = salida");
}

#[test]
fn pins_that_the_28_pin_package_does_not_have_are_rejected() {
    for pin in ["RD0", "RE0", "RA6"] {
        assert!(analyze(&blink(pin), &pack().target_profile()).program.is_none(), "{pin}");
    }
}

#[test]
fn the_chip_has_no_internal_oscillator() {
    let src = blink("RB0").replace("CLOCK: Crystal", "CLOCK: Internal");
    let r = analyze(&src, &pack().target_profile());
    let text = r.diagnostics.render(&src, "t.py");
    assert!(r.program.is_none() && text.contains("no tiene oscilador interno"), "{text}");
}

#[test]
fn untested_peripherals_are_rejected_with_a_clear_error() {
    let src = "from pyxpic.device import PIC16F876A\nfrom pyxpic.periph.timer import TMR0\nCLOCK: Crystal\nFREQUENCY: 4MHz\n\n\ndef main() -> None:\n    TMR0.start(prescaler=256)\n";
    let err = try_build(src).unwrap_err().to_string();
    assert!(err.contains("temporizadores en el PIC16F876A"), "{err}");
}

fn uart_program() -> String {
    "from pyxpic.device import PIC16F876A\nfrom pyxpic.periph.uart import UART\nCLOCK: Crystal\nFREQUENCY: 4MHz\n\n\ndef main() -> None:\n    UART.start(baud=9600)\n    while True:\n        dato: uint8 = UART.read()\n        UART.write(dato)\n".to_string()
}

#[test]
fn the_uart_echoes_on_rc6_and_rc7() {
    let c = try_build(&uart_program()).unwrap();
    let r = c.uart.expect("informe de la UART");
    assert_eq!((r.brg16, r.brgh, r.n), (false, true, 25));
    let mut sim = Sim::new(&c.image);
    sim.fosc_hz = 4_000_000;
    sim.write(0x87, 0);
    sim.write(0x86, 0);
    sim.uart_feed(b'A', 3_000, true);
    sim.uart_feed(b'B', 6_000, true);
    sim.run_until(20_000, |_| false);
    assert!(sim.uart_violations.is_empty(), "{:?}", sim.uart_violations);
    assert_eq!(sim.uart_tx.iter().map(|t| t.0).collect::<Vec<_>>(), b"AB".to_vec());
    assert_eq!(sim.read(0x87) & 0xC0, 0xC0, "TRISC<7:6> en 1");
    assert_eq!(sim.read(0x86), 0, "los TRIS del 628A no se tocan");
    assert_eq!(sim.read(0x99), 25, "SPBRG");
}

#[test]
fn the_uart_pins_cannot_also_be_gpio() {
    let src = uart_program()
        .replace("CLOCK:", "from pyxpic.periph.gpio import RC6\nCLOCK:")
        .replace("    while True:", "    RC6.output()\n    while True:");
    let r = analyze(&src, &pack().target_profile());
    let text = r.diagnostics.render(&src, "t.py");
    assert!(r.program.is_none() && text.contains("PYP2150"), "{text}");
}
