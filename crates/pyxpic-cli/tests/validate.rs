//! `pyxpic validate`: el recorrido C23 desde la CLI, con la ausencia de hardware visible y sin validaciones físicas aprobadas.

use std::path::PathBuf;
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn pyxpic(args: &[&str]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_pyxpic")).args(args).output().unwrap();
    (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

#[test]
fn c23_runs_from_the_cli_and_reports_the_missing_measurements_explicitly() {
    let json = std::env::temp_dir().join(format!("pyxpic-validate-{}.json", std::process::id()));
    let r = root();
    let (code, out) = pyxpic(&["validate", "run", "--test", "C23", "--root", r.to_str().unwrap(), "--json", json.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("[NOT_MEASURED] comparación física de VOH/VOL"), "{out}");
    assert!(out.contains("0 de 31"), "{out}");
    assert!(out.contains("Verificaciones de software: 5 de 5"), "{out}");
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&json).unwrap()).unwrap();
    assert_eq!(v["c23"]["physical"]["status"], "NOT_MEASURED");
    assert_eq!(v["physical"]["passed_with_independent_evidence"], 0);
    assert_eq!(v["physical"]["experiments_total"], 31);
    // regenerable: la misma entrada da el mismo informe
    let (_, again) = pyxpic(&["validate", "report", "--root", r.to_str().unwrap()]);
    assert_eq!(out, again);
    let (code, cov) = pyxpic(&["validate", "coverage", "--root", r.to_str().unwrap()]);
    assert_eq!(code, 0);
    assert!(cov.contains("con evidencia física independiente aprobada: 0"), "{cov}");
    let _ = std::fs::remove_file(json);
}

#[test]
fn unknown_experiments_and_subcommands_are_errors_not_passes() {
    let r = root();
    let (code, out) = pyxpic(&["validate", "run", "--test", "C99", "--root", r.to_str().unwrap()]);
    assert_eq!(code, 2, "{out}");
    let (code, _) = pyxpic(&["validate", "frobnicate", "--root", r.to_str().unwrap()]);
    assert_eq!(code, 2);
}
