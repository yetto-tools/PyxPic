//! `--debug`: no cambia el `.hex`, y lo que dice el `.pyxpicdbg` es verdad al ejecutar el programa en el simulador.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use pyxpic_pic14::sim::Sim;
use pyxpic_pic14::Image;
use serde_json::Value;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pyxpic-debug-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn pyxpic(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pyxpic")).current_dir(root()).args(args).output().unwrap()
}

/// Compila `source` (por su extension) a `out`; `false` si no compila.
fn build(source: &Path, out: &Path, debug: bool) -> bool {
    let (src, out) = (source.to_str().unwrap(), out.to_str().unwrap());
    let ext = source.extension().and_then(|e| e.to_str()).unwrap_or("");
    let mut args = match ext {
        "s" => vec!["asm", src, "-mcpu=16F887", "-Wl,-presetVec=0h,-pintentry=4h", "-o", out],
        _ => vec!["build", src, "-o", out],
    };
    if debug {
        args.push("--debug");
    }
    pyxpic(&args).status.success()
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            sources(&p, out);
        } else if matches!(p.extension().and_then(|e| e.to_str()), Some("py" | "bas" | "c" | "s")) {
            out.push(p);
        }
    }
}

#[test]
fn debugging_information_does_not_change_the_hex_of_any_example() {
    let mut all = Vec::new();
    sources(&root().join("examples"), &mut all);
    let dir = tmp("same");
    let mut compared = 0;
    for (k, source) in all.iter().enumerate() {
        let (plain, debug) = (dir.join(format!("{k}.hex")), dir.join(format!("{k}d.hex")));
        // el PIC18 todavia no tiene --debug (docs/plan-pic18.md)
        if source.components().any(|c| c.as_os_str() == "pic18f2550") || !build(source, &plain, false) {
            continue; // hay ejemplos que necesitan opciones propias
        }
        assert!(build(source, &debug, true), "{}: compila sin --debug y no con el", source.display());
        assert_eq!(std::fs::read(&plain).unwrap(), std::fs::read(&debug).unwrap(), "{}: el .hex cambia con --debug", source.display());
        let info = load(&debug);
        let words: std::collections::BTreeSet<u64> = Image::from_intel_hex(&std::fs::read_to_string(&debug).unwrap()).unwrap().iter().map(|(a, _)| u64::from(a)).collect();
        let lines = info["lines"].as_array().unwrap();
        assert!(!lines.is_empty(), "{}: sin lineas", source.display());
        let mut previous = 0;
        for l in lines {
            let (a, b) = (l[0].as_u64().unwrap(), l[1].as_u64().unwrap());
            assert!(a >= previous && b > a, "{}: tramos desordenados o solapados {l}", source.display());
            assert!(words.contains(&a), "{}: la linea {l} apunta a una direccion sin programa", source.display());
            assert!(l[3].as_u64().unwrap() >= 1);
            previous = b;
        }
        compared += 1;
    }
    assert!(compared > 60, "solo {compared} ejemplos comparados");
}

fn load(hex: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(hex.with_extension("pyxpicdbg")).unwrap()).unwrap()
}

/// Un programa depurado: el simulador y su `.pyxpicdbg`.
struct Session {
    sim: Sim,
    info: Value,
}

impl Session {
    fn new(name: &str, file: &str, source: &str) -> Session {
        let dir = tmp(name);
        let src = dir.join(file);
        std::fs::write(&src, source).unwrap();
        let hex = dir.join("p.hex");
        assert!(build(&src, &hex, true), "{name} no compila");
        let sim = Sim::new(&Image::from_intel_hex(&std::fs::read_to_string(&hex).unwrap()).unwrap());
        Session { sim, info: load(&hex) }
    }

    /// Corre hasta el principio de la linea `line` (como un punto de interrupcion).
    fn run_to(&mut self, line: u64) {
        let starts: Vec<u64> = self.info["lines"].as_array().unwrap().iter().filter(|l| l[3].as_u64() == Some(line)).map(|l| l[0].as_u64().unwrap()).collect();
        assert!(!starts.is_empty(), "la linea {line} no genero codigo: {}", self.info["lines"]);
        self.sim.step();
        for _ in 0..2_000_000 {
            if starts.contains(&u64::from(self.sim.pc)) {
                return;
            }
            self.sim.step();
        }
        panic!("no se llego a la linea {line}");
    }

