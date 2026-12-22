//! C23 de extremo a extremo y el comparador. Los datos de estas pruebas son **sintéticos**: ninguno es una medida del chip.
use std::path::{Path, PathBuf};
use std::process::Command;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::pin::PinSpec;
use pyxpic_validation::c23::{self, fit_curves, run_at, simulate_point};
use pyxpic_validation::decide;
use pyxpic_validation::measurement::{parse_c23, scan_c23, Point};
use pyxpic_validation::Status;
use serde_json::{json, Value};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn tmp(name: &str) -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!("pyxpic-validation-{name}-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn write(dir: &Path, name: &str, v: &Value) {
    std::fs::write(dir.join(name), serde_json::to_string_pretty(v).unwrap()).unwrap();
}

/// Los dos puntos sintéticos del plan: 4 900 Ω y 2 400 Ω de VDD = 5 V a RA0 dan VOL = 0,10 V (1 mA) y 0,20 V (2 mA).
fn synthetic_low(role: &str, sample: &str) -> Value {
    json!({"test": "C23", "role": role, "sample": sample, "chip": "SINTÉTICO", "date": "2026-12-22", "instrument": "sintético", "temp_c": 25, "u_volts": 0.01,
        "points": [
            {"level": "low", "r_ohm": 4900.0, "v_pin": 0.10, "vdd": 5.0},
            {"level": "low", "r_ohm": 2400.0, "v_pin": 0.20, "vdd": 5.0}]})
}

fn python() -> String {
    for exe in ["python3", "python"] {
        if Command::new(exe).arg("--version").output().is_ok_and(|o| o.status.success()) {
            return exe.into();
        }
    }
    panic!("no hay Python en el PATH: el recorrido medición → JSON → motor lo necesita (no se omite en silencio)");
}

