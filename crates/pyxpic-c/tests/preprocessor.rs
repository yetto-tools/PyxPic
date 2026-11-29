//! El preprocesador (C99 6.10) y `<xc.h>`. La comparacion con XC8 se omite si no se indica `PYXPIC_TEST_XC8_CC` (ruta de `xc8-cc`)
//! y `PYXPIC_TEST_XC8_DFP` (carpeta `xc8` del DFP PIC16Fxxx).

use std::path::PathBuf;
use std::process::Command;

use pyxpic_c::{device_symbols, lexer, preprocess, Options, Output};
use pyxpic_device::DevicePack;

fn pack_dir(device: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices").join(device.to_lowercase())
}

fn options(device: &str) -> Options {
    let pack = DevicePack::load(&pack_dir(device)).unwrap();
    Options { device: Some(device.into()), device_headers: pack.c_headers.clone(), eeprom_bytes: pack.memory.eeprom.bytes, program_words: pack.memory.program.words, ..Options::default() }
}

fn run(src: &str) -> Output {
    preprocess("t.c", src, &Options::default())
}

/// Los textos de los tokens, para comparar sin depender de los espacios.
fn words(text: &str) -> Vec<String> {
    let (lines, _) = lexer::lines(text, "w".into());
    lines.into_iter().flatten().filter(|t| t.text != "#").map(|t| t.text).collect()
}

fn expands(src: &str, want: &str) {
    let out = run(src);
    assert!(!out.has_errors(), "{:?}\n{src}", out.diagnostics);
    assert_eq!(words(&out.text()), words(want), "{src}\n--- salida:\n{}", out.text());
}

fn fails(src: &str, code: &str) {
    let out = run(src);
    assert!(out.diagnostics.iter().any(|d| d.code == code && !d.warning), "falta {code} en {:?}\n{src}", out.diagnostics);
}

#[test]
fn comments_and_line_splicing() {
    expands("int a; // fin\nint /* en\nmedio */ b;\nint c\\\nd;\n", "int a; int b; int cd;");
    expands("char *s = \"// no /* es */\";\n", "char *s = \"// no /* es */\";");
    fails("int a; /* sin cerrar\n", "PYC1001");
}

#[test]
fn object_and_function_macros() {
    expands("#define N 4\n#define M (N+1)\nint a[M];\n", "int a[(4+1)];");
    expands("#define SUMA(a,b) ((a)+(b))\nx = SUMA(1, SUMA(2,3));\n", "x = ((1)+(((2)+(3))));");
    expands("#define F(x) x\nint F; y = F (7);\n", "int F; y = 7;");
    expands("#define G(a, b) a b\nG(\n  uno,\n  dos\n)\n", "uno dos");
    expands("#define VACIA()\n#define P (x)\na VACIA() b P\n", "a b (x)");
    expands("#define N 1\n#undef N\nN\n", "N");
}

#[test]
fn recursion_stops_like_c99() {
    // los ejemplos de 6.10.3.4: una macro no se expande dentro de su propia expansion
    expands("#define foo (4 + foo)\nfoo\n", "(4 + foo)");
    expands("#define x y\n#define y x\nx y\n", "x y");
    expands("#define f(a) a*g\n#define g(a) f(a)\nf(2)(9)\n", "2*9*g");
}

#[test]
fn stringize_paste_and_variadic() {
    expands("#define S(x) #x\nS( a  +  b ) S(\"q\\n\")\n", "\"a + b\" \"\\\"q\\\\n\\\"\"");
    expands("#define X(a) #a\n#define Y(a) X(a)\n#define V 3\nX(V) Y(V)\n", "\"V\" \"3\"");
    expands("#define C(a,b) a##b\nC(PORT,B) C(1,2) C(,z) C(w,)\n", "PORTB 12 z w");
    expands("#define R(n) TRIS##n##bits\nR(B).x\n", "TRISBbits.x");
    expands("#define P(f, ...) printf(f, __VA_ARGS__)\nP(\"%d %d\", a, b);\n", "printf(\"%d %d\", a, b);");
    expands("#define L(f, ...) log(f, ##__VA_ARGS__)\nL(1); L(1, 2, 3);\n", "log(1); log(1, 2, 3);");
    fails("#define B(a,b) a##b\nB(+,/)\n", "PYC1016");
    fails("#define B ## x\n", "PYC1005");
}

