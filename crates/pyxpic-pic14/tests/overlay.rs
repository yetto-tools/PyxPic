//! Solapamiento de locales y temporales (#26): menos RAM con el mismo comportamiento. Diferenciales contra el interprete de la IR,
//! que no solapa nada, incluida una interrupcion en cada instante.

use std::path::PathBuf;

use pyxpic_device::DevicePack;
use pyxpic_frontend::analyze;
use pyxpic_ir::{lower, verify, Machine, Module};
use pyxpic_pic14::codegen::Compiled;
use pyxpic_pic14::overlay;
mod common;

use pyxpic_pic14::sim::Sim;
use pyxpic_pic14::{compile, Options};

fn module(src: &str) -> Module {
    let pack = DevicePack::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887")).unwrap();
    let r = analyze(&format!("from pyxpic.device import PIC16F887\nCLOCK_HZ: Const[uint32] = 4_000_000\n{src}"), &pack.target_profile());
    let p = r.program.unwrap_or_else(|| panic!("frontend:\n{}\n{src}", r.diagnostics.render(src, "t.py")));
    let m = lower(&p);
    verify(&m).unwrap_or_else(|e| panic!("IR invalida: {e:?}"));
    m
}

fn build(m: &Module, overlay: bool) -> Compiled {
    compile(m, &Options { overlay, ..Options::default() }).unwrap_or_else(|e| panic!("codegen: {e}"))
}

fn global(c: &Compiled, s: &Sim, name: &str) -> i128 {
    let g = c.globals.iter().find(|g| g.name == name).unwrap();
    let n = g.ty.bits().max(8) as usize / 8;
    g.ty.wrap((0..n).map(|i| (s.read(g.addr as usize + i) as i128) << (8 * i)).sum())
}

/// Locales que sobreviven a llamadas, llamadas anidadas dentro de argumentos, varios anchos y un bucle.
const PROGRAM: &str = r#"
r1: uint16 = 0
r2: uint16 = 0
r3: uint8 = 0
semilla: uint8 = 7


def doble(x: uint8) -> uint16:
    y: uint16 = uint16(x) + uint16(x)
    return y


def mezcla(a: uint16, b: uint16) -> uint16:
    t: uint16 = a ^ 0x5A5A
    u: uint16 = b + doble(uint8(a))
    return t + u + doble(uint8(b))


def suma(n: uint8) -> uint8:
    total: uint8 = 0
    for i in range(n):
        total += uint8(doble(i))
    return total


def main() -> None:
    global r1, r2, r3
    antes: uint16 = doble(semilla) + 1000
    otro: uint8 = suma(semilla)
    r1 = mezcla(mezcla(antes, doble(otro)), antes)
    r2 = antes + uint16(otro)
    r3 = suma(otro & 7) + otro
"#;

fn run_all(c: &Compiled) -> Sim {
    let mut s = Sim::new(&c.image);
    for addr in (0x20..0x70).chain(0xA0..0xF0) {
        s.write(addr, 0xA5); // la RAM no esta definida tras el reset
    }
    s.run_until(20_000_000, |s| s.halted);
    assert!(s.halted);
    s
}

#[test]
fn the_overlaid_program_uses_less_ram_and_gives_the_reference_result() {
    let m = module(PROGRAM);
    let (with, without) = (build(&m, true), build(&m, false));
    assert!(with.ram_bytes * 2 < without.ram_bytes, "{} frente a {}", with.ram_bytes, without.ram_bytes);
    let mut mach = Machine::new(&m);
    mach.run_main().unwrap();
    for c in [&with, &without] {
        let s = run_all(c);
        for name in ["r1", "r2", "r3"] {
            assert_eq!(global(c, &s, name), mach.global(name).unwrap(), "{name}");
        }
    }
}

#[test]
fn an_interrupt_at_any_instant_does_not_share_bytes_with_main() {
    let isr = r#"
cuenta: uint16 = 0


def triple(x: uint8) -> uint16:
    return uint16(x) + uint16(x) + uint16(x)


@interrupt
def isr() -> None:
    global cuenta
    a: uint16 = triple(11)
    b: uint16 = a + 500
    cuenta = b + a
"#;
    let m = module(&format!("{isr}{PROGRAM}"));
    let c = build(&m, true);
    // en el grafo, todo valor de la interrupcion choca con todo valor del programa principal
    let isr_fns: std::collections::HashSet<usize> = m.functions.iter().enumerate().filter(|(_, f)| f.name == "isr" || f.name == "triple").map(|(i, _)| i).collect();
    let live: Vec<usize> = (0..m.functions.len()).collect();
    let g = overlay::graph(&m, &live, &isr_fns);
    for (a, item) in g.items.iter().enumerate() {
        for (b, other) in g.items.iter().enumerate() {
            if isr_fns.contains(&item.function) != isr_fns.contains(&other.function) {
                assert!(g.conflicts[a].contains(&b));
            }
        }
    }
    let mut mach = Machine::new(&m);
    mach.run_main().unwrap();
    let main = c.functions.iter().find(|(name, _)| name == "main").unwrap().1 as u16;
    let mut clean = Sim::new(&c.image);
    clean.run_until(20_000_000, |s| s.pc == main);
    let start = clean.cycles;
    clean.run_until(20_000_000, |s| s.halted);
    let mut points = 0;
    for point in (start..clean.cycles).step_by(3) {
        let mut s = Sim::new(&c.image);
        s.run_until(point, |_| false);
        common::same_forced_interrupts(&c, &s, &[]);
        s.write(0x0B, 0x80);
        s.interrupt();
        s.run_until(20_000_000, |s| s.halted);
        common::same_forced_interrupts(&c, &s, &[]);
        for name in ["r1", "r2", "r3"] {
            assert_eq!(global(&c, &s, name), mach.global(name).unwrap(), "ciclo {point}: {name}");
        }
        assert_eq!(global(&c, &s, "cuenta"), 566, "ciclo {point}");
        points += 1;
    }
    assert!(points > 200, "{points}");
}

#[test]
fn a_value_needed_after_a_call_conflicts_with_everything_the_callee_uses() {
    let m = module(PROGRAM);
    let live: Vec<usize> = (0..m.functions.len()).collect();
    let g = overlay::graph(&m, &live, &Default::default());
    let function = |name: &str| m.functions.iter().position(|f| f.name == name).unwrap();
    let local = |name: &str, var: &str| {
        let f = function(name);
        let k = m.functions[f].locals.iter().position(|l| l.name == var).unwrap();
        g.items.iter().position(|i| i.function == f && i.place == pyxpic_ir::ir::Place::Local(k as u32)).unwrap()
    };
    // `antes` vive durante las llamadas a mezcla y doble
    for (callee, var) in [("mezcla", "t"), ("mezcla", "u"), ("doble", "y"), ("doble", "x"), ("suma", "total")] {
        assert!(g.conflicts[local("main", "antes")].contains(&local(callee, var)), "antes y {callee}.{var}");
    }
    // `doble` y `suma` no se llaman entre si desde main a la vez: el total de `suma` choca con lo de `doble` porque la llama
    assert!(g.conflicts[local("suma", "total")].contains(&local("doble", "y")));
}
