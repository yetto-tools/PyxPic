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
    json!({"test": "C23", "device": "PIC16F887", "origin": "synthetic", "role": role, "sample": sample, "chip": "PIC16F887 SINTÉTICO", "date": "2026-12-22", "instrument": "sintético", "temp_c": 25, "u_volts": 0.01,
        "points": [
            {"level": "low", "r_ohm": 4900.0, "v_pin": 0.10, "vdd": 5.0},
            {"level": "low", "r_ohm": 2400.0, "v_pin": 0.20, "vdd": 5.0}]})
}

/// El estado de la comparación con capturas sintéticas (una comprobación de software, nunca evidencia física).
fn synth(r: &c23::C23Result) -> Status {
    let c = r.checks.iter().find(|c| c.name.starts_with("comparación con capturas sintéticas")).expect("sin comparación sintética");
    assert_eq!(c.origin, "software");
    assert_eq!(r.physical, Status::NotMeasured, "lo sintético no da un resultado físico: {}", r.physical_reason);
    c.status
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
    let input = json!({"test": "C23", "device": "PIC16F887", "origin": "synthetic", "role": "calibration", "sample": "S1", "chip": "PIC16F887 SINTÉTICO", "date": "2026-12-22", "instrument": "sintético", "temp_c": 25,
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
    assert_eq!(synth(&r), Status::NotMeasured);
    assert!(r.checks.iter().any(|c| c.detail.contains("reservada")), "{:?}", r.checks);
    assert_eq!((r.calibration_files, r.validation_files, r.synthetic_files), (0, 0, 1), "las sintéticas no cuentan como físicas");
}

#[test]
fn the_comparator_passes_a_consistent_validation_fails_a_wrong_one_and_is_inconclusive_without_uncertainty() {
    let dir = tmp("comparador");
    write(&dir, "cal.json", &synthetic_low("calibration", "A"));
    // validación: otras cargas (3 233,333 Ω → 0,15 V) del mismo modelo, de otro ejemplar
    let ok = json!({"test": "C23", "device": "PIC16F887", "origin": "synthetic", "role": "validation", "sample": "D", "chip": "PIC16F887 SINTÉTICO", "date": "2026-12-22", "instrument": "sintético", "temp_c": 25, "u_volts": 0.01,
        "points": [{"level": "low", "r_ohm": 3233.333333, "v_pin": 0.15, "vdd": 5.0}]});
    write(&dir, "val.json", &ok);
    let r = run_at(&root(), &dir).unwrap();
    assert_eq!(synth(&r), Status::Pass, "{:?}", r.points);
    assert_eq!(r.points.len(), 1);
    assert!(r.points[0].error_v.abs() < 0.01);
    // el chip real da 0,40 V: error de unos 250 mV, fuera de los 100 mV
    let mut bad = ok.clone();
    bad["points"][0]["v_pin"] = json!(0.40);
    write(&dir, "val.json", &bad);
    let r = run_at(&root(), &dir).unwrap();
    assert_eq!(synth(&r), Status::Fail);
    assert!((r.points[0].error_v + 0.25).abs() < 0.01, "{}", r.points[0].error_v);
    // sin incertidumbre declarada no se acredita la precisión
    let mut no_u = ok.clone();
    no_u.as_object_mut().unwrap().remove("u_volts");
    write(&dir, "val.json", &no_u);
    assert_eq!(synth(&run_at(&root(), &dir).unwrap()), Status::Inconclusive);
    // una incertidumbre grande deja la medida en la zona intermedia
    let mut wide = ok;
    wide["u_volts"] = json!(0.095);
    wide["points"][0]["v_pin"] = json!(0.10);
    write(&dir, "val.json", &wide);
    assert_eq!(synth(&run_at(&root(), &dir).unwrap()), Status::Inconclusive);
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
    let cal = json!({"test": "C23", "device": "PIC16F887", "origin": "synthetic", "role": "calibration", "sample": "A", "chip": "PIC16F887 SINTÉTICO", "date": "2026-12-22", "instrument": "sintético", "temp_c": 25, "u_volts": 0.01,
        "points": [{"level": "high", "r_ohm": 1000.0, "v_pin": 4.95, "vdd": 5.0}, {"level": "high", "r_ohm": 500.0, "v_pin": 4.90, "vdd": 5.0}]});
    write(&dir, "cal.json", &cal);
    // 100 Ω de resistencia secante → con 1 kΩ: V = 5·1000/1100 = 4,545 V... la serie sintética da 10 Ω secantes: 4,95 V con 1 kΩ y 4,90 con 500 Ω
    let mut val = cal.clone();
    val["role"] = json!("validation");
    val["sample"] = json!("D");
    val["points"] = json!([{"level": "high", "r_ohm": 750.0, "v_pin": 4.93, "vdd": 5.0}]);
    write(&dir, "val.json", &val);
    let r = run_at(&root(), &dir).unwrap();
    assert_eq!(synth(&r), Status::Pass, "{:?}", r.points);
    assert!((r.points[0].simulated_v - 4.93).abs() < 0.02, "{}", r.points[0].simulated_v);
    // si el chip real diera 4,5 V con esa carga, el modelo falla por 430 mV
    val["points"][0]["v_pin"] = json!(4.5);
    write(&dir, "val.json", &val);
    assert_eq!(synth(&run_at(&root(), &dir).unwrap()), Status::Fail);
}

// ------------------------------------------------------------------------------------------------ independencia de la evidencia

use pyxpic_validation::hex::{parse_hex, sha256_hex};

/// Un HEX de Intel (palabras de 14 bits, dirección de byte = 2 · palabra) con el programa equivalente de C23: el «firmware de la captura» de estas pruebas.
fn hex_text(words: &[(u32, u16)]) -> String {
    let rec = |addr: u32, ty: u8, data: &[u8]| {
        let mut b = vec![data.len() as u8, (addr >> 8) as u8, addr as u8, ty];
        b.extend_from_slice(data);
        let sum = b.iter().fold(0u8, |a, x| a.wrapping_add(*x));
        b.push(0u8.wrapping_sub(sum));
        format!(":{}\n", b.iter().map(|x| format!("{x:02X}")).collect::<String>())
    };
    let mut out = String::new();
    for (w, v) in words {
        out += &rec(w * 2, 0, &[*v as u8, (*v >> 8) as u8]);
    }
    out + &rec(0, 1, &[])
}

fn reference() -> (Vec<(u32, u16)>, String, String) {
    let text = hex_text(&c23::equivalent_words());
    let sha = sha256_hex(text.as_bytes());
    (parse_hex(&text).unwrap(), sha, text)
}

fn physical(role: &str, sample: &str, sha: &str, points: Value) -> Value {
    json!({"test": "C23", "device": "PIC16F887", "origin": "physical", "role": role, "sample": sample, "chip": "PIC16F887-I/P lote X", "date": "2026-12-22", "instrument": "DSO3D12", "temp_c": 25, "u_volts": 0.01,
        "firmware": {"file": "C23-pin-carga.hex", "sha256": sha}, "points": points})
}

#[test]
fn sha256_and_the_hex_parser_are_correct() {
    assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    let (words, _, text) = reference();
    assert_eq!(words, c23::equivalent_words().into_iter().collect::<Vec<_>>());
    assert!(parse_hex(&text.replacen("8316", "8416", 1)).is_err(), "suma de verificación");
    assert!(parse_hex("no es hex").is_err());
    assert!(parse_hex(":00000001FF\n").is_err(), "sin datos");
}

#[test]
fn a_capture_of_another_device_cannot_pass_or_calibrate_the_pic16f887() {
    let dir = tmp("otro-pic");
    let (_, sha, _) = reference();
    // la captura de un PIC16F527 con datos perfectamente consistentes
    for (device, chip) in [("PIC16F527", "PIC16F527-I/P"), ("PIC16F887", "PIC16F527-I/P"), ("PIC18F4550", "PIC16F887")] {
        let mut f = physical("validation", "X", &sha, json!([{"level": "low", "r_ohm": 3233.333333, "v_pin": 0.15, "vdd": 5.0}]));
        f["device"] = json!(device);
        f["chip"] = json!(chip);
        write(&dir, "x.json", &f);
        let found = scan_c23(&dir);
        assert!(found.files.is_empty(), "{device}/{chip}: {:?}", found.files);
        assert_eq!(found.errors.len(), 1, "{device}/{chip}");
        let r = run_at(&root(), &dir).unwrap();
        assert_eq!(r.physical, Status::Fail, "{device}/{chip}: {}", r.physical_reason);
        let rep = pyxpic_validation::report::build_at(&root(), &dir).unwrap();
        assert_eq!(rep.json["physical"]["passed_with_independent_evidence"], 0);
    }
    let mut sin = physical("validation", "X", &sha, json!([{"level": "low", "r_ohm": 1000.0, "v_pin": 0.2, "vdd": 5.0}]));
    sin.as_object_mut().unwrap().remove("device");
    write(&dir, "x.json", &sin);
    assert_eq!(scan_c23(&dir).errors.len(), 1, "sin `device` no hay trazabilidad");
}

#[test]
fn only_a_physical_capture_with_the_reference_firmware_can_give_a_physical_result() {
    let dir = tmp("fisico");
    let (words, sha, _) = reference();
    let hex = Some((words.clone(), sha.clone()));
    let cal = physical("calibration", "A", &sha, json!([{"level": "low", "r_ohm": 4900.0, "v_pin": 0.10, "vdd": 5.0}, {"level": "low", "r_ohm": 2400.0, "v_pin": 0.20, "vdd": 5.0}]));
    write(&dir, "cal.json", &cal);
    let val = physical("validation", "D", &sha, json!([{"level": "low", "r_ohm": 3233.333333, "v_pin": 0.15, "vdd": 5.0}]));
    write(&dir, "val.json", &val);
    let r = c23::run_with_hex(&root(), &dir, hex.clone()).unwrap();
    assert_eq!((r.physical, r.calibration_files, r.validation_files), (Status::Pass, 1, 1), "{} {:?}", r.physical_reason, r.points);
    assert!(r.points.iter().all(|p| p.origin == pyxpic_validation::measurement::Origin::Physical));
    // sin el HEX de referencia no se puede reproducir el montaje: no se concede nada
    let r = c23::run_with_hex(&root(), &dir, None).unwrap();
    assert_eq!(r.physical, Status::Inconclusive, "{}", r.physical_reason);
    // una captura hecha con otro firmware es otra cosa
    let mut other = val.clone();
    other["firmware"]["sha256"] = json!("0".repeat(64));
    write(&dir, "val.json", &other);
    let r = c23::run_with_hex(&root(), &dir, hex).unwrap();
    assert_eq!(r.physical, Status::Fail);
    assert!(r.physical_reason.contains("otro firmware"), "{}", r.physical_reason);
    // una captura física sin firmware identificado es inválida
    let mut nofw = val;
    nofw.as_object_mut().unwrap().remove("firmware");
    write(&dir, "val.json", &nofw);
    assert_eq!(scan_c23(&dir).errors.len(), 1);
    let mut badsha = nofw;
    badsha["firmware"] = json!({"file": "x.hex", "sha256": "xyz"});
    write(&dir, "val.json", &badsha);
    assert_eq!(scan_c23(&dir).errors.len(), 1);
}

#[test]
fn synthetic_captures_never_count_as_physical_evidence() {
    let dir = tmp("sintetico");
    write(&dir, "cal.json", &synthetic_low("calibration", "A"));
    let mut val = synthetic_low("validation", "D");
    val["points"] = json!([{"level": "low", "r_ohm": 3233.333333, "v_pin": 0.15, "vdd": 5.0}]);
    write(&dir, "val.json", &val);
    let (words, sha, _) = reference();
    let r = c23::run_with_hex(&root(), &dir, Some((words, sha))).unwrap();
    assert_eq!(synth(&r), Status::Pass, "la comparación sintética pasa como software");
    assert_eq!(r.physical, Status::NotMeasured);
    assert!(r.physical_reason.contains("sintética"), "{}", r.physical_reason);
    let rep = pyxpic_validation::report::build_at(&root(), &dir).unwrap();
    assert_eq!(rep.json["physical"]["passed_with_independent_evidence"], 0);
    assert_eq!(rep.json["c23"]["points"][0]["origin"], "synthetic");
}

#[test]
fn the_setup_is_the_c23_board_ra0_under_test_and_rb0_selects_the_level_with_the_real_firmware_when_available() {
    let dev = c23::load_device(&root()).unwrap();
    // RB0 a GND → RA0 sale 0 (VOL, carga a VDD); RB0 a VDD → RA0 sale 1 (VOH, carga a GND): lo decide el firmware, no el montaje de la prueba
    let (vol, _) = c23::simulate_full(&dev, &dev.el, 5.0, false, 2200.0, &c23::equivalent_words()).unwrap();
    let (voh, _) = c23::simulate_full(&dev, &dev.el, 5.0, true, 2200.0, &c23::equivalent_words()).unwrap();
    assert!(vol < 0.5 && voh > 4.5, "VOL {vol} VOH {voh}");
    // el HEX real del repositorio (archivo local, no versionado) da lo mismo que el programa equivalente
    match c23::reference_hex(&root()) {
        Some((real, _)) => {
            // la configuración del equivalente es la del HEX real
            for w in [0x2007u32, 0x2008] {
                let get = |v: &[(u32, u16)]| v.iter().find(|x| x.0 == w).map(|x| x.1);
                assert_eq!(get(&real), get(&c23::equivalent_words()), "palabra de configuración {w:#x}");
            }
            for (high, r) in [(false, 2200.0), (true, 2200.0), (false, 330.0), (true, 1000.0)] {
                let a = c23::simulate_full(&dev, &dev.el, 5.0, high, r, &real).unwrap().0;
                let b = c23::simulate_full(&dev, &dev.el, 5.0, high, r, &c23::equivalent_words()).unwrap().0;
                assert!((a - b).abs() < 1e-3, "HEX real {a} contra equivalente {b} ({high}, {r})");
            }
        }
        None => eprintln!("NOT_AVAILABLE: no está hardware/calibracion/_hex/C23-pin-carga.hex; el programa equivalente no se contrastó con el HEX real"),
    }
}

#[test]
fn a_negative_measured_voltage_is_compared_with_its_sign() {
    // el pin real leyó −0,05 V (offset del instrumento) y el simulador da ≈ 0,15 V: el error es +0,20 V (no 0,10 V, que saldría comparando valores absolutos)
    let dir = tmp("negativo");
    write(&dir, "cal.json", &synthetic_low("calibration", "A"));
    let mut val = synthetic_low("validation", "D");
    val["points"] = json!([{"level": "low", "r_ohm": 3233.333333, "v_pin": -0.05, "vdd": 5.0}]);
    val["u_volts"] = json!(0.0);
    write(&dir, "val.json", &val);
    let r = run_at(&root(), &dir).unwrap();
    assert!((r.points[0].error_v - 0.20).abs() < 0.01, "{}", r.points[0].error_v);
    assert_eq!(synth(&r), Status::Fail);
}

#[test]
fn a_point_beyond_the_measured_current_is_an_estimate_and_never_a_pass() {
    let dir = tmp("estimado");
    write(&dir, "cal.json", &synthetic_low("calibration", "A")); // medida hasta 2 mA
    let mut val = synthetic_low("validation", "D");
    // 500 Ω a 5 V: ≈ 8 mA, fuera de la curva; aunque el valor coincidiera, el resultado es una estimación
    let (dev, _) = (c23::load_device(&root()).unwrap(), 0);
    let found = {
        write(&dir, "tmp.json", &synthetic_low("calibration", "A"));
        scan_c23(&dir)
    };
    std::fs::remove_file(dir.join("tmp.json")).unwrap();
    let (el, _) = c23::calibrated_spec(&dev, &[&found.files[0]]).unwrap();
    let (sim, est) = c23::simulate_full(&dev, &el, 5.0, false, 500.0, &c23::equivalent_words()).unwrap();
    assert!(est, "debía trabajar fuera de lo medido");
    val["points"] = json!([{"level": "low", "r_ohm": 500.0, "v_pin": sim, "vdd": 5.0}]);
    write(&dir, "val.json", &val);
    let r = run_at(&root(), &dir).unwrap();
    assert!(r.points[0].extrapolated && r.points[0].error_v.abs() < 1e-3);
    assert_eq!(synth(&r), Status::Inconclusive, "estimado: no se acredita");
}

#[test]
fn aplicar_only_turns_physical_calibration_data_of_this_device_into_parameters() {
    let dir = tmp("aplicar-roles");
    let run = |input: &Value, write_flag: bool| {
        write(&dir, "c23.json", input);
        let mut c = Command::new(python());
        c.arg(root().join("hardware/calibracion/aplicar.py")).arg(dir.join("c23.json"));
        if write_flag {
            std::fs::copy(root().join("devices/pic16f887/electrical.json"), dir.join("electrical.json")).unwrap();
            c.arg("--write").arg(dir.join("electrical.json"));
        }
        c.output().unwrap()
    };
    let (_, sha, _) = reference();
    let pts = json!([{"level": "low", "r_ohm": 4900.0, "v_pin": 0.10, "vdd": 5.0}, {"level": "low", "r_ohm": 2400.0, "v_pin": 0.20, "vdd": 5.0}]);
    // un archivo de validación no genera parámetros ni con ni sin --write
    let val = physical("validation", "D", &sha, pts.clone());
    for w in [false, true] {
        let o = run(&val, w);
        assert!(!o.status.success(), "role validation (write={w}) debía rechazarse: {}", String::from_utf8_lossy(&o.stdout));
        assert!(String::from_utf8_lossy(&o.stdout).contains("calibration"));
    }
    assert!(!String::from_utf8_lossy(&std::fs::read(dir.join("electrical.json")).unwrap()).contains("MEDIDA C23"), "el catálogo no se contaminó");
    // lo sintético no se escribe en el catálogo
    let o = run(&synthetic_low("calibration", "A"), true);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stdout).contains("sintético"));
    // otro dispositivo
    let mut other = physical("calibration", "A", &sha, pts.clone());
    other["device"] = json!("PIC16F527");
    assert!(!run(&other, false).status.success());
    // sin origen
    let mut noorigin = physical("calibration", "A", &sha, pts.clone());
    noorigin.as_object_mut().unwrap().remove("origin");
    assert!(!run(&noorigin, false).status.success());
    // la calibración física válida sí genera, y la cita es una MEDIDA
    let ok = run(&physical("calibration", "A", &sha, pts), false);
    assert!(ok.status.success(), "{}", String::from_utf8_lossy(&ok.stdout));
    assert!(String::from_utf8_lossy(&ok.stdout).contains("MEDIDA C23"));
    // y lo sintético sin --write se cita como SINTÉTICO, nunca como MEDIDA
    let o = run(&synthetic_low("calibration", "A"), false);
    let t = String::from_utf8_lossy(&o.stdout).to_string();
    assert!(t.contains("SINTÉTICO C23") && !t.contains("MEDIDA C23"), "{t}");
}

#[test]
fn the_curves_already_in_the_device_packs_are_measurements_and_never_synthetic() {
    for entry in std::fs::read_dir(root().join("devices")).unwrap().flatten() {
        let p = entry.path().join("electrical.json");
        let Ok(text) = std::fs::read_to_string(&p) else { continue };
        let v: Value = serde_json::from_str(&text).unwrap();
        for (k, c) in v["curves"].as_object().into_iter().flatten() {
            if k.starts_with("dc.vol_vs_iol") || k.starts_with("dc.voh_vs_ioh") {
                let doc = c["cite"]["doc"].as_str().unwrap_or("");
                assert!(doc.starts_with("MEDIDA C23") && !doc.contains("SINTÉTICO"), "{}: la curva {k} cita {doc:?}", p.display());
            }
        }
    }
}
