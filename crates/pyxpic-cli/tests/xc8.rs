//! C y ensamblador de punta a punta: `pyxpic` ejecuta `xc8-cc` y `pic-as` de Microchip (no compila C ni ensamblador por su cuenta).
//! Estas pruebas necesitan XC8 y un Device Family Pack con el PIC16F887 instalados; sin ellos se omiten con un aviso.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use pyxpic_pic14::Image;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pyxpic-xc8-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn pyxpic(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pyxpic")).current_dir(cwd).args(args).output().unwrap()
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// `true` si falta XC8 o el DFP: la prueba se omite.
fn missing(o: &Output) -> bool {
    let t = text(o);
    let gone = t.contains("no se encuentra XC8") || t.contains("no se encuentra un Device Family Pack");
    if gone {
        eprintln!("omitida: {}", t.lines().next().unwrap_or(""));
    }
    gone
}

const BLINK_C: &str =
    "// PIC: 16F887\n#include <xc.h>\n#pragma config FOSC = INTRC_NOCLKOUT, WDTE = OFF, LVP = OFF\n#define LED PORTDbits.RD0\nvoid main(void) { TRISD = 0; while (1) { LED ^= 1; } }\n";

#[test]
fn c_files_are_preprocessed_checked_and_built_by_xc8() {
    let dir = tmp("c");
    let file = dir.join("blink.c");
    std::fs::write(&file, BLINK_C).unwrap();
    let path = file.to_str().unwrap();
    let o = pyxpic(&root(), &["cpp", path, "-mcpu=16F887"]);
    if missing(&o) {
        return;
    }
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("PORTDbits") && text(&o).contains("void main"), "{}", &text(&o)[text(&o).len().saturating_sub(300)..]);
    // el PIC sale del comentario `// PIC:`
    let o = pyxpic(&root(), &["check", path]);
    assert!(o.status.success() && text(&o).contains(": ok"), "{}", text(&o));
    let hex = dir.join("blink.hex");
    let o = pyxpic(&root(), &["build", path, "-o", hex.to_str().unwrap()]);
    assert!(o.status.success() && text(&o).contains("Compilacion completada"), "{}", text(&o));
    let image = Image::from_intel_hex(&std::fs::read_to_string(&hex).unwrap()).unwrap();
    // la configuracion como la deja XC8: lo que no se pide queda en 1
    assert_eq!(image.get(0x2007), Some(0x2FF4));
    // un error de C sale con la linea y el texto de XC8, y no se escribe nada
    std::fs::write(&file, "// PIC: 16F887\n#include <xc.h>\nvoid main(void) {\n    x = ;\n}\n").unwrap();
    let broken = dir.join("broken.hex");
    let o = pyxpic(&root(), &["build", path, "-o", broken.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains(":4:") && text(&o).contains("error:") && !broken.exists(), "{}", text(&o));
}

