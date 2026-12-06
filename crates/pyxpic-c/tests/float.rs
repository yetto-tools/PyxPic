//! La biblioteca de punto flotante por software (`lib/float.c`), comparada bit a bit con el `f32` del anfitrion: se compila con el propio
//! PyxPic y se ejecuta en el interprete de referencia de la IR.

use std::path::PathBuf;

use pyxpic_c::{compile_object, Options};
use pyxpic_device::DevicePack;
use pyxpic_ir::object::link;
use pyxpic_ir::Machine;

fn module() -> pyxpic_ir::ir::Module {
    let p = DevicePack::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887")).unwrap();
    let options =
        Options { device: Some(p.device.name.clone()), device_headers: p.c_headers.clone(), eeprom_bytes: p.memory.eeprom.bytes, program_words: p.memory.program.words, ..Options::default() };
    let object = compile_object("float.c", include_str!("../lib/float.c"), &options).expect("float.c compila");
    let mut m = link(&[object]).expect("enlaza");
    pyxpic_ir::indirect::resolve(&mut m).unwrap();
    pyxpic_ir::opt::optimize(&mut m);
    pyxpic_ir::verify(&m).expect("IR valida");
    m
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
    /// Un float normal con exponente entre 2^-30 y 2^30 (sin desbordes ni subnormales al operar).
    fn float(&mut self) -> f32 {
        let exp = 97 + self.next() % 60;
        f32::from_bits(((self.next() & 1) << 31) | (exp << 23) | (self.next() & 0x7FFFFF))
    }
}

fn call(machine: &mut Machine, name: &str, args: &[u32]) -> u32 {
    let args: Vec<i128> = args.iter().map(|&a| i128::from(a)).collect();
    machine.call(name, &args).unwrap_or_else(|e| panic!("{name}: {e:?}")).expect("devuelve un valor") as u32
}

/// El resultado esperado cuenta si es un normal; un subnormal o un desborde no se comparan (la biblioteca los lleva a cero o a infinito).
fn comparable(x: f32) -> bool {
    x.is_normal() || x == 0.0
}

#[test]
fn arithmetic_matches_f32_bit_for_bit() {
    let m = module();
    let mut machine = Machine::new(&m).with_step_limit(u64::MAX);
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut compared = 0;
    for _ in 0..1500 {
        let (a, b) = (rng.float(), rng.float());
        for (name, want) in [("__fadd", a + b), ("__fsub", a - b), ("__fmul", a * b), ("__fdiv", a / b)] {
            if !comparable(want) {
                continue;
            }
            let got = call(&mut machine, name, &[a.to_bits(), b.to_bits()]);
            assert_eq!(got, want.to_bits(), "{name}({a:e}, {b:e}): {:e} y debia ser {want:e}", f32::from_bits(got));
            compared += 1;
        }
    }
    assert!(compared > 5000, "solo se compararon {compared} operaciones");
    // cercanos (cancelacion) y casos especiales
    for _ in 0..500 {
        let a = rng.float();
        let b = f32::from_bits(a.to_bits() ^ (rng.next() & 0xFF));
        let (sum, diff) = (a + (-b), a - b);
        for (name, want, x, y) in [("__fadd", sum, a, -b), ("__fsub", diff, a, b)] {
            if comparable(want) {
                assert_eq!(call(&mut machine, name, &[x.to_bits(), y.to_bits()]), want.to_bits(), "{name}({x:e}, {y:e})");
            }
        }
    }
    let one = 1.0f32.to_bits();
    assert_eq!(call(&mut machine, "__fadd", &[0, 0]), 0);
    assert_eq!(call(&mut machine, "__fmul", &[0, one]), 0);
    assert_eq!(call(&mut machine, "__fdiv", &[one, 0]), f32::INFINITY.to_bits());
    assert!(f32::from_bits(call(&mut machine, "__fdiv", &[0, 0])).is_nan());
    assert!(f32::from_bits(call(&mut machine, "__fadd", &[f32::INFINITY.to_bits(), f32::NEG_INFINITY.to_bits()])).is_nan());
    assert_eq!(call(&mut machine, "__fmul", &[f32::INFINITY.to_bits(), (-2.0f32).to_bits()]), f32::NEG_INFINITY.to_bits());
}