#[test]
fn conditionals() {
    expands("#if 0\nno\n#elif 2 > 1\nsi\n#else\nno\n#endif\n", "si");
    expands("#define A\n#ifdef A\nuno\n#endif\n#ifndef A\ndos\n#endif\n#if defined(A) && !defined B\ntres\n#endif\n", "uno tres");
    expands("#if 0\n#if 1\nno\n#endif\n#error esto no se ve\n#include \"nada.h\"\n#else\nsi\n#endif\n", "si");
    expands("#define F(x) ((x)*2)\n#if F(3) == 6 && 'A' == 65 && 0x10 == 020 && (-1 < 0) && !(-1 < 0u) && NO_DEFINIDA == 0\nok\n#endif\n", "ok");
    expands("#if 0 && 1/0\n#else\nok\n#endif\n#if 1 ? 2 : 1/0\nok2\n#endif\n", "ok ok2");
    fails("#if 1\n", "PYC1003");
    fails("#endif\n", "PYC1003");
    fails("#if 1/0\n#endif\n", "PYC1009");
    fails("#error mal\n", "PYC1010");
}

#[test]
fn predefined_line_and_file() {
    expands("a __LINE__\nb __LINE__ __FILE__\n#define AQUI __LINE__\n\nAQUI\n", "a 1 b 2 \"t.c\" 5");
}

#[test]
fn pragma_passes_through_and_bad_input_is_reported() {
    let out = run("#pragma config FOSC = INTRC_NOCLKOUT\n#pragma config WDTE=OFF\n");
    assert!(!out.has_errors());
    assert_eq!(out.text(), "#pragma config FOSC = INTRC_NOCLKOUT\n#pragma config WDTE=OFF\n");
    fails("#include <noexiste.h>\n", "PYC1007");
    fails("#cosa\n", "PYC1004");
    fails("#define\n", "PYC1002");
    fails("#define F(a) a\nF(1,2)\n", "PYC1015");
}

