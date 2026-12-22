//! El informe de validación: JSON y texto legible, regenerables sin editar a mano.

use std::path::Path;

use serde_json::{json, Value};

use crate::c23::{self, C23Result};
use crate::Status;

/// Los experimentos del plan (C20–C50) con su título; el denominador de la cobertura sale de aquí, incluidos los pendientes.
pub const MANIFEST: &[(&str, &str)] = &[
    ("C20", "Arranque del LFINTOSC"),
    ("C21", "OSCTUNE"),
    ("C22", "ADC durante SLEEP"),
    ("C23", "GPIO bajo carga"),
    ("C24", "WDT y oscilador"),
    ("C25", "Autolazo"),
    ("C26", "Umbrales digitales"),
    ("C27", "Pull-up interno"),
    ("C28", "Capacidad y flancos GPIO"),
    ("C29", "BOR"),
    ("C30", "Encendido con rampa"),
    ("C31", "Desacoplo"),
    ("C32", "Alimentación parásita"),
    ("C33", "ADC e impedancia"),
    ("C34", "ADC y cambio de canal"),
    ("C35", "ADC con condensador externo"),
    ("C36", "Referencia variable"),
    ("C37", "UART con desviación de frecuencia"),
    ("C38", "I²C con cargas RC"),
    ("C39", "SPI con carga capacitiva"),
    ("C40", "PWM bajo carga"),
    ("C41", "Timer0 y Timer1"),
    ("C42", "Interrupciones"),
    ("C43", "Consumo frente a reloj"),
    ("C44", "Consumo en SLEEP"),
    ("C45", "Consumo por periférico"),
    ("C46", "Consumo durante reset"),
    ("C47", "Calentamiento normal"),
    ("C48", "Enfriamiento"),
    ("C49", "Carga pulsante"),
    ("C50", "Variabilidad"),
];

const DIRS: &[(&str, &str)] =
    &[("C20", "C20-lfintosc-arranque"), ("C21", "C21-osctune"), ("C22", "C22-adc-sleep"), ("C23", "C23-pines-voh-vol"), ("C24", "C24-wdt-oscilador"), ("C25", "C25-autolazo")];

/// El estado físico de una prueba sin comparador (todas salvo C23): sin capturas reales, `NOT_MEASURED`; con ellas, `UNSUPPORTED` hasta que exista su comparador.
fn other_physical(root: &Path, dir: &str) -> (Status, String) {
    let d = root.join("hardware/calibracion").join(dir).join("resultados");
    let mut real = 0;
    let mut bad = 0;
    if let Ok(rd) = std::fs::read_dir(&d) {
        for e in rd.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")) {
            match std::fs::read_to_string(e.path()).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()) {
                None => bad += 1,
                Some(v) if v.get("example").and_then(Value::as_bool) == Some(true) => {}
                Some(_) => real += 1,
            }
        }
    }
    if bad > 0 {
        (Status::Fail, format!("{bad} archivo(s) ilegibles o con JSON inválido"))
    } else if real > 0 {
        (Status::Unsupported, format!("{real} captura(s) real(es) sin comparador automático todavía (V5)"))
    } else {
        (Status::NotMeasured, "no hay capturas de banco (solo la plantilla)".into())
    }
}

pub struct Report {
    pub ext: Vec<crate::external::ExtResult>,
    pub json: Value,
    pub text: String,
    pub c23: C23Result,
}

pub fn build(root: &Path) -> Result<Report, String> {
    build_at(root, &root.join("hardware/calibracion/C23-pines-voh-vol/resultados"))
}