#[test]
fn conversions_and_comparisons_match_f32() {
    let m = module();
    let mut machine = Machine::new(&m).with_step_limit(u64::MAX);
    let mut rng = Rng(0x1234_5678_9ABC_DEF1);
    for _ in 0..800 {
        let v = rng.next() as i32 >> (rng.next() % 31);
        assert_eq!(call(&mut machine, "__itof", &[v as u32]), (v as f32).to_bits(), "itof({v})");
        let u = rng.next() >> (rng.next() % 31);
        assert_eq!(call(&mut machine, "__utof", &[u]), (u as f32).to_bits(), "utof({u})");
        let f = rng.float();
        if f.abs() < 2.0e9 {
            assert_eq!(call(&mut machine, "__ftoi", &[f.to_bits()]) as i32, f as i32, "ftoi({f:e})");
            assert_eq!(call(&mut machine, "__ftou", &[f.to_bits()]), f as u32, "ftou({f:e})");
        }
        let g = if rng.next().is_multiple_of(4) { f } else { rng.float() };
        let (eq, ne, lt, le) = (
            call(&mut machine, "__feq", &[f.to_bits(), g.to_bits()]),
            call(&mut machine, "__fne", &[f.to_bits(), g.to_bits()]),
            call(&mut machine, "__flt", &[f.to_bits(), g.to_bits()]),
            call(&mut machine, "__fle", &[f.to_bits(), g.to_bits()]),
        );
        assert_eq!((eq != 0, ne != 0, lt != 0, le != 0), (f == g, f != g, f < g, f <= g), "{f:e} ? {g:e}");
    }
    let nan = f32::NAN.to_bits();
    assert_eq!(call(&mut machine, "__feq", &[nan, nan]), 0);
    assert_eq!(call(&mut machine, "__fne", &[nan, nan]), 1);
    assert_eq!(call(&mut machine, "__flt", &[nan, 0]), 0);
    assert_eq!(call(&mut machine, "__feq", &[0, 0x8000_0000]), 1);
    assert_eq!(call(&mut machine, "__ftoi", &[(1.0e20f32).to_bits()]) as i32, i32::MAX);
}

fn options() -> Options {
    let p = DevicePack::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887")).unwrap();
    Options { device: Some(p.device.name.clone()), device_headers: p.c_headers.clone(), eeprom_bytes: p.memory.eeprom.bytes, program_words: p.memory.program.words, ..Options::default() }
}

/// Un programa en C con `float` se compila, se enlaza con la biblioteca y se ejecuta en el interprete de referencia (sin el limite de la
/// memoria de programa); los resultados quedan en variables globales.
const PROGRAM: &str = r#"
float a = 1.5f, b, g = 1.25f;
unsigned char c = 200;
struct S { float v; unsigned char n; } s = { 2.5, 3 };
int r0, r1, r2, r3, r4, r5, r6, r7, r8, r9, r12, r13;
long r10;
unsigned u0;
float avg(float x, float y) { return (x + y) / 2; }
float half(float x) { return x * 0.5; }
void main(void) {
    b = a * 2.0f + 0.25f;               /* 3.25 */
    r0 = (int)(b * 100);                /* 325 */
    r1 = (int)-a;                       /* -1 */
    r2 = (int)(c / 3);                  /* 66 */
    a += 1; a++; a = -a;                /* -3.5 */
    r3 = a < 0; r4 = a > g; r5 = b >= 3.25f;
    r6 = (int)(avg(1.5f, g) * 1000);    /* 1375 */
    r7 = (int)(s.v * s.n);              /* 7 */
    s.v = s.v - 0.5f; s.v += g;         /* 3.25 */
    r8 = (int)(s.v * 100);              /* 325 */
    r9 = g != 1.25f;                    /* 0 */
    r10 = (long)(70000.0f / 4);         /* 17500 */
    u0 = (unsigned)(c * 1.5f);          /* 300 */
    if (b) r9 = 5;
    b = 0;
    if (!b) r9 = r9 + 1;                /* 6 */
    r12 = (int)half(9);                 /* 4 */
    r13 = (int)(2 + 3 * 0.5);           /* 3 */
}
"#;

