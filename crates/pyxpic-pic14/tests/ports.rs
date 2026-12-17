//! Puertos completos de `pyxpic.periph.gpio` (`PORTD.output()`, `.input()`, `.read()`, `.write(x)`, `.write(x, mask)`, #53):
//! el mismo programa en el interprete de la IR y en el simulador del nucleo, y los errores del compilador.

use std::path::PathBuf;

use pyxpic_device::DevicePack;
use pyxpic_frontend::{analyze, TargetProfile};
use pyxpic_ir::{lower, verify, Machine, Module};
use pyxpic_pic14::codegen::{Compiled, Options};
use pyxpic_pic14::compile;
mod common;

use pyxpic_pic14::sim::Sim;

fn pack_target(pack: &str) -> TargetProfile {
    DevicePack::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices").join(pack)).unwrap().target_profile()
}

fn build(src: &str, pack: &str) -> (Module, Compiled) {
    let r = analyze(src, &pack_target(pack));
    let p = r.program.unwrap_or_else(|| panic!("frontend:\n{}\n{src}", r.diagnostics.render(src, "t.py")));
    let m = lower(&p);
    verify(&m).unwrap_or_else(|e| panic!("IR invalida: {e:?}\n{}", pyxpic_ir::print(&m)));
    let pack = DevicePack::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices").join(pack)).unwrap();
    let options = if pack.device.name == "PIC16F887" {
        Options::default()
    } else {
        Options {
            device: pack.device.name.clone(),
            program_words: pack.memory.program.words,
            config: pack.config.build_words(),
            registers: pack.registers.clone(),
            analog_pins: Default::default(),
            ..Options::default()
        }
    };
    let c = compile(&m, &options).unwrap_or_else(|e| panic!("codegen: {e}\n{src}"));
    (m, c)
}

fn errors(src: &str) -> String {
    let r = analyze(src, &pack_target("pic16f887"));
    assert!(r.program.is_none(), "debia rechazarse:\n{src}");
    r.diagnostics.render(src, "t.py")
}

/// Ejecuta en la IR y en el simulador (con `inputs` escritos en los puertos al entrar a main) y compara registros y globales.
fn differential(src: &str, inputs: &[(u16, u8)]) -> (Machine<'static>, Sim, Compiled) {
    let (m, c) = build(src, "pic16f887");
    let m: &'static Module = Box::leak(Box::new(m));
    let mut mach = Machine::new(m);
    let mut s = Sim::new(&c.image);
    let main = c.functions.iter().find(|(n, _)| n == "main").unwrap().1;
    for _ in 0..1000 {
        if s.pc as u32 == main {
            break;
        }
        s.step();
    }
    for &(addr, v) in inputs {
        s.write(addr as usize, v);
        mach.regs.insert(addr, v);
    }
    mach.run_main().unwrap();
    s.run_until(2_000_000, |s| s.halted);
    assert!(s.halted, "el programa no termino");
    common::same_on_new_engine_with(&c.image, &s, Some(main), inputs);
    for g in c.globals.iter().filter(|g| !g.is_const) {
        let n = g.ty.bits() as usize / 8;
        let v: i128 = (0..n).map(|i| (s.read(g.addr as usize + i) as i128) << (8 * i)).sum();
        assert_eq!(g.ty.wrap(v), mach.global(&g.name).unwrap(), "global {}\n{src}", g.name);
    }
    for (&addr, &v) in &mach.regs {
        assert_eq!(s.read(addr as usize), v, "registro {addr:#05x}\n{src}");
    }
    (mach, s, c)
}

const HEAD: &str = "from pyxpic.device import PIC16F887\nfrom pyxpic.periph.gpio import PORTD, PORTB\n";