#[test]
fn includes_come_from_the_file_folder_and_the_search_path() {
    let dir = std::env::temp_dir().join(format!("pyxpic-cpp-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("inc")).unwrap();
    std::fs::write(dir.join("local.h"), "#pragma once\nint local;\n#include <lejos.h>\n").unwrap();
    std::fs::write(dir.join("inc/lejos.h"), "#ifndef L\n#define L\nint lejos;\n#endif\n").unwrap();
    std::fs::write(dir.join("yo.h"), "#include \"yo.h\"\n").unwrap();
    let main = dir.join("main.c").to_string_lossy().replace('\\', "/");
    let options = Options { include_dirs: vec![dir.join("inc")], ..Options::default() };
    let out = preprocess(&main, "#include \"local.h\"\n#include \"local.h\"\n#include <lejos.h>\n", &options);
    assert!(!out.has_errors(), "{:?}", out.diagnostics);
    assert_eq!(words(&out.text()), words("int local; int lejos;"));
    let out = preprocess(&main, "#include \"yo.h\"\n", &options);
    assert!(out.diagnostics.iter().any(|d| d.code == "PYC1008"), "{:?}", out.diagnostics);
}

#[test]
fn xc_h_preprocesses_without_errors_or_warnings_for_every_device() {
    for device in ["PIC16F887", "PIC16F876A", "PIC16F628A"] {
        let out = preprocess("t.c", "#include <xc.h>\n#define _XTAL_FREQ 8000000\nvoid main(void){ PORTBbits.RB0 = 1; __delay_ms(10); NOP(); }\n", &options(device));
        assert!(out.diagnostics.is_empty(), "{device}: {:?}", &out.diagnostics[..out.diagnostics.len().min(5)]);
        let text = out.text();
        assert!(text.contains("PORTBbits.RB0 = 1;") && text.contains("_delay((unsigned long)((10)*(8000000/4000.0)))") && text.contains("__nop()"), "{device}");
    }
    let out = preprocess("t.c", "#include <xc.h>\n", &Options::default());
    assert!(out.has_errors(), "sin dispositivo <xc.h> no puede incluirse");
}

/// Cada registro de `registers.json` y cada campo de bit del `<xc.inc>` del DFP estan en `<xc.h>` con la misma direccion y posicion.
#[test]
fn device_symbols_match_the_device_pack() {
    for device in ["PIC16F887", "PIC16F876A", "PIC16F628A"] {
        let pack = DevicePack::load(&pack_dir(device)).unwrap();
        let symbols = device_symbols(&options(device)).unwrap_or_else(|e| panic!("{device}: {e}"));
        let xc = pack.xc_inc.as_ref().unwrap();
        // las direcciones: las mismas que PIC-AS da a cada registro
        for (name, r) in &symbols.registers {
            if let Some(&want) = xc.symbols.get(name) {
                assert_eq!(i64::from(r.address), want, "{device}: {name}");
            }
        }
        // los registros del pack que el DFP nombra igual estan todos
        for r in pack.registers.registers.iter().filter(|r| r.physical && xc.symbols.contains_key(&r.name)) {
            assert!(symbols.registers.contains_key(&r.name), "{device}: falta el registro {}", r.name);
        }
        // cada REGISTRO_CAMPO_POSN de PIC-AS es un campo de REGISTRObits en la misma posicion
        let mut checked = 0;
        for (symbol, &position) in &xc.symbols {
            let Some(stem) = symbol.strip_suffix("_POSN") else { continue };
            let Some((register, field)) = stem.split_once('_') else { continue };
            let var = format!("{register}bits");
            if !symbols.structs.contains_key(&var) {
                continue;
            }
            let (_, bit, width) = symbols.field(&var, field).unwrap_or_else(|| panic!("{device}: falta {var}.{field}"));
            assert_eq!(i64::from(bit), position % 8, "{device}: {var}.{field}");
            assert_eq!(Some(&i64::from(width)), xc.symbols.get(&format!("{stem}_SIZE")), "{device}: ancho de {var}.{field}");
            checked += 1;
        }
        eprintln!("{device}: {} registros, {} variables de campos, {} bits sueltos, {checked} campos comprobados", symbols.registers.len(), symbols.structs.len(), symbols.bits.len());
        assert!(checked > 100, "{device}: {checked}");
    }
    let s = device_symbols(&options("PIC16F887")).unwrap();
    assert_eq!(s.field("PORTBbits", "RB0"), Some((0x06, 0, 1)));
    assert_eq!(s.field("TRISBbits", "TRISB3"), Some((0x86, 3, 1)));
    assert_eq!(s.field("OSCCONbits", "IRCF"), Some((0x8F, 4, 3)));
    assert_eq!(s.bits.get("RB0"), Some(&(0x06 * 8)));
}

/// Programas de preprocesador que XC8 y PyxPic deben convertir en los mismos tokens.
const SAME: &[&str] = &[
    "#define N 4\n#define M (N+1)\nint a[M], b = N;\n",
    "#define SUMA(a,b) ((a)+(b))\n#define DOBLE(x) SUMA(x,x)\nx = DOBLE(DOBLE(1));\n",
    "#define foo (4 + foo)\nfoo\n#define x y\n#define y x\nx y\n",
    "#define f(a) a*g\n#define g(a) f(a)\nf(2)(9)\n",
    "#define S(x) #x\n#define X(a) S(a)\n#define V 3\nS(V) X(V) S( a  +  \"b\\n\" ) S('\"')\n",
    "#define C(a,b) a##b\n#define AB 7\nC(A,B) C(PORT,B) C(1,2) C(,z) C(w,) C(,)\n",
    "#define L(f, ...) log(f, ##__VA_ARGS__)\n#define V(...) [__VA_ARGS__]\nL(1); L(1, 2, 3); V() V(a,b)\n",
    "#define t(x,y,z) x ## y ## z\nint j[] = { t(1,2,3), t(,4,5), t(6,,7), t(8,9,), t(10,,), t(,11,), t(,,12), t(,,) };\n",
    "#if 1u - 2 > 0 && -1 >> 1 == -1 && (5/2 == 2) && -5/2 == -2 && -5%2 == -1\nsi\n#else\nno\n#endif\n",
    "#define A\n#if defined A && !defined(B)\nuno\n#elif 1\ndos\n#endif\n",
    "#define LP (\n#define F(a) <a>\nF LP 1)\nF(F(F(2)))\n",
    "#define OBJ F\n#define F(a) a\nOBJ(5) OBJ (6)\n",
    "#define str(s) # s\n#define debug(s, t) printf(\"x\" # s \"= %d, x\" # t \"= %s\", x ## s, x ## t)\ndebug(1, 2);\n",
    "#define hash_hash # ## #\n#define mkstr(a) # a\n#define in_between(a) mkstr(a)\n#define join(c, d) in_between(c hash_hash d)\nchar p[] = join(x, y);\n",
    "a __LINE__\n#define AQUI __LINE__\n\nAQUI AQUI\n",
    "x = -N; y = a- -b; z = c+ +d;\n#define MENOS -\nw = MENOS-1; v = MENOS MENOS 2;\n",
];

#[test]
fn matches_the_xc8_preprocessor() {
    let (Ok(xc8), Ok(dfp)) = (std::env::var("PYXPIC_TEST_XC8_CC"), std::env::var("PYXPIC_TEST_XC8_DFP")) else {
        eprintln!("omitida: indica PYXPIC_TEST_XC8_CC y PYXPIC_TEST_XC8_DFP");
        return;
    };
    let dir = std::env::temp_dir().join(format!("pyxpic-cpp-xc8-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut differences = Vec::new();
    for (k, source) in SAME.iter().enumerate() {
        std::fs::write(dir.join(format!("c{k}.c")), source).unwrap();
        let o = Command::new(&xc8).current_dir(&dir).args(["-mcpu=16F887", &format!("-mdfp={dfp}"), "-E", &format!("c{k}.c"), "-o", &format!("c{k}.i")]).output().unwrap();
        assert!(o.status.success(), "XC8 fallo en el caso {k}:\n{}", String::from_utf8_lossy(&o.stderr));
        // fuera las marcas de linea de XC8 (`# 1 "c0.c"`)
        let theirs: String = std::fs::read_to_string(dir.join(format!("c{k}.i"))).unwrap().lines().filter(|l| !l.trim_start().starts_with('#')).map(|l| format!("{l}\n")).collect();
        let ours = preprocess(&format!("c{k}.c"), source, &options("PIC16F887"));
        assert!(!ours.has_errors(), "caso {k}: {:?}", ours.diagnostics);
        let (a, b) = (words(&theirs), words(&ours.text()));
        if a != b {
            differences.push(format!("caso {k}:\n{source}  XC8:    {}\n  PyxPic: {}", a.join(" "), b.join(" ")));
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
    eprintln!("{} casos iguales que en XC8", SAME.len());
}

/// El encabezado completo de cada dispositivo (miles de `#define` y declaraciones) da los mismos tokens que en XC8.
#[test]
fn device_headers_match_the_xc8_preprocessor() {
    let (Ok(xc8), Ok(dfp)) = (std::env::var("PYXPIC_TEST_XC8_CC"), std::env::var("PYXPIC_TEST_XC8_DFP")) else {
        eprintln!("omitida: indica PYXPIC_TEST_XC8_CC y PYXPIC_TEST_XC8_DFP");
        return;
    };
    for (device, mcpu) in [("PIC16F887", "16F887"), ("PIC16F876A", "16F876A"), ("PIC16F628A", "16F628A")] {
        let header = format!("{}.h", device.to_lowercase());
        let dir = std::env::temp_dir().join(format!("pyxpic-hdr-{}-{mcpu}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(pack_dir(device).join("include").join(&header), dir.join("dev.h")).unwrap();
        // los usos obligan a expandir las macros del encabezado
        let source = "#define _XC_H_\n#include \"dev.h\"\nint a = _STATUS_Z_MASK + _STATUS_RP_SIZE + CONFIG1_ADDRESS; STATUS = PORTA;\n";
        std::fs::write(dir.join("h.c"), source).unwrap();
        let o = Command::new(&xc8).current_dir(&dir).args([&format!("-mcpu={mcpu}"), &format!("-mdfp={dfp}"), "-I.", "-E", "h.c", "-o", "h.i"]).output().unwrap();
        assert!(o.status.success(), "{device}: {}", String::from_utf8_lossy(&o.stderr));
        let theirs: String = std::fs::read_to_string(dir.join("h.i")).unwrap().lines().filter(|l| !l.trim_start().starts_with('#')).map(|l| format!("{l}\n")).collect();
        let main = dir.join("h.c").to_string_lossy().replace('\\', "/");
        // XC8 predefine `__at` y `asm` como otras formas; PyxPic las deja como palabras clave
        let mut o = options(device);
        o.defines.push("__at(x)=__attribute__((address(x)))".into());
        o.defines.push("asm=__asm".into());
        let ours = preprocess(&main, source, &o);
        assert!(!ours.has_errors(), "{device}: {:?}", ours.diagnostics);
        let (a, b) = (words(&theirs), words(&ours.text()));
        let first = a.iter().zip(&b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
        let around = |v: &[String]| v[first.saturating_sub(5)..(first + 8).min(v.len())].join(" ");
        assert!(a == b, "{device}: difieren en el token {first} de {}/{}:\n  XC8:    {}\n  PyxPic: {}", a.len(), b.len(), around(&a), around(&b));
        eprintln!("{device}: {} tokens iguales que en XC8", a.len());
    }
}
