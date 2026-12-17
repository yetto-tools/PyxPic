//! Datos fuera del banco 0 (#26): diferenciales contra el interprete de la IR con las variables en los bancos 1, 2 y 3 (acceso directo con
//! RP1:RP0 e indirecto con IRP), saltos condicionales sobre otro banco, interrupciones en cada instante y lo que se queda en el banco 0.

use std::path::PathBuf;

use pyxpic_device::DevicePack;
use pyxpic_frontend::analyze;
use pyxpic_ir::{lower, verify, Machine, Module};
use pyxpic_pic14::codegen::Compiled;
mod common;

use pyxpic_pic14::sim::Sim;
use pyxpic_pic14::{compile, CodegenError, Options};

fn build(src: &str) -> (Module, Compiled) {
    build_with(src, &Options::default())
}

fn build_with(src: &str, options: &Options) -> (Module, Compiled) {
    let pack = DevicePack::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887")).unwrap();
    let r = analyze(src, &pack.target_profile());
    let p = r.program.unwrap_or_else(|| panic!("frontend:\n{}\n{src}", r.diagnostics.render(src, "t.py")));
    let m = lower(&p);
    verify(&m).unwrap_or_else(|e| panic!("IR invalida: {e:?}"));
    let c = compile(&m, options).unwrap_or_else(|e| panic!("codegen: {e}\n{src}"));
    (m, c)
}

const HEAD: &str = "from pyxpic.device import PIC16F887\nCLOCK_HZ: Const[uint32] = 4_000_000\n";

/// `n` globales que ocupan los primeros `n` bytes: lo que se declara despues cae en los bancos siguientes.
fn filler(n: usize) -> String {
    (0..n).map(|i| format!("relleno{i}: uint8 = {}\n", i % 251)).collect()
}

/// Los rangos de RAM del PIC16F887 con el banco 0 recortado a 48 bytes (llenos de relleno) y `bank` a continuacion: lo del programa cae ahi.
fn ram_starting_in(bank: usize) -> Options {
    let all = [(0xA0, 0xEF), (0x110, 0x16F), (0x190, 0x1EF)];
    let mut ram = vec![(0x20, 0x4F)];
    ram.extend((0..3).map(|k| all[(bank - 1 + k) % 3]));
    Options { ram, ..Options::default() }
}

fn global(c: &Compiled, s: &Sim, name: &str) -> i128 {
    let g = c.globals.iter().find(|g| g.name == name).unwrap();
    let n = g.ty.bits().max(8) as usize / 8;
    g.ty.wrap((0..n).map(|i| (s.read(g.addr as usize + i) as i128) << (8 * i)).sum())
}

fn array(c: &Compiled, s: &Sim, name: &str) -> Vec<u8> {
    let a = c.arrays.iter().find(|a| a.name == name).unwrap();
    (0..a.len).map(|k| s.read(a.addr as usize + k)).collect()
}

fn assert_same(m: &Module, c: &Compiled, s: &Sim, mach: &Machine, context: &str) {
    for g in m.globals.iter().filter(|g| !g.is_const) {
        assert_eq!(global(c, s, &g.name), mach.global(&g.name).unwrap(), "{context}: global {}", g.name);
    }
    for (i, (n, _)) in m.arrays.iter().enumerate() {
        assert_eq!(array(c, s, n), mach.arrays[i], "{context}: arreglo {n}");
    }
}

/// Aritmetica de 8, 16 y 32 bits, comparaciones con signo, desplazamientos variables, `* // %`, tablas, llamadas y arreglos con indice variable.
const PROGRAM: &str = r#"
TABLA: Rom[uint8] = [3, 1, 4, 1, 5, 9, 2, 6]
buf: uint8[12]
ini: uint8[6] = [9, 0, 8, 0, 7, 6]
a8: uint8 = 200
b8: uint8 = 77
s8: int8 = -5
a16: uint16 = 51234
s16: int16 = -1234
a32: uint32 = 123456789
r8: uint8 = 0
r16: uint16 = 0
q16: uint16 = 0
r32: uint32 = 0
menor: uint8 = 0
mayor: uint8 = 0
iguales: uint8 = 0
n: uint8 = 3


def mezcla(x: uint16, y: uint8) -> uint16:
    z: uint16 = x + uint16(y)
    return z ^ 0x5A5A


def main() -> None:
    global r8, r16, q16, r32, menor, mayor, iguales
    for i in range(12):
        buf[i] = TABLA[i] + a8
    for i in range(6):
        buf[i] += ini[i]
    r8 = a8 + b8 - uint8(s8)
    r8 ^= buf[n] | (a8 & b8)
    r8 = r8 << n
    r16 = mezcla(a16, b8) + a16 * uint16(n)
    q16 = r16 // uint16(b8) + r16 % uint16(a8)
    r16 = r16 >> n
    r32 = a32 * uint32(b8) + uint32(a16)
    r32 -= uint32(q16)
    for i in range(12):
        if int8(buf[i]) < s8:
            menor += 1
        if s16 + int16(buf[i]) > -1200:
            mayor += 1
        if buf[i] == ini[0] or a16 == r16:
            iguales += 1
        if a32 >= r32 and not buf[i] != buf[0]:
            iguales += 10
"#;

#[test]
fn the_same_program_gives_the_reference_result_in_every_bank() {
    for bank in 1..=3 {
        let (m, c) = build_with(&format!("{HEAD}{}{PROGRAM}", filler(48)), &ram_starting_in(bank));
        let a8 = c.globals.iter().find(|g| g.name == "a8").unwrap().addr;
        assert_eq!(usize::from(a8 >> 7), bank, "a8={a8:#x}");
        let mut mach = Machine::new(&m);
        mach.run_main().unwrap();
        let mut s = Sim::new(&c.image);
        // la RAM no esta definida tras el reset: se llena de FF para ver que el arranque la inicializa
        for addr in (0x20..0x70).chain(0xA0..0xF0).chain(0x110..0x170).chain(0x190..0x1F0) {
            s.write(addr, 0xFF);
        }
        s.run_until(50_000_000, |s| s.halted);
        assert!(s.halted, "el programa no termino (banco {bank})");
        assert_same(&m, &c, &s, &mach, &format!("banco {bank}"));
    }
}