    /// El valor de una variable, si en este punto su byte la contiene.
    fn value(&self, function: Option<&str>, name: &str) -> Option<u64> {
        let v = self.info["variables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == name && v["function"].as_str() == function)
            .unwrap_or_else(|| panic!("sin la variable {name}: {}", self.info["variables"]));
        if let Some(live) = v["live"].as_array() {
            let pc = u64::from(self.sim.pc);
            if !live.iter().any(|r| (r[0].as_u64().unwrap()..r[1].as_u64().unwrap()).contains(&pc)) {
                return None;
            }
        }
        let address = v["address"].as_u64().unwrap() as usize;
        Some((0..v["bytes"].as_u64().unwrap().min(8) as usize).map(|i| u64::from(self.sim.read(address + i)) << (8 * i)).sum())
    }

    fn function(&self) -> String {
        let pc = u64::from(self.sim.pc);
        self.info["functions"].as_array().unwrap().iter().find(|f| (f["start"].as_u64().unwrap()..f["end"].as_u64().unwrap()).contains(&pc)).map_or("?".into(), |f| f["name"].as_str().unwrap().into())
    }
}

#[test]
fn a_python_program_stops_on_its_lines_with_the_right_values() {
    let src = "from pyxpic.device import PIC16F887\n\nCLOCK: Internal\ntotal: uint16 = 0\n\n\ndef doble(x: uint8) -> uint16:\n    y: uint16 = uint16(x) * 2\n    return y\n\n\ndef main() -> None:\n    global total\n    n: uint8 = 5\n    for i in range(3):\n        total += doble(n + i)\n    total += uint16(n)\n";
    let mut s = Session::new("py", "p.py", src);
    // linea 16: `total += doble(n + i)`; cada vuelta
    for (i, want) in [(0u64, 0u64), (1, 10), (2, 22)] {
        s.run_to(16);
        assert_eq!(s.function(), "main");
        assert_eq!(s.value(None, "total"), Some(want), "vuelta {i}");
        assert_eq!(s.value(Some("main"), "n"), Some(5));
        assert_eq!(s.value(Some("main"), "i"), Some(i));
        // dentro de la funcion llamada
        s.run_to(9);
        assert_eq!(s.function(), "doble");
        assert_eq!(s.value(Some("doble"), "y"), Some((5 + i) * 2), "vuelta {i}");
    }
    s.run_to(17);
    assert_eq!(s.value(None, "total"), Some(36));
    // `i` ya no se vuelve a usar: su byte puede tener otra cosa, y asi se dice
    assert_eq!(s.value(Some("main"), "i"), None);
}

#[test]
fn a_c_program_stops_on_its_lines_with_the_right_values() {
    let src = "// PIC: 16F887\n#include <xc.h>\n#pragma config FOSC = INTRC_NOCLKOUT, WDTE = OFF\nuint8_t g;\nstatic uint8_t suma(uint8_t a, uint8_t b) {\n    uint8_t r = a + b;\n    return r;\n}\nvoid main(void) {\n    uint8_t k = 7;\n    g = 1;\n    while (g < 20) {\n        g = suma(g, k);\n    }\n    g = k;\n    while (1) {}\n}\n";
    let mut s = Session::new("c", "p.c", src);
    for want in [1u64, 8, 15] {
        s.run_to(13);
        assert_eq!(s.function(), "main");
        assert_eq!(s.value(None, "g"), Some(want));
        assert_eq!(s.value(Some("main"), "k"), Some(7));
        s.run_to(7);
        assert_eq!(s.function(), "suma");
        assert_eq!(s.value(Some("suma"), "r"), Some(want + 7));
    }
    s.run_to(15);
    assert_eq!(s.value(None, "g"), Some(22));
}

#[test]
fn a_basic_program_stops_on_its_lines() {
    let src = "' PyxPic BASIC
DEVICE PIC16F887

main:
  b0 = 3
  b0 = b0 + 4
  b1 = b0 * 2
  END
";
    let mut s = Session::new("bas", "p.bas", src);
    s.run_to(6);
    assert_eq!(s.value(None, "b0"), Some(3));
    s.run_to(7);
    assert_eq!(s.value(None, "b0"), Some(7));
}

#[test]
fn an_assembly_program_has_lines_labels_and_data_names() {
    let src = "PROCESSOR 16F887\n#include <xc.inc>\nPSECT udata_bank0\ncuenta: DS 1\ntabla: DS 6\nPSECT resetVec,class=CODE,delta=2\n    goto inicio\nPSECT intentry,class=CODE,delta=2\n    retfie\nPSECT code\ninicio:\n    clrf cuenta\n    incf cuenta,f\n    call suma\n    goto fin\nsuma:\n    incf cuenta,f\n    return\nfin:\n    goto fin\n";
    let mut s = Session::new("asm", "p.s", src);
    s.run_to(14);
    assert_eq!(s.value(None, "cuenta"), Some(1));
    assert_eq!(s.function(), "inicio");
    s.run_to(18);
    assert_eq!(s.value(None, "cuenta"), Some(2));
    assert_eq!(s.function(), "suma");
    let tabla = s.info["variables"].as_array().unwrap().iter().find(|v| v["name"] == "tabla").unwrap().clone();
    assert_eq!((tabla["bytes"].as_u64(), tabla["kind"].as_str()), (Some(6), Some("array")));
}