/// El JSON que genera `aplicar.py` de verdad, escrito en `electrical.json` de un Device Pack temporal y cargado por `ElectricalSpec`.
fn generated_spec(input: &Value) -> (ElectricalSpec, Value) {
    let dir = tmp("aplicar");
    write(&dir, "c23.json", input);
    let out = Command::new(python()).arg(root().join("hardware/calibracion/aplicar.py")).arg(dir.join("c23.json")).output().unwrap();
    assert!(out.status.success(), "aplicar.py falló: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let frag: Value = serde_json::from_slice(&out.stdout).unwrap();
    let mut spec: Value = serde_json::from_str(&std::fs::read_to_string(root().join("devices/pic16f887/electrical.json")).unwrap()).unwrap();
    for (k, v) in frag.as_object().unwrap() {
        spec["curves"][k] = v.clone();
    }
    write(&dir, "electrical.json", &spec);
    (ElectricalSpec::load(&dir).unwrap(), frag)
}

#[test]
fn the_curve_python_generates_is_read_by_rust_in_amperes_and_gives_015_v_at_1_5_ma() {
    let (el, frag) = generated_spec(&synthetic_low("calibration", "S1"));
    // el JSON real: unidades explícitas, serie por VDD, puntos en A
    let c = &frag["dc.vol_vs_iol@5.00V"];
    assert_eq!(c["x"], "A");
    assert_eq!(c["y"], "V");
    assert_eq!(c["points"], json!([[0.001, 0.1], [0.002, 0.2]]));
    let p = PinSpec::from_spec(&el).unwrap();
    // el defecto histórico: se consultaba 0,0015 contra 1,0 y 2,0 (mA) y caía en el primer punto (0,10 V)
    assert!((p.driver_volts(false, 5.0, 1.5e-3) - 0.15).abs() < 1e-9, "{}", p.driver_volts(false, 5.0, 1.5e-3));
    assert!((p.driver_volts(false, 5.0, 2.0e-3) - 0.20).abs() < 1e-9);
}

#[test]
fn the_voh_curve_is_stored_as_a_drop_from_vdd_with_the_sign_of_the_current_explicit() {
    let input = json!({"test": "C23", "role": "calibration", "sample": "S1", "chip": "SINTÉTICO", "date": "2026-12-22", "instrument": "sintético", "temp_c": 25,
        "points": [{"level": "high", "r_ohm": 1000.0, "v_pin": 4.95, "vdd": 5.0}, {"level": "high", "r_ohm": 500.0, "v_pin": 4.90, "vdd": 5.0}]});
    let (el, frag) = generated_spec(&input);
    let c = &frag["dc.voh_vs_ioh@5.00V"];
    assert_eq!(c["y"], "V_below_VDD");
    let p = PinSpec::from_spec(&el).unwrap();
    // 1 kΩ: 4,95 mA y una caída de 0,05 V; 500 Ω: 9,8 mA y 0,10 V
    assert!((p.driver_volts(true, 5.0, 4.95e-3) - 4.95).abs() < 1e-6);
    assert!((p.driver_volts(true, 5.0, 9.8e-3) - 4.90).abs() < 1e-6);
}

#[test]
fn python_and_rust_fit_exactly_the_same_curves_and_repetitions_are_aggregated_by_median() {
    let mut input = synthetic_low("calibration", "S1");
    // tres repeticiones del primer punto: la mediana es 0,10 V aunque haya un valor extremo
    for v in [0.10, 0.10, 0.50] {
        input["points"].as_array_mut().unwrap().push(json!({"level": "low", "r_ohm": 4900.0, "v_pin": v, "vdd": 5.0}));
    }
    input["points"].as_array_mut().unwrap().push(json!({"level": "low", "r_ohm": 1000.0, "v_pin": 0.45, "vdd": 3.3}));
    input["points"].as_array_mut().unwrap().push(json!({"level": "low", "r_ohm": 500.0, "v_pin": 0.70, "vdd": 3.3}));
    let (_, frag) = generated_spec(&input);
    let f = parse_c23(Path::new("x.json"), &input).unwrap();
    let rust = fit_curves(&f.points, "x").unwrap();
    assert_eq!(rust.len(), frag.as_object().unwrap().len());
    for (k, c) in rust {
        let py = &frag[&k]["points"];
        assert!(py.is_array(), "Python no generó {k}");
        for (a, b) in c.points.iter().zip(py.as_array().unwrap()) {
            assert!((a[0] - b[0].as_f64().unwrap()).abs() < 1e-9 * a[0] && (a[1] - b[1].as_f64().unwrap()).abs() < 1e-6, "{k}: {a:?} contra {b}");
        }
    }
    assert!(frag.as_object().unwrap().keys().any(|k| k.ends_with("@3.30V")) && frag.as_object().unwrap().keys().any(|k| k.ends_with("@5.00V")), "una serie por VDD");
}

#[test]
fn aplicar_rejects_malformed_measurements_instead_of_writing_a_curve() {
    let dir = tmp("malo");
    for (name, mutate) in [
        ("nan", json!({"level": "low", "r_ohm": 1000.0, "v_pin": null, "vdd": 5.0})),
        ("resistencia cero", json!({"level": "low", "r_ohm": 0.0, "v_pin": 0.2, "vdd": 5.0})),
        ("nivel", json!({"level": "medio", "r_ohm": 1000.0, "v_pin": 0.2, "vdd": 5.0})),
    ] {
        let mut input = synthetic_low("calibration", "S1");
        input["points"].as_array_mut().unwrap().push(mutate);
        write(&dir, "c23.json", &input);
        let out = Command::new(python()).arg(root().join("hardware/calibracion/aplicar.py")).arg(dir.join("c23.json")).output().unwrap();
        assert!(!out.status.success(), "{name}: debía rechazarse");
    }
}

#[test]
fn a_calibrated_circuit_reproduces_the_synthetic_measurement_and_the_firmware_path_matches() {
    let dev = c23::load_device(&root()).unwrap();
    let dir = tmp("circuito");
    write(&dir, "cal.json", &synthetic_low("calibration", "S1"));
    let found = scan_c23(&dir);
    assert!(found.errors.is_empty(), "{:?}", found.errors);
    let (el, names) = c23::calibrated_spec(&dev, &[&found.files[0]]).unwrap();
    assert_eq!(names, vec!["dc.vol_vs_iol@5.00V".to_string()]);
    // la carga de 3 233,333 Ω: 1,5 mA y 0,15 V
    let r = 5.0 / 1.5e-3 - 100.0;
    let v = simulate_point(&dev, &el, 5.0, false, r).unwrap();
    assert!((v - 0.15).abs() < 0.005, "{v}");
    // sin la curva el resultado es otro: la curva llega a la red
    let v0 = simulate_point(&dev, &dev.el, 5.0, false, r).unwrap();
    assert!((v0 - v).abs() > 0.05, "{v0} contra {v}");
}

#[test]
fn only_templates_gives_not_measured_and_zero_physical_passes() {
    let r = c23::run(&root()).unwrap();
    assert_eq!(r.physical, Status::NotMeasured);
    assert_eq!((r.calibration_files, r.validation_files), (0, 0));
    assert!(r.templates >= 1 && r.errors.is_empty());
    let rep = pyxpic_validation::report::build(&root()).unwrap();
    assert_eq!(rep.json["physical"]["passed_with_independent_evidence"], 0);
    assert_eq!(rep.json["physical"]["experiments_total"], 31);
    assert_eq!(rep.json["physical"]["not_measured"], 31);
    for id in ["C20", "C21", "C22", "C23", "C24", "C25"] {
        let e = rep.json["experiments"].as_array().unwrap().iter().find(|e| e["id"] == id).unwrap();
        assert_eq!(e["physical"]["status"], "NOT_MEASURED", "{id}");
    }
    assert!(rep.text.contains("0 de 31"), "{}", rep.text);
    // todos los controles de software de C23 pasan
    assert!(r.checks.iter().filter(|c| c.origin == "software").all(|c| c.status == Status::Pass), "{:?}", r.checks);
}

#[test]
fn a_template_or_an_invalid_file_is_never_evidence() {
    let dir = tmp("invalidos");
    write(&dir, "plantilla.json", &json!({"example": true, "test": "C23"}));
    std::fs::write(dir.join("roto.json"), "{ no es json").unwrap();
    let mut sin_rol = synthetic_low("calibration", "S1");
    sin_rol.as_object_mut().unwrap().remove("role");
    write(&dir, "sin_rol.json", &sin_rol);
    let mut vacio = synthetic_low("calibration", "S2");
    vacio["points"] = json!([]);
    write(&dir, "vacio.json", &vacio);
    let mut nan = synthetic_low("calibration", "S3");
    nan["points"][0]["v_pin"] = json!(null);
    write(&dir, "nan.json", &nan);
    let mut fuera = synthetic_low("calibration", "S4");
    fuera["points"][0]["v_pin"] = json!(9.0);
    write(&dir, "fuera.json", &fuera);
    let mut sin_muestra = synthetic_low("calibration", "");
    sin_muestra["sample"] = json!("  ");
    write(&dir, "sin_muestra.json", &sin_muestra);
    let mut u_mal = synthetic_low("validation", "S5");
    u_mal["u_volts"] = json!(-1.0);
    write(&dir, "u_mal.json", &u_mal);
    let found = scan_c23(&dir);
    assert_eq!(found.templates.len(), 1);
    assert!(found.files.is_empty(), "{:?}", found.files);
    assert_eq!(found.errors.len(), 7, "{:?}", found.errors);
    let r = run_at(&root(), &dir).unwrap();
    assert_eq!(r.physical, Status::Fail, "un archivo inválido es un error, no una ausencia de datos");
}

#[test]
fn a_sample_cannot_both_calibrate_and_validate() {
    let dir = tmp("reuso");
    write(&dir, "a.json", &synthetic_low("calibration", "A"));
    write(&dir, "b.json", &synthetic_low("validation", "A"));
    let found = scan_c23(&dir);
    assert_eq!(found.errors.len(), 1, "{:?}", found.errors);
    assert!(found.errors[0].1.contains("rol contrario"));
    assert_eq!(found.files.len(), 1);
}

#[test]
fn calibration_data_without_a_reserved_sample_is_not_a_validation() {
    let dir = tmp("solo-cal");
    write(&dir, "a.json", &synthetic_low("calibration", "A"));
    let r = run_at(&root(), &dir).unwrap();
    assert_eq!(r.physical, Status::NotMeasured);
    assert!(r.physical_reason.contains("reservada"));
    assert_eq!((r.calibration_files, r.validation_files), (1, 0));
}

#[test]
fn the_comparator_passes_a_consistent_validation_fails_a_wrong_one_and_is_inconclusive_without_uncertainty() {
    let dir = tmp("comparador");
    write(&dir, "cal.json", &synthetic_low("calibration", "A"));
    // validación: otras cargas (3 233,333 Ω → 0,15 V) del mismo modelo, de otro ejemplar
    let ok = json!({"test": "C23", "role": "validation", "sample": "D", "chip": "SINTÉTICO", "date": "2026-12-22", "instrument": "sintético", "temp_c": 25, "u_volts": 0.01,
        "points": [{"level": "low", "r_ohm": 3233.333333, "v_pin": 0.15, "vdd": 5.0}]});
    write(&dir, "val.json", &ok);
    let r = run_at(&root(), &dir).unwrap();
    assert_eq!(r.physical, Status::Pass, "{:?}", r.points);
    assert_eq!(r.points.len(), 1);
    assert!(r.points[0].error_v.abs() < 0.01);
    // el chip real da 0,40 V: error de unos 250 mV, fuera de los 100 mV
    let mut bad = ok.clone();
    bad["points"][0]["v_pin"] = json!(0.40);
    write(&dir, "val.json", &bad);
    let r = run_at(&root(), &dir).unwrap();
    assert_eq!(r.physical, Status::Fail);
    assert!((r.points[0].error_v + 0.25).abs() < 0.01, "{}", r.points[0].error_v);
    // sin incertidumbre declarada no se acredita la precisión
    let mut no_u = ok.clone();
    no_u.as_object_mut().unwrap().remove("u_volts");
    write(&dir, "val.json", &no_u);
    assert_eq!(run_at(&root(), &dir).unwrap().physical, Status::Inconclusive);
    // una incertidumbre grande deja la medida en la zona intermedia
    let mut wide = ok;
    wide["u_volts"] = json!(0.095);
    wide["points"][0]["v_pin"] = json!(0.10);
    write(&dir, "val.json", &wide);
    assert_eq!(run_at(&root(), &dir).unwrap().physical, Status::Inconclusive);
}

#[test]
fn the_decision_rule_has_exact_boundaries() {
    let t = 0.1;
    assert_eq!(decide(0.05, Some(0.05), t), Status::Pass); // E + U = T
    assert_eq!(decide(0.0501, Some(0.05), t), Status::Inconclusive);
    assert_eq!(decide(0.75, Some(0.25), 0.5), Status::Inconclusive); // E − U = T exactamente (valores representables)
    assert_eq!(decide(0.7501, Some(0.25), 0.5), Status::Fail);
    assert_eq!(decide(0.15, Some(0.05), t), Status::Inconclusive);
    assert_eq!(decide(0.0, None, t), Status::Inconclusive);
    assert_eq!(decide(f64::NAN, Some(0.0), t), Status::Fail);
    assert_eq!(decide(0.0, Some(-1.0), t), Status::Fail);
}

#[test]
fn the_package_models_agree_with_the_loaded_device() {
    // el recorrido usa el Device Pack real del repositorio
    let dir = root().join("devices/pic16f887");
    assert!(DevicePack::load(&dir).is_ok() && SimRegisters::load(&dir).is_ok() && ElectricalSpec::load(&dir).is_ok());
    let p = Point { high: false, r_ohm: 1000.0, v_pin: 0.2, vdd: 5.0 };
    assert!(fit_curves(&[p], "x").unwrap().is_empty(), "con un solo punto no hay curva");
}

#[test]
fn a_voh_validation_is_compared_with_the_drop_from_vdd() {
    let dir = tmp("voh");
    let cal = json!({"test": "C23", "role": "calibration", "sample": "A", "chip": "SINTÉTICO", "date": "2026-12-22", "instrument": "sintético", "temp_c": 25, "u_volts": 0.01,
        "points": [{"level": "high", "r_ohm": 1000.0, "v_pin": 4.95, "vdd": 5.0}, {"level": "high", "r_ohm": 500.0, "v_pin": 4.90, "vdd": 5.0}]});
    write(&dir, "cal.json", &cal);
    // 100 Ω de resistencia secante → con 1 kΩ: V = 5·1000/1100 = 4,545 V... la serie sintética da 10 Ω secantes: 4,95 V con 1 kΩ y 4,90 con 500 Ω
    let mut val = cal.clone();
    val["role"] = json!("validation");
    val["sample"] = json!("D");
    val["points"] = json!([{"level": "high", "r_ohm": 750.0, "v_pin": 4.93, "vdd": 5.0}]);
    write(&dir, "val.json", &val);
    let r = run_at(&root(), &dir).unwrap();
    assert_eq!(r.physical, Status::Pass, "{:?}", r.points);
    assert!((r.points[0].simulated_v - 4.93).abs() < 0.02, "{}", r.points[0].simulated_v);
    // si el chip real diera 4,5 V con esa carga, el modelo falla por 430 mV
    val["points"][0]["v_pin"] = json!(4.5);
    write(&dir, "val.json", &val);
    assert_eq!(run_at(&root(), &dir).unwrap().physical, Status::Fail);
}