#[test]
fn arrays_in_banks_two_and_three_use_irp_and_leave_it_clear() {
    let (_, c) = build(&format!("{HEAD}{}{PROGRAM}", filler(200)));
    assert!(c.arrays.iter().any(|a| a.addr > 0xFF), "{:?}", c.arrays);
    let mut s = Sim::new(&c.image);
    s.run_until(50_000_000, |s| s.halted);
    assert_eq!(s.read(0x03) & 0xE0, 0, "IRP, RP1 y RP0 quedan en 0 (invariante de la ABI)");
}

#[test]
fn an_interrupt_at_any_instant_does_not_disturb_banked_data() {
    let isr = "isr_buf: uint8[6]\nisr_n: uint8 = 0\nisr_k: uint8 = 2\n\n\n@interrupt\ndef isr() -> None:\n    global isr_n\n    isr_n = isr_n + isr_k * 3\n    isr_buf[isr_k] = isr_n\n";
    for n in [80, 200] {
        let (m, c) = build(&format!("{HEAD}{}{isr}{PROGRAM}", filler(n)));
        let mut mach = Machine::new(&m);
        mach.run_main().unwrap();
        let main = c.functions.iter().find(|(name, _)| name == "main").unwrap().1 as u16;
        let mut clean = Sim::new(&c.image);
        clean.run_until(50_000_000, |s| s.pc == main);
        let start = clean.cycles;
        clean.run_until(50_000_000, |s| s.halted);
        for point in (start..clean.cycles).step_by(37) {
            let mut s = Sim::new(&c.image);
            s.run_until(point, |_| false);
            common::same_forced_interrupts(&c, &s, &[]);
            s.write(0x0B, 0x80);
            s.interrupt();
            s.run_until(50_000_000, |s| s.halted);
            common::same_forced_interrupts(&c, &s, &[]);
            assert!(s.halted);
            for g in m.globals.iter().filter(|g| !g.is_const && !g.name.starts_with("isr_")) {
                assert_eq!(global(&c, &s, &g.name), mach.global(&g.name).unwrap(), "relleno {n}, ciclo {point}: {}", g.name);
            }
            assert_eq!(array(&c, &s, "buf"), mach.arrays[m.arrays.iter().position(|a| a.0 == "buf").unwrap()], "relleno {n}, ciclo {point}");
            assert_eq!(global(&c, &s, "isr_n"), 6, "relleno {n}, ciclo {point}: la interrupcion corrio una vez");
            assert_eq!(array(&c, &s, "isr_buf")[2], 6, "relleno {n}, ciclo {point}");
        }
    }
}

#[test]
fn delays_take_the_same_cycles_when_other_data_is_in_another_bank() {
    let program = "from pyxpic.system.time import pause\nmarca: uint8 = 0\n\n\ndef main() -> None:\n    global marca\n    pause(5)\n    marca = 1\n";
    let cycles = |n: usize| {
        let (_, c) = build(&format!("{HEAD}{}{program}", filler(n)));
        let main = c.functions.iter().find(|(name, _)| name == "main").unwrap().1 as u16;
        let mut s = Sim::new(&c.image);
        s.run_until(1_000_000, |s| s.pc == main);
        let start = s.cycles;
        s.run_until(1_000_000, |s| s.halted);
        s.cycles - start
    };
    let (near, far) = (cycles(0), cycles(100));
    // `marca = 1` en otro banco cuesta el cambio de banco (2 ciclos como mucho por bit); la espera, ni uno mas
    assert!(far - near <= 4, "{near} frente a {far}");
}

#[test]
fn what_inline_assembly_names_stays_in_bank_zero() {
    let src = format!("{HEAD}{}usado: uint8 = 5\nlibre: uint8 = 7\n\n\n@asm_function\ndef sube() -> None:\n    \"\"\"\n    INCF usado,F\n    RETURN\n    \"\"\"\n\n\ndef main() -> None:\n    global libre\n    sube()\n    libre += usado\n", filler(120));
    let (_, c) = build(&src);
    let at = |name: &str| c.globals.iter().find(|g| g.name == name).unwrap().addr;
    assert_eq!(at("usado") >> 7, 0, "usado={:#x}", at("usado"));
    assert_ne!(at("libre") >> 7, 0, "libre={:#x}", at("libre"));
    let mut s = Sim::new(&c.image);
    s.run_until(1_000_000, |s| s.halted);
    assert_eq!(global(&c, &s, "libre"), 13);
}

#[test]
fn the_whole_chip_ram_is_available_and_exhaustion_is_reported() {
    let (_, c) = build(&format!("{HEAD}{}def main() -> None:\n    pass\n", filler(352)));
    assert_eq!((c.ram_bytes, c.ram_by_bank), (352, [80, 80, 96, 96]));
    // un arreglo no se parte entre bancos: aunque el total alcance, el bloque mas grande es de 96 bytes
    let pack = DevicePack::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887")).unwrap();
    let src = format!("{HEAD}grande: uint8[120]\n\ndef main() -> None:\n    grande[0] = 1\n");
    let m = lower(&analyze(&src, &pack.target_profile()).program.unwrap());
    let e = compile(&m, &Options::default()).unwrap_err();
    assert_eq!(e, CodegenError::OutOfRam { needed: 120, available: 352, block: 120 });
}