#[test]
fn a_port_is_configured_written_read_and_masked_like_the_oracle() {
    // PORTB lee 0x55 (entrada externa emulada); PORTD termina con lo que se leyo
    let src = format!(
        "{HEAD}a: u8 = 0\nb: u8 = 0\n\ndef main() -> None:\n    global a, b\n    PORTD.output()\n    PORTB.input()\n    PORTD.write(0xA5)\n    a = PORTD.read()\n    PORTD.write(0x0F, 0x3C)\n    b = PORTD.read()\n    PORTD.write(PORTB.read())\n"
    );
    let (mach, s, _) = differential(&src, &[(0x06, 0x55)]);
    assert_eq!(mach.global("a").unwrap(), 0xA5);
    // (0xA5 & ~0x3C) | (0x0F & 0x3C) = 0x81 | 0x0C
    assert_eq!(mach.global("b").unwrap(), 0x8D);
    assert_eq!(s.read(0x08), 0x55, "PORTD");
    assert_eq!(s.read(0x88), 0x00, "TRISD: todo el puerto es salida");
    assert_eq!(s.read(0x86), 0xFF, "TRISB: todo el puerto es entrada");
}

#[test]
fn port_input_and_output_make_every_analog_pin_of_the_port_digital() {
    // PORTB: seis pines analogicos (AN12, AN10, AN8, AN9, AN11, AN13 -> ANSELH 0x3F); tras configurar el puerto, todos digitales
    let (_, c) = build(&format!("{HEAD}def main() -> None:\n    PORTB.input()\n"), "pic16f887");
    let mut s = Sim::new(&c.image);
    s.write(0x189, 0x3F);
    s.run_until(100_000, |s| s.halted);
    assert!(s.halted);
    common::same_on_new_engine(&c.image, &s);
    assert_eq!(s.read(0x189), 0x00, "ANSELH");
    assert_eq!(s.read(0x86), 0xFF, "TRISB");
    // y el codigo del programa vuelve al banco 0
    assert_eq!(s.read(0x03) & 0x60, 0, "STATUS.RP1:RP0");
}

#[test]
fn a_full_mask_is_a_plain_write_and_a_port_can_share_pins_with_single_pin_calls() {
    let src = "from pyxpic.device import PIC16F887\nfrom pyxpic.periph.gpio import PORTD, RD0\n\ndef main() -> None:\n    PORTD.output()\n    PORTD.write(0xF0, 0xFF)\n    RD0.on()\n";
    // el interprete lleva los pines aparte de los registros: aqui solo se mira el simulador
    let (_, c) = build(src, "pic16f887");
    let mut s = Sim::new(&c.image);
    s.run_until(100_000, |s| s.halted);
    assert!(s.halted);
    common::same_on_new_engine(&c.image, &s);
    assert_eq!(s.read(0x08), 0xF1, "PORTD: 0xF0 del puerto y RD0 encendido");
    // 0xFF de mascara no lee el puerto: una sola escritura (MOVWF PORTD)
    let (_, c) = build("from pyxpic.device import PIC16F887\nfrom pyxpic.periph.gpio import PORTD\n\ndef main() -> None:\n    PORTD.output()\n    PORTD.write(0xF0, 0xFF)\n", "pic16f887");
    assert!(c.listing.contains("MOVLW 0xf0") && c.listing.contains("MOVWF 0x08") && !c.listing.contains("ANDLW"), "{}", c.listing);
}

#[test]
fn write_and_read_are_one_instruction_each() {
    // PORTD.write(x) = MOVWF PORTD; PORTD.read() = MOVF PORTD,W (mas guardar el valor): sin banco, sin mascara
    let (_, c) = build(&format!("{HEAD}v: u8 = 0\n\ndef main() -> None:\n    global v\n    PORTD.output()\n    PORTD.write(0x3C)\n    v = PORTD.read()\n"), "pic16f887");
    assert!(c.listing.contains("MOVLW 0x3c\n") || c.listing.contains("MOVLW 0x3c"), "{}", c.listing);
    assert!(c.listing.contains("MOVWF 0x08") && c.listing.contains("MOVF 0x08,W"), "{}", c.listing);
}