#[test]
fn c_float_programs_run_like_c() {
    let o = options();
    let main = compile_object("main.c", PROGRAM, &o).unwrap_or_else(|e| panic!("{e}"));
    let lib = compile_object("float.c", include_str!("../lib/float.c"), &o).unwrap();
    let mut m = link(&[main, lib]).expect("enlaza");
    pyxpic_ir::indirect::resolve(&mut m).unwrap();
    pyxpic_ir::opt::optimize(&mut m);
    pyxpic_ir::verify(&m).expect("IR valida");
    let mut machine = Machine::new(&m).with_step_limit(u64::MAX);
    machine.run_main().expect("main termina");
    let get = |name: &str| machine.globals[m.globals.iter().position(|g| g.name == name).unwrap()];
    let want: [(&str, i128); 15] =
        [("r0", 325), ("r1", -1), ("r2", 66), ("r3", 1), ("r4", 0), ("r5", 1), ("r6", 1375), ("r7", 7), ("r8", 325), ("r9", 6), ("r10", 17500), ("u0", 300), ("r12", 4), ("r13", 3), ("c", 200)];
    for (name, value) in want {
        assert_eq!(get(name), value, "{name}");
    }
}

/// `<math.h>`, escrito en C sobre el float por software: se compara con `f64` del anfitrion dentro de una tolerancia relativa.
#[test]
fn math_functions_are_close_to_the_host() {
    let o = options();
    let math = compile_object("math.c", include_str!("../lib/math.c"), &o).unwrap_or_else(|e| panic!("{e}"));
    let float = compile_object("float.c", include_str!("../lib/float.c"), &o).unwrap();
    let mut m = link(&[math, float]).expect("enlaza");
    pyxpic_ir::indirect::resolve(&mut m).unwrap();
    pyxpic_ir::opt::optimize(&mut m);
    pyxpic_ir::verify(&m).expect("IR valida");
    let mut machine = Machine::new(&m).with_step_limit(u64::MAX);
    let mut one = |name: &str, x: f32| f32::from_bits(call(&mut machine, name, &[x.to_bits()]));
    let close = |name: &str, x: f32, got: f32, want: f64| {
        let err = (f64::from(got) - want).abs();
        assert!(err <= 2e-5 * want.abs().max(1.0), "{name}({x}) = {got} y debia ser {want} (error {err:e})");
    };
    // el signo del cero no lo ve la tolerancia
    assert_eq!(one("ceil", -0.75).to_bits(), (-0.0f32).to_bits(), "ceil(-0.75)");
    let mut rng = Rng(0xDEAD_BEEF_1234_5678);
    for _ in 0..120 {
        let x = (rng.next() % 20000) as f32 / 100.0 - 100.0;
        close("sin", x, one("sin", x), f64::from(x).sin());
        close("cos", x, one("cos", x), f64::from(x).cos());
        close("floor", x, one("floor", x), f64::from(x).floor());
        close("ceil", x, one("ceil", x), f64::from(x).ceil());
        close("fabs", x, one("fabs", x), f64::from(x).abs());
        close("atan", x, one("atan", x), f64::from(x).atan());
        let p = (rng.next() % 100000) as f32 / 100.0 + 0.01;
        close("sqrt", p, one("sqrt", p), f64::from(p).sqrt());
        close("log", p, one("log", p), f64::from(p).ln());
        let e = (rng.next() % 3000) as f32 / 100.0 - 15.0;
        close("exp", e, one("exp", e), f64::from(e).exp());
    }
    assert!((one("tan", 0.5) - 0.5f32.tan()).abs() < 1e-4);
    assert!((one("log10", 1000.0) - 3.0).abs() < 1e-4);
    assert_eq!(one("sqrt", 0.0), 0.0);
    assert!(one("sqrt", -1.0).is_nan());
}