#[test]
fn c_without_a_known_chip_says_how_to_give_it() {
    let dir = tmp("c-nochip");
    let file = dir.join("x.c");
    std::fs::write(&file, "void main(void) {}\n").unwrap();
    let o = pyxpic(&root(), &["build", file.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(text(&o).contains("-mcpu=16F887") && text(&o).contains("// PIC: 16F887"), "{}", text(&o));
}

#[test]
fn options_without_an_xc8_equivalent_are_refused_with_the_reason() {
    let dir = tmp("c-refused");
    let file = dir.join("x.c");
    std::fs::write(&file, BLINK_C).unwrap();
    let path = file.to_str().unwrap();
    for (args, wants) in [
        (vec!["check", path, "--format", "json"], "--format json no vale con C"),
        (vec!["build", path, "--timing"], "--timing no vale con C"),
        (vec!["build", path, "--config", "WDTE=ON"], "--config no vale con C"),
        (vec!["ir", path], "no vale con C"),
    ] {
        let o = pyxpic(&root(), &args);
        assert!(!o.status.success() && text(&o).contains(wants), "{args:?}: {}", text(&o));
    }
}

#[test]
fn asm_is_assembled_by_pic_as_and_matches_the_verified_hex() {
    let out = tmp("asm").join("blink_rd0.hex");
    let o = pyxpic(&root(), &["asm", "examples/asm/gpio/blink_rd0.s", "-Wl,-presetVec=0h,-pintentry=4h", "-o", out.to_str().unwrap()]);
    if missing(&o) {
        return;
    }
    assert!(o.status.success(), "{}", text(&o));
    // el repositorio guarda los .hex con los saltos del sistema (Git los convierte con * text=auto): se compara sin ellos
    let made = std::fs::read_to_string(&out).unwrap().replace("\r\n", "\n");
    let verified = std::fs::read_to_string(root().join("examples/hex/blink_rd0.hex")).unwrap().replace("\r\n", "\n");
    assert_eq!(made, verified);
}

#[test]
fn asm_writes_the_listing_map_and_elf_next_to_the_hex_and_reports_errors() {
    let dir = tmp("asm-files");
    let good = dir.join("g.s");
    std::fs::write(&good, "PROCESSOR 16F887\n#include <xc.inc>\nPSECT resetVec,class=CODE,delta=2\nresetVec:\n    movlw 0x2A\n    goto resetVec\nEND resetVec\n").unwrap();
    let hex = dir.join("g.hex");
    let o = pyxpic(&root(), &["asm", good.to_str().unwrap(), "-Wl,-presetVec=0h", "--listing", "--debug", "--emit", "elf", "-o", hex.to_str().unwrap()]);
    if missing(&o) {
        return;
    }
    assert!(o.status.success(), "{}", text(&o));
    for ext in ["hex", "lst", "map", "elf"] {
        assert!(hex.with_extension(ext).is_file(), "falta .{ext}: {}", text(&o));
    }
    assert_eq!(&std::fs::read(hex.with_extension("elf")).unwrap()[..4], b"\x7fELF");
    // un error de pic-as sale con su linea y no se escribe el .hex
    let bad = dir.join("b.s");
    std::fs::write(&bad, "PROCESSOR 16F887\nPSECT t,class=CODE,delta=2,abs\n    nosuchop 1\n").unwrap();
    let o = pyxpic(&root(), &["asm", bad.to_str().unwrap(), "-o", dir.join("b.hex").to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("b.s:3") && !dir.join("b.hex").exists(), "{}", text(&o));
}

#[test]
fn asm_takes_the_device_from_mcpu_or_from_processor() {
    let dir = tmp("asm-cpu");
    let f = dir.join("c.s");
    std::fs::write(&f, "#include <xc.inc>\nCONFIG WDTE = OFF\nPSECT code,class=CODE,delta=2\n    bsf STATUS,STATUS_RP0_POSN\n").unwrap();
    let hex = dir.join("c.hex");
    let o = pyxpic(&root(), &["asm", f.to_str().unwrap(), "-mcpu=16F887", "-o", hex.to_str().unwrap()]);
    if missing(&o) {
        return;
    }
    assert!(o.status.success(), "{}", text(&o));
    // sin dispositivo no hay a que PIC ensamblar
    let o = pyxpic(&root(), &["asm", f.to_str().unwrap(), "-o", hex.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(text(&o).contains("-mcpu=16F887") && text(&o).contains("PROCESSOR"), "{}", text(&o));
}

#[test]
fn c_objects_link_and_objdump_lists_them() {
    let dir = tmp("link");
    std::fs::write(dir.join("lib.c"), "// PIC: 16F887\nunsigned char counter = 3;\nunsigned char twice(unsigned char v) { return v * 2; }\n").unwrap();
    std::fs::write(
        dir.join("main.c"),
        "// PIC: 16F887\n#include <xc.h>\nextern unsigned char counter;\nunsigned char twice(unsigned char v);\nvoid main(void) { TRISD = 0; PORTD = twice(counter); while (1) {} }\n",
    )
    .unwrap();
    let o = pyxpic(&dir, &["build", "-c", "lib.c", "-o", "lib.p1"]);
    if missing(&o) {
        return;
    }
    assert!(o.status.success() && dir.join("lib.p1").is_file(), "{}", text(&o));
    let o = pyxpic(&dir, &["build", "-c", "main.c", "-o", "main.p1"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = pyxpic(&dir, &["link", "main.p1", "lib.p1", "-mcpu=16F887", "--emit", "elf", "-o", "linked.hex"]);
    assert!(o.status.success() && dir.join("linked.hex").is_file() && dir.join("linked.elf").is_file(), "{}", text(&o));
    // el mismo programa en un solo paso
    let o = pyxpic(&dir, &["build", "main.c", "lib.c", "-o", "direct.hex"]);
    assert!(o.status.success() && dir.join("direct.hex").is_file(), "{}", text(&o));
    // `pic-objdump` lee el ejecutable (.elf), no el objeto intermedio .p1
    let o = pyxpic(&dir, &["objdump", "-t", "linked.elf"]);
    assert!(o.status.success() && text(&o).contains("twice"), "{}", text(&o));
}

#[test]
fn project_sources_build_a_multi_file_c_program() {
    let dir = tmp("project-c");
    std::fs::write(dir.join("lib.c"), "unsigned char twice(unsigned char v) { return v * 2; }\n").unwrap();
    std::fs::write(dir.join("main.c"), "// PIC: 16F887\n#include <xc.h>\nunsigned char twice(unsigned char v);\nvoid main(void) { TRISD = 0; PORTD = twice(4); while (1) {} }\n").unwrap();
    std::fs::write(dir.join("pyxpic.toml"), "[project]\nmain = \"main.c\"\nsources = [\"lib.c\"]\n\n[target.x]\ndevice = \"PIC16F887\"\n").unwrap();
    let o = pyxpic(&dir, &["build", "-o", "a.hex"]);
    if missing(&o) {
        return;
    }
    assert!(o.status.success() && dir.join("a.hex").is_file(), "{}", text(&o));
    let check = pyxpic(&dir, &["project", "check"]);
    assert!(check.status.success(), "{}", text(&check));
}

#[test]
fn project_sources_build_a_multi_file_pic_as_program() {
    let dir = tmp("project-asm");
    std::fs::write(dir.join("lib.s"), "PROCESSOR 16F887\nPSECT lib_code,class=CODE,delta=2\nGLOBAL lib_label\nlib_label:\n    nop\n    return\n").unwrap();
    std::fs::write(dir.join("main.s"), "PROCESSOR 16F887\nPSECT resetVec,class=CODE,delta=2\nEXTRN lib_label\nresetVec:\n    call lib_label\n    goto resetVec\n").unwrap();
    std::fs::write(dir.join("pyxpic.toml"), "[project]\nmain = \"main.s\"\nsources = [\"lib.s\"]\n\n[target.x]\ndevice = \"PIC16F887\"\noutput = \"build/asm.hex\"\n").unwrap();
    let build = pyxpic(&dir, &["build"]);
    if missing(&build) {
        return;
    }
    assert!(build.status.success(), "{}", text(&build));
    assert!(dir.join("build/asm.hex").is_file());
}

#[test]
fn a_wrong_xc8_folder_is_reported_instead_of_using_another() {
    let dir = tmp("wrong-xc8");
    let file = dir.join("x.c");
    std::fs::write(&file, BLINK_C).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_pyxpic")).current_dir(&dir).env("PYXPIC_XC8", dir.join("nada")).args(["check", file.to_str().unwrap()]).output().unwrap();
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(text(&o).contains("PYXPIC_XC8") && text(&o).contains("no es una instalacion de XC8"), "{}", text(&o));
}
