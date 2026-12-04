//! `.bas` en la CLI: la extension elige el frontend; check, build y los proyectos funcionan igual que con Python.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pyxpic-bas-{}-{name}", std::process::id()));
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

#[test]
fn the_bas_examples_check_and_build() {
    let dir = tmp("examples");
    for name in ["gpio/parpadeo", "adc/sensor"] {
        let src = root().join(format!("examples/basic/{name}.bas"));
        let r = pyxpic(&root(), &["check", src.to_str().unwrap()]);
        assert!(r.status.success(), "{name}: {}", text(&r));
        let out = dir.join(format!("{name}.hex"));
        let r = pyxpic(&root(), &["build", src.to_str().unwrap(), "-o", out.to_str().unwrap()]);
        assert!(r.status.success(), "{name}: {}", text(&r));
        assert!(std::fs::read_to_string(&out).unwrap().starts_with(':'));
    }
}

#[test]
fn a_basic_error_names_the_bas_file_and_line() {
    let dir = tmp("error");
    std::fs::write(dir.join("mal.bas"), "DEVICE PIC16F887\nCLOCK INTERNAL 4 MHZ\nb0 = 300\n").unwrap();
    let r = pyxpic(&dir, &["check", "mal.bas", "--devices-dir", root().join("devices").to_str().unwrap()]);
    assert_eq!(r.status.code(), Some(1), "{}", text(&r));
    assert!(text(&r).contains("mal.bas:3:6: error[PYB0040]"), "{}", text(&r));
}

#[test]
fn setfreq_changes_the_internal_clock_and_rejects_unsupported_rates() {
    let dir = tmp("setfreq");
    std::fs::write(dir.join("ok.bas"), "DEVICE PIC16F887\nSETFREQ M8\nmain:\n  GOTO main\n").unwrap();
    let r = pyxpic(&dir, &["check", "ok.bas", "--devices-dir", root().join("devices").to_str().unwrap()]);
    assert!(r.status.success(), "{}", text(&r));
    let r = pyxpic(&dir, &["build", "ok.bas", "-o", "ok.hex", "--devices-dir", root().join("devices").to_str().unwrap()]);
    assert!(r.status.success() && dir.join("ok.hex").is_file(), "{}", text(&r));

    std::fs::write(dir.join("bad.bas"), "DEVICE PIC16F887\nSETFREQ M20\nmain:\n  GOTO main\n").unwrap();
    let r = pyxpic(&dir, &["check", "bad.bas", "--devices-dir", root().join("devices").to_str().unwrap()]);
    assert_eq!(r.status.code(), Some(1), "{}", text(&r));
    assert!(text(&r).contains("PYB") || text(&r).contains("PYP2194"), "{}", text(&r));

    std::fs::write(dir.join("external.bas"), "DEVICE PIC16F887\nSETFREQ EM16\nmain:\n  GOTO main\n").unwrap();
    let r = pyxpic(&dir, &["check", "external.bas", "--devices-dir", root().join("devices").to_str().unwrap()]);
    assert!(r.status.success(), "{}", text(&r));
    let r = pyxpic(&dir, &["build", "external.bas", "-o", "external.hex", "--devices-dir", root().join("devices").to_str().unwrap()]);
    assert!(r.status.success() && dir.join("external.hex").is_file(), "{}", text(&r));

    std::fs::write(dir.join("too-fast.bas"), "DEVICE PIC16F887\nSETFREQ EM32\nmain:\n  GOTO main\n").unwrap();
    let r = pyxpic(&dir, &["check", "too-fast.bas", "--devices-dir", root().join("devices").to_str().unwrap()]);
    assert_eq!(r.status.code(), Some(1), "{}", text(&r));
    assert!(text(&r).contains("PYP2194") || text(&r).contains("20 MHz"), "{}", text(&r));
}

#[test]
fn a_project_can_use_a_bas_main_and_clean_removes_its_hex() {
    let dir = tmp("project");
    std::fs::write(dir.join("main.bas"), std::fs::read_to_string(root().join("examples/basic/gpio/parpadeo.bas")).unwrap()).unwrap();
    std::fs::write(
        dir.join("pyxpic.toml"),
        format!(
            "[project]\nname = \"b\"\nmain = \"main.bas\"\ndevices_dir = {:?}\n\n[target.x]\ndevice = \"PIC16F887\"\noutput = \"build/b.hex\"\n",
            root().join("devices").to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/")
        ),
    )
    .unwrap();
    let r = pyxpic(&dir, &["build"]);
    assert!(r.status.success(), "{}", text(&r));
    assert!(dir.join("build/b.hex").is_file());
    let r = pyxpic(&dir, &["project", "check"]);
    assert!(r.status.success(), "{}", text(&r));
    let r = pyxpic(&dir, &["clean"]);
    assert!(r.status.success() && !dir.join("build/b.hex").exists(), "{}", text(&r));
    // sin .py a la vista: el programa .bas es lo que `clean programa.bas` limpia
    std::fs::write(dir.join("solo.hex"), ":00000001FF\n").unwrap();
    let r = pyxpic(&dir, &["clean", "solo.bas", "--project", dir.join("pyxpic.toml").to_str().unwrap(), "-o", "solo.hex"]);
    assert!(r.status.success() && !dir.join("solo.hex").exists(), "{}", text(&r));
}
