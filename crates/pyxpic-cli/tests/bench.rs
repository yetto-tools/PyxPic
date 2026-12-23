use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/bench")
}

fn run(montage: &Path, hex: &Path) -> Output {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    Command::new(env!("CARGO_BIN_EXE_pyxpic")).arg("bench").arg("run").arg(montage).arg("--hex").arg(hex).arg("--root").arg(root).output().unwrap()
}

#[test]
fn example_circuits_reproduce_the_saved_regressions_from_the_cli() {
    let dir = examples();
    let reference: Value = serde_json::from_slice(&std::fs::read(dir.join("referencias.json")).unwrap()).unwrap();
    for case in reference["cases"].as_array().unwrap() {
        let name = case["montage"].as_str().unwrap();
        let output = run(&dir.join(name), &dir.join(case["hex"].as_str().unwrap()));
        assert!(output.status.success(), "{name}: {}", String::from_utf8_lossy(&output.stderr));
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["origin"], reference["origin"]);
        assert_eq!(report["physical_validation"], reference["physical_validation"]);
        assert_eq!(report["sampling"]["resolution"], "instruction_end");
        let samples = report["samples"].as_array().unwrap();
        assert!(samples.windows(2).all(|w| w[0]["time_ps"].as_u64() < w[1]["time_ps"].as_u64()), "{name}");
        let last = samples.last().unwrap();
        let net = case["net"].as_str().unwrap();
        let volts = if case["quantity"] == "last" {
            last["voltage_v"][net].as_f64().unwrap()
        } else {
            samples.iter().filter(|s| s["time_ps"].as_u64().unwrap() >= 900_000_000).map(|s| s["voltage_v"][net].as_f64().unwrap()).reduce(f64::min).unwrap()
        };
        assert!((volts - case["volts"].as_f64().unwrap()).abs() <= case["tolerance_v"].as_f64().unwrap(), "{name}: {net} = {volts}");
        for (register, expected) in case["registers"].as_object().unwrap() {
            assert_eq!(&last["registers"][register], expected, "{name}: {register}");
        }
        let diagnostics = report["diagnostics"].as_array().unwrap();
        for kind in case["required"].as_array().unwrap() {
            assert!(diagnostics.iter().any(|d| d["kind"] == *kind), "{name}: falta {kind}");
        }
        for kind in case["forbidden"].as_array().unwrap() {
            assert!(!diagnostics.iter().any(|d| d["kind"] == *kind), "{name}: aviso inesperado {kind}");
        }
    }
}

#[test]
fn montage_with_an_unconnected_component_reference_is_rejected() {
    let dir = examples();
    let temp = std::env::temp_dir().join(format!("pyxpic-bench-test-{}.json", std::process::id()));
    let mut fixture: Value = serde_json::from_slice(&std::fs::read(dir.join("led-con-resistencia.json")).unwrap()).unwrap();
    fixture["parts"][0]["part"]["net"] = "RED_AUSENTE".into();
    std::fs::write(&temp, fixture.to_string()).unwrap();
    let output = run(&temp, &dir.join("led.hex"));
    std::fs::remove_file(&temp).unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("RED_AUSENTE"));
}

#[test]
fn the_bench_firmware_is_rebuilt_byte_for_byte_from_its_sources() {
    let dir = examples();
    let out = std::env::temp_dir().join(format!("pyxpic-bench-fw-{}", std::process::id()));
    std::fs::create_dir_all(&out).unwrap();
    for name in ["led", "i2c", "fuente"] {
        let hex = out.join(format!("{name}.hex"));
        let built = Command::new(env!("CARGO_BIN_EXE_pyxpic")).arg("asm").arg(dir.join("firmware").join(format!("{name}.s"))).arg("-Wl,-presetVec=0h").arg("-o").arg(&hex).output().unwrap();
        assert!(built.status.success(), "{name}: {}", String::from_utf8_lossy(&built.stderr));
        let norm = |p: &Path| std::fs::read_to_string(p).unwrap().replace("\r\n", "\n");
        assert_eq!(norm(&hex), norm(&dir.join(format!("{name}.hex"))), "{name}.hex no sale de firmware/{name}.s");
    }
}