/// Como [`build`] con la carpeta de resultados de C23 indicada.
pub fn build_at(root: &Path, c23_results: &Path) -> Result<Report, String> {
    let c = c23::run_at(root, c23_results)?;
    let ext = crate::external::run(root)?;
    let sw: Vec<_> = c.checks.iter().filter(|k| k.origin == "software").collect();
    let sw_pass = sw.iter().filter(|k| k.status == Status::Pass).count();
    let mut exps = Vec::new();
    let mut physical_pass = 0;
    let mut text = String::new();
    for (id, title) in MANIFEST {
        let dir = DIRS.iter().find(|d| d.0 == *id).map(|d| d.1);
        let (st, why) = if *id == "C23" {
            (c.physical, c.physical_reason.clone())
        } else if let Some(d) = dir {
            other_physical(root, d)
        } else {
            (Status::NotMeasured, "protocolo por escribir; sin mediciones".into())
        };
        if st == Status::Pass {
            physical_pass += 1;
        }
        exps.push(json!({"id": id, "title": title, "physical": {"status": st.as_str(), "reason": why}}));
    }
    let total = MANIFEST.len();
    let not_measured = exps.iter().filter(|e| e["physical"]["status"] == "NOT_MEASURED").count();
    text.push_str("PyxPic · informe de validación (PIC16F887)\n\n");
    text.push_str(&format!("Verificaciones de software: {sw_pass} de {} correctas\n", sw.len()));
    text.push_str(&format!("Experimentos físicos con evidencia independiente aprobada: {physical_pass} de {total} (NOT_MEASURED: {not_measured})\n\n"));
    text.push_str("C23 · GPIO bajo carga\n");
    for k in &c.checks {
        text.push_str(&format!("  [{}] {} ({}, {}): {}\n", k.status, k.name, k.level, k.origin, k.detail));
    }
    if !c.points.is_empty() {
        let n = c.points.len() as f64;
        let abs: Vec<f64> = c.points.iter().map(|p| p.error_v.abs()).collect();
        text.push_str(&format!(
            "  error de tensión: media absoluta {:.1} mV, máximo {:.1} mV, {} puntos (tolerancia {:.0} mV)\n",
            abs.iter().sum::<f64>() / n * 1e3,
            abs.iter().cloned().fold(0.0, f64::max) * 1e3,
            c.points.len(),
            c23::TOL_VOLTS * 1e3
        ));
    }
    for (p, e) in &c.errors {
        text.push_str(&format!("  ERROR {}: {e}\n", p.display()));
    }
    text.push_str("\nReferencias independientes (aparte de las mediciones físicas)\n");
    for e in &ext {
        text.push_str(&format!("  [{}] {} ({}, {}; {}): {}\n", e.status, e.name, e.level, e.kind, e.reference, e.detail));
    }
    text.push_str("\nResto de experimentos: ver el JSON (estado por experimento).\n");
    let points: Vec<Value> = c.points.iter().map(|p| json!({"file": p.file.display().to_string(), "sample": p.sample, "level": if p.high {"high"} else {"low"}, "vdd_v": p.vdd, "r_ohm": p.r_ohm, "measured_v": p.measured_v, "simulated_v": p.simulated_v, "error_v": p.error_v, "origin": if p.origin == crate::measurement::Origin::Physical { "physical" } else { "synthetic" }, "estimated": p.extrapolated, "status": p.status.as_str()})).collect();
    let json = json!({
        "schema_version": 1,
        "device": "PIC16F887",
        "engine": "pyxpic-sim CircuitSim (modelo eléctrico del Device Pack)",
        "software_checks": {"total": sw.len(), "passed": sw_pass},
        "physical": {"experiments_total": total, "passed_with_independent_evidence": physical_pass, "not_measured": not_measured},
        "c23": {
            "checks": c.checks.iter().map(|k| json!({"name": k.name, "level": k.level, "origin": k.origin, "status": k.status.as_str(), "detail": k.detail})).collect::<Vec<_>>(),
            "physical": {"status": c.physical.as_str(), "reason": c.physical_reason, "calibration_files": c.calibration_files, "validation_files": c.validation_files, "synthetic_files": c.synthetic_files, "templates": c.templates, "fitted_curves": c.fitted, "tolerance_v": c23::TOL_VOLTS},
            "points": points,
            "errors": c.errors.iter().map(|(p, e)| json!({"file": p.display().to_string(), "error": e})).collect::<Vec<_>>(),
        },
        "external_references": ext.iter().map(|e| json!({"id": e.id, "name": e.name, "level": e.level, "kind": e.kind, "reference": e.reference, "status": e.status.as_str(), "detail": e.detail})).collect::<Vec<_>>(),
        "experiments": exps,
    });
    Ok(Report { ext, json, text, c23: c })
}

