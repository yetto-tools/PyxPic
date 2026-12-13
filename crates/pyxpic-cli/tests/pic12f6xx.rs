//! PIC12F6xx (#106): el GPIO (`GP`), ANSEL en el banco 1, los comparadores apagados y la RAM comun del PIC12F675/629.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn pyxpic(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pyxpic")).current_dir(cwd).env("PYXPIC_DEVICES", root().join("devices")).args(args).output().unwrap()
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pyxpic-12f6xx-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

const PYTHON: &str = "from pyxpic.device import PIC12F675
from pyxpic.periph.gpio import GP0, GP1
from pyxpic.system.time import pause

CLOCK: Internal
FREQUENCY: 4MHz


@init_device
def configurar() -> None:
    GP0.output()
    GP1.input()


def main() -> None:
    while True:
        GP0.toggle()
        pause(500)
";

const BASIC: &str = "DEVICE PIC12F675\nCLOCK INTERNAL 4 MHZ\nSYMBOL led = GP0\nmain:\n  HIGH led\n  PAUSE 500\n  LOW led\n  PAUSE 500\n  GOTO main\n";

const C: &str = "// PIC: 12F675
#include <xc.h>
#pragma config FOSC = INTRCIO, WDTE = OFF, MCLRE = OFF
volatile unsigned char n;
void main(void) {
    ANSEL = 0; CMCON = 7; TRISIO = 0b00001000;
    for (;;) { GPIO ^= 1; n++; if (n > 3) GPIO |= 2; }
}
";

/// Compila `source` y devuelve el listado de ensamblador que se programa.
fn build_asm(name: &str, file: &str, source: &str) -> String {
    let d = dir(name);
    std::fs::write(d.join(file), source).unwrap();
    let o = pyxpic(&d, &["build", file, "-o", "out.hex", "--emit", "asm"]);
    assert!(o.status.success(), "{}", text(&o));
    std::fs::read_to_string(d.join("out.s")).unwrap()
}

#[test]
fn python_digitizes_the_pin_with_ansel_in_bank_1_and_turns_the_comparators_off() {
    let s = build_asm("py", "b.py", PYTHON);
    assert!(s.contains("PROCESSOR 12F675"), "{s}");
    // ANSEL (9Fh, banco 1) y CMCON = 7 antes de fijar la direccion en TRISIO
    assert!(s.contains("BCF BANKMASK(ANSEL),ANSEL_ANS0_POSN"), "{s}");
    assert!(s.contains("MOVWF CMCON"), "{s}");
    assert!(s.contains("BCF BANKMASK(TRISIO),TRISIO_TRISIO0_POSN") && s.contains("BSF BANKMASK(TRISIO),TRISIO_TRISIO1_POSN"), "{s}");
    assert!(s.contains("XORWF GPIO,F"), "{s}");
    // ni el banco 3 ni el ANSEL del PIC16F887
    assert!(!s.contains("BSF STATUS,6"), "{s}");
    // la RAM empieza despues del bloque de 16 bytes de la ABI (20h-2Fh)
    assert!(s.contains("MOVWF 0x30"), "{s}");
}

#[test]
fn basic_accepts_gp_pins_by_name_and_as_port_g() {
    let a = build_asm("bas-gp", "b.bas", BASIC);
    let b = build_asm("bas-g", "b.bas", &BASIC.replace("GP0", "G.0"));
    assert_eq!(a, b);
    assert!(a.contains("GPIO"), "{a}");
}

#[test]
fn c_compiles_for_the_pic12f675() {
    let d = dir("c");
    std::fs::write(d.join("c.c"), C).unwrap();
    let o = pyxpic(&d, &["build", "c.c", "-o", "c.hex"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("PIC12F675"), "{}", text(&o));
}

#[test]
fn the_generated_assembly_assembles_back_to_the_same_hex() {
    let d = dir("asm");
    std::fs::write(d.join("b.py"), PYTHON).unwrap();
    let o = pyxpic(&d, &["build", "b.py", "-o", "py.hex", "--emit", "asm"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = pyxpic(&d, &["asm", "py.s", "-mcpu=12F675", "-o", "asm.hex"]);
    assert!(o.status.success(), "{}", text(&o));
    let (a, b) = (std::fs::read_to_string(d.join("py.hex")).unwrap(), std::fs::read_to_string(d.join("asm.hex")).unwrap());
    assert_eq!(a.replace("\r\n", "\n"), b.replace("\r\n", "\n"));
}

#[test]
fn every_pic12f6xx_pack_is_buildable() {
    let o = pyxpic(&root(), &["devices", "--format", "json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    for n in ["PIC12F629", "PIC12F635", "PIC12F675", "PIC12F683"] {
        let d = v["devices"].as_array().unwrap().iter().find(|d| d["name"] == n).unwrap_or_else(|| panic!("falta {n}"));
        assert_eq!(d["buildable"], true, "{n}");
    }
}

/// El oscilador interno del PIC12F675 se calibra con una constante de fabrica guardada como RETLW en la ultima palabra de programa
/// (OSCHOW=RETLW en el .ini de XC8): el arranque hace CALL a esa palabra y MOVWF OSCCAL, y esa palabra no se programa.
#[test]
fn startup_loads_the_factory_oscillator_calibration() {
    for (name, pack) in [("py-12f675", "PIC12F675"), ("py-12f629", "PIC12F629")] {
        let s = build_asm(name, "b.py", &PYTHON.replace("PIC12F675", pack));
        let at = s.find("CALL 0x03ff").unwrap_or_else(|| panic!("{pack}: sin CALL a la calibracion\n{s}"));
        let after = &s[at..];
        let call = after.find("MOVWF BANKMASK(OSCCAL)").expect("MOVWF OSCCAL");
        assert!(call < after.find("CLRF GPIO").unwrap_or(usize::MAX), "{pack}: la calibracion va antes de inicializar nada");
        assert!(after[..call].contains("BSF STATUS,STATUS_RP0_POSN"), "OSCCAL esta en el banco 1");
    }
    let d = dir("hex");
    std::fs::write(d.join("b.py"), PYTHON).unwrap();
    let o = pyxpic(&d, &["build", "b.py", "-o", "out.hex"]);
    assert!(o.status.success(), "{}", text(&o));
    let hex = std::fs::read_to_string(d.join("out.hex")).unwrap();
    // la palabra 0x3FF esta en el byte 0x7FE: no se escribe (es la calibracion del PIC)
    assert!(
        !hex.lines().any(|l| l.len() > 9 && u32::from_str_radix(&l[3..7], 16).is_ok_and(|a| a <= 0x7FE && a + (u32::from_str_radix(&l[1..3], 16).unwrap_or(0)) > 0x7FE) && &l[7..9] == "00"),
        "{hex}"
    );
}