#[test]
fn the_port_works_on_the_pic16f876a_which_has_no_ansel() {
    // PIC16F876A: sin ANSEL; los pines analogicos se pasan a digital con ADCON1 (PORTA tiene AN0-AN4)
    let src = "from pyxpic.device import PIC16F876A\nfrom pyxpic.periph.gpio import PORTA\n\ndef main() -> None:\n    PORTA.output()\n    PORTA.write(0x0A)\n";
    let (_, c) = build(src, "pic16f876a");
    let mut s = Sim::new(&c.image);
    s.run_until(100_000, |s| s.halted);
    assert!(s.halted);
    common::same_on_new_engine(&c.image, &s);
    assert_eq!(s.read(0x05), 0x0A, "PORTA");
    // PORTA del 876A solo tiene RA0-RA5: output() configura esos seis pines y no toca los bits 6 y 7, que no existen
    assert_eq!(s.read(0x85) & 0x3F, 0x00, "TRISA de RA0-RA5");
    assert_eq!(s.read(0x85) & 0xC0, 0xC0, "TRISA bits 6 y 7: sin tocar");
}

#[test]
fn port_errors_are_the_pin_errors() {
    // un puerto que el dispositivo no tiene lista los que si
    let e = errors("from pyxpic.device import PIC16F887\nfrom pyxpic.periph.gpio import PORTZ\n\ndef main() -> None:\n    pass\n");
    assert!(e.contains("PYP2074") && e.contains("PORTD"), "{e}");
    // PORTE tiene un pin solo de entrada (RE3): output() de todo el puerto no tiene sentido
    let e = errors("from pyxpic.device import PIC16F887\nfrom pyxpic.periph.gpio import PORTE\n\ndef main() -> None:\n    PORTE.output()\n");
    assert!(e.contains("PYP2075") && e.contains("RE3"), "{e}");
    // escribir sin configurar como salida, o leer sin configurar
    let e = errors(&format!("{HEAD}def main() -> None:\n    PORTD.write(1)\n"));
    assert!(e.contains("PYP2079") && e.contains("PORTD.output()"), "{e}");
    let e = errors(&format!("{HEAD}def main() -> None:\n    PORTD.input()\n    PORTD.write(1)\n"));
    assert!(e.contains("PYP2079") && e.contains("solo se configura como entrada"), "{e}");
    let e = errors(&format!("{HEAD}x: u8 = 0\n\ndef main() -> None:\n    global x\n    x = PORTD.read()\n"));
    assert!(e.contains("PYP2081"), "{e}");
    // la mascara es una constante de ocho bits; metodos y argumentos incorrectos; el puerto no es un valor
    let e = errors(&format!("{HEAD}m: u8 = 3\n\ndef main() -> None:\n    PORTD.output()\n    PORTD.write(1, m)\n"));
    assert!(e.contains("PYP2083"), "{e}");
    let e = errors(&format!("{HEAD}def main() -> None:\n    PORTD.output()\n    PORTD.write(1, 0x1FF)\n"));
    assert!(e.contains("mascara") || e.contains("PYP2"), "{e}");
    let e = errors(&format!("{HEAD}def main() -> None:\n    PORTD.on()\n"));
    assert!(e.contains("PYP2080") && e.contains("output, input, read, write"), "{e}");
    let e = errors(&format!("{HEAD}def main() -> None:\n    PORTD.output()\n    PORTD.write()\n"));
    assert!(e.contains("PYP2055"), "{e}");
}

#[test]
fn the_same_name_cannot_be_a_port_and_a_register() {
    let e = errors(
        "from pyxpic.device import PIC16F887
from pyxpic.regs import PORTD
from pyxpic.periph.gpio import PORTD

def main() -> None:
    PORTD.write(1)
",
    );
    assert!(e.contains("PYP2009") && e.contains("pyxpic.regs"), "{e}");
    let e = errors(
        "from pyxpic.device import PIC16F887
from pyxpic.periph.gpio import PORTD
from pyxpic.regs import PORTD

def main() -> None:
    PORTD.output()
",
    );
    assert!(e.contains("PYP2009") && e.contains("pyxpic.periph.gpio"), "{e}");
}