/// `pyxpic validate <run|compare|report|coverage> [--test C23] [--root DIR] [--json FILE]`. Devuelve el código de salida: 0 si no hay `FAIL`.
pub fn cli(args: &[String]) -> i32 {
    let mut root = std::path::PathBuf::from(".");
    let mut json_out = None;
    let mut test = None;
    let mut device: Option<String> = None;
    let mut out_dir: Option<std::path::PathBuf> = None;
    let mut cmd = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--root" => root = it.next().map(Into::into).unwrap_or(root),
            "--json" => json_out = it.next().cloned(),
            "--test" => test = it.next().cloned(),
            "--device" => device = it.next().cloned(),
            "--out" => out_dir = it.next().map(Into::into),
            c if cmd.is_none() => cmd = Some(c.to_string()),
            other => {
                eprintln!("argumento desconocido: {other}");
                return 2;
            }
        }
    }
    if let Some(d) = &device {
        let n = d.to_ascii_uppercase();
        if n.trim_start_matches("PIC") != "16F887" {
            eprintln!("{d}: este validador solo evalúa el PIC16F887; otro dispositivo necesita su propio perfil, referencias y resultados (V9)");
            return 2;
        }
    }
    if let Some(t) = &test {
        if t != "C23" {
            eprintln!("{t}: sin recorrido de extremo a extremo todavía (solo C23); estado: ver `pyxpic validate coverage`");
            return 2;
        }
    }
    if cmd.as_deref() == Some("mdb-export") {
        let Some(dir) = out_dir else {
            eprintln!("mdb-export necesita --out DIR");
            return 2;
        };
        return match export_mdb_case(&dir) {
            Ok(text) => {
                print!("{text}");
                0
            }
            Err(e) => {
                eprintln!("error: {e}");
                2
            }
        };
    }
    let rep = match build(&root) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("error: {e}");
            return 2;
        }
    };
    if let Some(p) = json_out {
        if let Err(e) = std::fs::write(&p, serde_json::to_string_pretty(&rep.json).unwrap() + "\n") {
            eprintln!("no se pudo escribir {p}: {e}");
            return 2;
        }
    }
    match cmd.as_deref() {
        Some("run" | "compare" | "report") | None => print!("{}", rep.text),
        Some("external") => {
            let ext = match &out_dir {
                Some(d) => crate::external::run_with(&root, Some(d)).unwrap_or_default(),
                None => rep.ext.clone(),
            };
            for e in &ext {
                println!("[{}] {} ({}, {}; {}): {}", e.status, e.name, e.level, e.kind, e.reference, e.detail);
            }
        }
        Some("coverage") => {
            let ph = &rep.json["physical"];
            println!("experimentos del manifiesto: {}", ph["experiments_total"]);
            println!("con evidencia física independiente aprobada: {}", ph["passed_with_independent_evidence"]);
            println!("NOT_MEASURED: {}", ph["not_measured"]);
            println!("verificaciones de software: {} de {}", rep.json["software_checks"]["passed"], rep.json["software_checks"]["total"]);
        }
        Some(other) => {
            eprintln!("subcomando desconocido: {other} (run, compare, report, external, coverage)");
            return 2;
        }
    }
    let failed = rep.json["experiments"].as_array().is_some_and(|e| e.iter().any(|x| x["physical"]["status"] == "FAIL"))
        || rep.c23.checks.iter().any(|k| k.status == Status::Fail)
        || rep.ext.iter().any(|e| e.status == Status::Fail);
    i32::from(failed)
}

/// Escribe el HEX y el guion del caso del PIC16F887 para ejecutarlos con `mdb` en otro equipo, y devuelve las instrucciones.
pub fn export_mdb_case(dir: &std::path::Path) -> Result<String, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let hex = crate::mdb::case_hex();
    let (hex_path, script_path) = (dir.join("pic16f887-nucleo.hex"), dir.join("pic16f887-nucleo.mdb"));
    std::fs::write(&hex_path, &hex).map_err(|e| e.to_string())?;
    std::fs::write(&script_path, crate::mdb::case_script(&hex_path.display().to_string().replace('\\', "/"))).map_err(|e| e.to_string())?;
    Ok(format!(
        "HEX: {}\nguion: {}\nSHA-256 del HEX: {}\n\nEn el equipo con MPLAB X: `mdb {}`, guardar la salida como {} y crear {} con\n  hex_sha256={}\n  mplab_x=<versión del IDE>\n  dfp=<versión del DFP>\n  tool=<ruta de mdb>\n  commit=<commit de PyxPic>\n",
        hex_path.display(),
        script_path.display(),
        crate::hex::sha256_hex(hex.as_bytes()),
        script_path.display(),
        crate::external::MDB_EVIDENCE,
        crate::external::MDB_META,
        crate::hex::sha256_hex(hex.as_bytes()),
    ))
}
