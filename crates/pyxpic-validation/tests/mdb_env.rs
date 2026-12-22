//! `validate external` con un `mdb` instalado (falso) elegido por la variable `MDB`. Va en su propio archivo (su propio proceso) porque cambia el entorno.
use std::path::{Path, PathBuf};

use pyxpic_validation::external;
use pyxpic_validation::mdb::CASE_ID;
use pyxpic_validation::Status;

#[cfg(windows)]
fn fake(name: &str, _unix: &str, win: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pyxpic-mdbenv-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{name}.cmd"));
    std::fs::write(&p, format!("@echo off\r\nif \"%1\"==\"--version\" exit /b 0\r\n{win}\r\n")).unwrap();
    p
}

#[cfg(not(windows))]
fn fake(name: &str, unix: &str, _win: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("pyxpic-mdbenv-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, format!("#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then exit 0; fi\n{unix}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

fn case(root: &Path, out: &str) -> pyxpic_validation::external::ExtResult {
    let dir = std::env::temp_dir().join(format!("pyxpic-mdbenv-out-{}-{out}", std::process::id()));
    external::run_with(root, Some(&dir)).unwrap().into_iter().find(|e| e.id == CASE_ID).unwrap()
}

#[test]
fn an_installed_mdb_that_fails_or_leaves_unreadable_output_is_never_unsupported() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // instalado y termina con error → FAIL
    let bad = fake("falla", "echo error; exit 5", "echo error\r\nexit /b 5");
    std::env::set_var("MDB", &bad);
    std::env::remove_var("MDB_DFP_VERSION");
    let r = case(&root, "a");
    assert_eq!(r.status, Status::Fail, "{r:?}");
    assert!(r.detail.contains("instalado y falló"), "{}", r.detail);
    // instalado, termina bien con una salida que no es el caso, DFP declarado → FAIL (salida incompleta)
    let junk = fake("basura", "echo '/*=== X*/'", "echo /*=== X*/\r\nexit /b 0");
    std::env::set_var("MDB", &junk);
    std::env::set_var("MDB_DFP_VERSION", "1.2.3");
    let r = case(&root, "b");
    assert_eq!(r.status, Status::Fail, "{r:?}");
    assert!(r.detail.contains("incompleta") || r.detail.contains("no se pudo leer"), "{}", r.detail);
    // sin declarar el DFP no se puede registrar la evidencia: INCONCLUSIVE, nunca PASS
    std::env::remove_var("MDB_DFP_VERSION");
    let r = case(&root, "c");
    assert_eq!(r.status, Status::Inconclusive, "{r:?}");
    assert!(r.detail.contains("MDB_DFP_VERSION"));
}
