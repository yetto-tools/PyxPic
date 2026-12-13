//! Pruebas diferenciales del generador: el mismo programa en el intérprete de la IR (sin optimizar) y, compilado, en el simulador PIC18;
//! los globales y arreglos finales tienen que coincidir.

use std::collections::BTreeMap;

use pyxpic_frontend::{analyze, analyze_in, Language, TargetProfile};
use pyxpic_ir::{lower, lower_unoptimized, verify, Machine, Module};
use pyxpic_pic18::sim::{sfr, Sim};
use pyxpic_pic18::{compile, CodegenError, Compiled, Options};

/// Los registros del PIC18F2550 que usa el generador (DS39632E, tabla 5-2).
fn options(fcy: u32) -> Options {
    let regs = [("PORTA", 0xF80), ("PORTB", 0xF81), ("LATA", 0xF89), ("LATB", 0xF8A), ("TRISA", 0xF92), ("TRISB", 0xF93), ("ADCON1", 0xFC1), ("STATUS", 0xFD8)];
    let registers: Vec<String> = regs
        .iter()
        .map(|(n, a)| {
            let bits = if *n == "ADCON1" { r#""PCFG0","PCFG1","PCFG2","PCFG3",null,null,null,null"# } else { "null,null,null,null,null,null,null,null" };
            format!(r#"{{"name":"{n}","addresses":["{a:#x}"],"bits":[{bits}],"por":"","page":1}}"#)
        })
        .collect();
    let json = format!(r#"{{"schema_version":1,"source":"prueba","unimplemented":[],"registers":[{}]}}"#, registers.join(","));
    Options { device: "PIC18F2550".into(), program_words: 16384, ram_bytes: 2048, registers: serde_json::from_str(&json).unwrap(), fcy: Some(fcy), osccon: None }
}

fn module(src: &str, optimize: bool) -> Module {
    let r = analyze(src, &TargetProfile::generic());
    let p = r.program.unwrap_or_else(|| panic!("frontend:\n{}\n{src}", r.diagnostics.render(src, "t.py")));
    let m = if optimize { lower(&p) } else { lower_unoptimized(&p) };
    verify(&m).unwrap_or_else(|e| panic!("IR inválida: {e:?}"));
    m
}

fn run(c: &Compiled, src: &str) -> Sim {
    let mut s = Sim::new(&c.program);
    while s.stopped.is_none() && s.cycles < 20_000_000 {
        s.step();
    }
    assert_eq!(s.stopped.as_deref(), Some("SLEEP"), "en {:#06x}:\n{src}", s.pc * 2);
    s
}

/// Compila (optimizado y sin optimizar) y exige que PIC18 e IR den los mismos globales y arreglos.
fn same(src: &str) {
    let raw = module(src, false);
    let mut machine = Machine::new(&raw);
    machine.run_main().unwrap();
    let want: BTreeMap<&str, i128> = raw.globals.iter().filter(|g| !g.is_const).map(|g| (g.name.as_str(), machine.global(&g.name).unwrap())).collect();
    for optimize in [false, true] {
        let m = module(src, optimize);
        let c = compile(&m, &options(5_000_000)).unwrap_or_else(|e| panic!("codegen: {e}\n{src}"));
        let s = run(&c, src);
        for (name, addr, ty) in &c.globals {
            let Some(&want) = want.get(name.as_str()) else { continue };
            let got = (0..ty.bits().div_ceil(8).max(1)).fold(0i128, |v, i| v | (s.read(addr + i as u16) as i128) << (8 * i));
            assert_eq!(ty.wrap(got), want, "{name} (optimizado: {optimize}) en:\n{src}");
        }
    }
}

const TYPES: [&str; 6] = ["u8", "i8", "u16", "i16", "u32", "i32"];

fn range_of(ty: &str) -> (i128, i128) {
    let bits: u32 = ty[1..].parse().unwrap();
    if ty.starts_with('u') {
        (0, (1 << bits) - 1)
    } else {
        (-(1 << (bits - 1)), (1 << (bits - 1)) - 1)
    }
}

/// Bordes del tipo y algunos valores pseudoaleatorios, en parejas.
fn operands(ty: &str, seed: &mut u64) -> Vec<(i128, i128)> {
    let (lo, hi) = range_of(ty);
    let mut edge = vec![lo, lo + 1, hi, hi - 1, 0, 1, 2, 255, 256, 257, -1, -255, hi / 2 + 1];
    edge.retain(|v| (lo..=hi).contains(v));
    edge.sort_unstable();
    edge.dedup();
    let mut out: Vec<(i128, i128)> = edge.iter().flat_map(|&a| edge.iter().map(move |&b| (a, b))).collect();
    for _ in 0..40 {
        let mut next = || {
            *seed ^= *seed << 13;
            *seed ^= *seed >> 7;
            *seed ^= *seed << 17;
            lo + (*seed as i128 & i64::MAX as i128) % (hi - lo + 1)
        };
        out.push((next(), next()));
    }
    out
}

/// Cada operador con variables, con la constante a la derecha y a la izquierda, sobre todas las parejas.
fn binary(ops: &[&str]) {
    let mut seed = 0x9E3779B97F4A7C15;
    for ty in TYPES {
        for op in ops {
            for (a, b) in operands(ty, &mut seed) {
                same(&format!(
                    "a: {ty} = {a}\nb: {ty} = {b}\nr: {ty} = 0\nk: {ty} = 0\nj: {ty} = 0\n\
                     def main() -> None:\n    global r, k, j\n    r = a {op} b\n    k = a {op} {b}\n    j = {a} {op} b\n"
                ));
            }
        }
    }
}

#[test]
fn add_sub_and_logic() {
    binary(&["+", "-", "&", "|", "^"]);
}

#[test]
fn multiply() {
    binary(&["*"]);
}

#[test]
fn divide_and_modulo_including_by_zero() {
    let mut seed = 0xD1B54A32D192ED03;
    for ty in TYPES {
        for op in ["//", "%"] {
            for (a, b) in operands(ty, &mut seed) {
                same(&format!("a: {ty} = {a}\nb: {ty} = {b}\nr: {ty} = 0\ndef main() -> None:\n    global r\n    r = a {op} b\n"));
            }
        }
    }
}

#[test]
fn comparisons() {
    let mut seed = 0xA0761D6478BD642F;
    for ty in TYPES {
        for op in ["==", "!=", "<", "<=", ">", ">="] {
            for (a, b) in operands(ty, &mut seed) {
                same(&format!(
                    "a: {ty} = {a}\nb: {ty} = {b}\nq: bool = False\nk: bool = False\nn: u8 = 0\n\
                     def main() -> None:\n    global q, k, n\n    q = a {op} b\n    k = a {op} {b}\n    if a {op} b:\n        n = 1\n    else:\n        n = 2\n"
                ));
            }
        }
    }
}

#[test]
fn shifts_and_unary_and_casts() {
    let mut seed = 0x2545F4914F6CDD1D;
    for ty in TYPES {
        let (lo, _) = range_of(ty);
        for (a, _) in operands(ty, &mut seed).into_iter().step_by(5) {
            for n in [0, 1, 7, 8, 9, 15, 16, 31, 32, 200] {
                same(&format!("a: {ty} = {a}\nn: u8 = {n}\nl: {ty} = 0\nr: {ty} = 0\ndef main() -> None:\n    global l, r\n    l = a << n\n    r = a >> n\n"));
            }
            for n in [1, 3, 7, 8, 13, 31].into_iter().filter(|&n| n < ty[1..].parse::<u32>().unwrap()) {
                same(&format!("a: {ty} = {a}\nl: {ty} = 0\nr: {ty} = 0\ndef main() -> None:\n    global l, r\n    l = a << {n}\n    r = a >> {n}\n"));
            }
            let neg = if lo < 0 { "    m = -a\n" } else { "" };
            same(&format!("a: {ty} = {a}\ni: {ty} = 0\nm: {ty} = 0\ndef main() -> None:\n    global i, m\n    i = ~a\n{neg}    m = m\n"));
            for to in TYPES {
                same(&format!("a: {ty} = {a}\nr: {to} = 0\ndef main() -> None:\n    global r\n    r = {to}(a)\n"));
            }
        }
    }
}

#[test]
fn loops_calls_arrays_and_tables() {
    // los arreglos llegan a 255 elementos; con los tres, los datos pasan del banco 0 y del 1
    same(
        "SQUARES: Rom[uint8] = [0, 1, 4, 9, 16, 25]\n\
         a0: uint8[255]\n\
         a1: uint8[255]\n\
         a2: uint8[255]\n\
         total: u16 = 0\n\
         fib: u16 = 0\n\
         t: u8 = 0\n\
         over: u8 = 0\n\
         last: u8 = 0\n\
         at: u8 = 254\n\
         def sum3(a: u16, b: u16, c: u8) -> u16:\n    return a + b + u16(c)\n\
         def twice(x: u16) -> u16:\n    return sum3(x, x, 0)\n\
         def main() -> None:\n    global total, fib, t, over, last\n    \
         for i in range(255):\n        a2[i] = i\n        a1[i] = a2[i]\n    \
         for i in range(255):\n        total += u16(a1[i])\n    \
         a: u16 = 0\n    b: u16 = 1\n    n: u8 = 0\n    \
         while n < 20:\n        c: u16 = a + b\n        a = b\n        b = c\n        n += 1\n    \
         fib = twice(a)\n    \
         for i in range(6):\n        t += SQUARES[i]\n    \
         j: u8 = 200\n    over = SQUARES[j]\n    \
         a0[at] = 7\n    a0[j] = 9\n    last = a2[at] + a0[at] + a0[200]\n",
    );
}

#[test]
fn what_is_not_supported_says_so() {
    let m = module("@interrupt\ndef isr() -> None:\n    pass\ndef main() -> None:\n    pass\n", true);
    assert!(matches!(compile(&m, &options(5_000_000)), Err(CodegenError::Unsupported(_))));
}

/// Las esperas duran lo pedido: constantes de distinto tamaño (ningún contador, uno, dos y tres) y cantidad variable.
#[test]
fn delays_last_what_they_ask() {
    let cycles = |body: &str| {
        let src = format!("from pyxpic.system.time import delay_us, pause\nCLOCK: Crystal\nFREQUENCY: 20MHz\nn: u16 = 7\ndef main() -> None:\n{body}");
        let c = compile(&module(&src, false), &options(5_000_000)).unwrap();
        run(&c, &src).cycles as i64
    };
    let base = cycles("    delay_us(0)\n");
    for us in [1, 3, 5, 100, 1_000, 30_000, 200_000] {
        assert_eq!(cycles(&format!("    delay_us({us})\n")) - base, 5 * us, "{us} us");
    }
    // cantidad variable: n * 5000 ciclos, más la carga de la cantidad y la entrada al bucle
    let variable = cycles("    pause(n)\n") - base;
    assert!((variable - 7 * 5_000).abs() <= 12, "{variable}");
}

/// La primera meta del plan: los ejemplos en Python y BASIC parpadean como el de C.
#[test]
fn the_blink_examples_toggle_rb0_and_ra5_every_500_ms() {
    let python = include_str!("../../../examples/python/pic18f2550/main.py");
    let basic = include_str!("../../../examples/basic/pic18f2550/blink/main.bas");
    for (file, lang, src) in [("main.py", Language::Python, python), ("main.bas", Language::Basic, basic)] {
        let r = analyze_in(lang, src, &TargetProfile::generic());
        let p = r.program.unwrap_or_else(|| panic!("{file}:\n{}", r.diagnostics.render(src, file)));
        let mut m = lower(&p);
        // el perfil genérico no sabe qué pines son analógicos; con el pack del 18F2550, RA5 es AN4
        m.pins.iter_mut().filter(|p| p.name == "RA5").for_each(|p| p.analog = Some(4));
        let c = compile(&m, &options(5_000_000)).unwrap();
        let mut s = Sim::new(&c.program);
        let mut edges = Vec::new();
        let mut last = false;
        while edges.len() < 3 && s.cycles < 10_000_000 {
            s.step();
            let level = s.read(sfr::LATB) & 1 != 0;
            if level != last {
                edges.push(s.cycles);
                last = level;
                s.step();
                assert_eq!(s.read(sfr::LATA) & 0x20 != 0, level, "RA5 no sigue a RB0");
            }
        }
        assert_eq!(s.read(0xF93) & 1, 0);
        assert_eq!(s.read(0xFC1) & 0x0F, 0x0F, "RA5 es AN4: los pines quedan digitales");
        let half = edges[2] - edges[1];
        assert!((half as i64 - 2_500_000).abs() < 20, "{file}: {half} ciclos");
    }
}

/// Con muchas globales delante, las variables quedan fuera del Access Bank y en varios bancos: cada acceso necesita el `BSR` correcto.
#[test]
fn variables_outside_the_access_bank() {
    let filler: String = (0..200).map(|i| format!("z{i}: u32 = {i}\n")).collect();
    for ty in ["u8", "i16", "u32", "i32"] {
        let (lo, hi) = range_of(ty);
        for (a, b) in [(hi, 3), (lo, hi), (hi / 3, 7), (1, 0)] {
            same(&format!(
                "a: {ty} = {a}\nb: {ty} = {b}\n{filler}s: {ty} = 0\np: {ty} = 0\nq: {ty} = 0\nm: {ty} = 0\nh: {ty} = 0\nc: bool = False\nn: u8 = 0\nc8: u8 = 3\n\
                 def pick(x: {ty}, y: {ty}) -> {ty}:\n    if x < y:\n        return y - x\n    return x - y\n\
                 def main() -> None:\n    global s, p, q, m, h, c, n\n    s = a + b\n    p = a * b\n    q = a // b\n    m = pick(a, b) % b\n    \
                 h = a >> c8\n    h = h << c8\n    c = a >= b\n    if a != b:\n        n = 5\n"
            ));
        }
    }
}

#[test]
fn shift_counts_that_alias_the_destination_or_are_wide() {
    for v in [0, 1, 3, 7, 8, 200] {
        same(&format!("a: u8 = 0x5A\nx: u8 = {v}\ndef main() -> None:\n    global x\n    x = a << x\n"));
        same(&format!("a: u8 = 0x5A\nx: u8 = {v}\ndef main() -> None:\n    global x\n    x = a >> x\n"));
    }
    for n in [0, 1, 31, 32, 255, 256, 257, 65535] {
        same(&format!("a: i32 = -12345678\nn: u16 = {n}\nl: i32 = 0\nr: i32 = 0\ndef main() -> None:\n    global l, r\n    l = a << n\n    r = a >> n\n"));
    }
}

#[test]
fn bit_intrinsics_and_bool_casts() {
    for v in [0u32, 1, 0x80, 0xA5, 0xFF] {
        same(&format!(
            "from pyxpic.bits import bit_set, bit_clear, bit_test, swap, rol_c, ror_c, carry, set_carry, clear_carry\n\
             a: u8 = {v}\nw: u16 = {v}\ns: u8 = 0\nl: u8 = 0\nr: u8 = 0\nt: bool = False\nc: bool = False\nb: bool = False\n\
             def main() -> None:\n    global a, w, s, l, r, t, c, b\n    s = swap(a)\n    set_carry()\n    l = rol_c(a)\n    c = carry()\n    clear_carry()\n    r = ror_c(a)\n    \
             bit_set(w, 9)\n    bit_clear(w, 0)\n    t = bit_test(w, 9)\n    bit_set(a, 6)\n    b = a != 0\n"
        ));
    }
}

#[test]
fn chips_with_the_registers_above_4_kb_are_rejected() {
    let classic = options(1).registers;
    assert!(pyxpic_pic18::is_supported("pic18", &classic));
    assert!(!pyxpic_pic18::is_supported("pic14", &classic));
    let mut high = classic.clone();
    high.registers.iter_mut().filter(|r| r.name == "STATUS").for_each(|r| r.addresses[0].0 = 0x3FD8);
    assert!(!pyxpic_pic18::is_supported("pic18", &high));
}

#[test]
fn pins_and_ports() {
    let src = "from pyxpic.device import PIC16F887\nfrom pyxpic.periph.gpio import RA5, RB0, RB1\n\
               on: u8 = 1\noff: u8 = 0\nseen: u8 = 0\n\
               def main() -> None:\n    global seen\n    RA5.output()\n    RB0.output()\n    RB1.output()\n    RB0.value(on)\n    RB1.on()\n    RB1.value(off)\n    RA5.on()\n    seen = RB0.value()\n";
    let mut m = module(src, true);
    m.device = None; // el perfil genérico es el de un PIC16: solo se usa para que acepte los pines
                     // el perfil genérico no tiene `PORTB`: el `PORTB.input()` del final se añade a la IR
    let port_b = (0..m.pins.len()).filter(|&i| m.pins[i].port == 'B').collect();
    let main = m.functions.iter_mut().find(|f| f.name == "main").unwrap();
    main.blocks.last_mut().unwrap().insts.push(pyxpic_ir::ir::Inst::PortCfg { pins: port_b, output: false });
    let c = compile(&m, &options(5_000_000)).unwrap();
    let s = run(&c, src);
    assert_eq!((s.read(0xF93) & 0x03, s.read(sfr::LATB), s.read(sfr::LATA), s.read(sfr::TRISA) & 0x20), (0x03, 1, 0x20, 0));
    let seen = c.globals.iter().find(|g| g.0 == "seen").unwrap().1;
    assert_eq!(s.read(seen), 1);
}

/// Cada operación sobre un registro, con la IR escrita a mano: el perfil genérico no tiene los registros de un PIC18.
#[test]
fn register_operations() {
    use pyxpic_frontend::{RegCall, RegOp};
    use pyxpic_ir::ir::{Inst, Operand, Place, Type};
    const LATB: u16 = 0xF8A;
    let src = "a: u8 = 0\nb: u8 = 0\nset: u8 = 0\nclear: u8 = 0\nv: u8 = 0x5A\ndef main() -> None:\n    pass\n";
    let mut m = module(src, false);
    let reg = |op, bit, dst: Option<u32>, arg| Inst::Reg { call: RegCall { reg: "LATB".into(), addr: LATB, bit, op }, dst: dst.map(Place::Global), arg };
    let main = m.functions.iter_mut().find(|f| f.name == "main").unwrap();
    main.blocks[0].insts = vec![
        reg(RegOp::Write, None, None, Some(Operand::Place(Place::Global(4)))),
        reg(RegOp::Read, None, Some(0), None),
        reg(RegOp::Set, Some(0), None, None),
        reg(RegOp::Clear, Some(1), None, None),
        reg(RegOp::Toggle, Some(7), None, None),
        reg(RegOp::Value, Some(0), Some(2), None),
        reg(RegOp::Value, Some(1), Some(3), None),
        reg(RegOp::Read, None, Some(1), None),
        reg(RegOp::Write, None, None, Some(Operand::Const { value: 3, ty: Type::Int { bits: 8, signed: false } })),
    ];
    let c = compile(&m, &options(1)).unwrap();
    let s = run(&c, src);
    let got: Vec<u8> = c.globals.iter().take(4).map(|g| s.read(g.1)).collect();
    assert_eq!((got, s.read(LATB)), (vec![0x5A, 0xD9, 1, 0], 3));
}
