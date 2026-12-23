//! V4: trazas, primer instante de divergencia, referencias analítica, ngspice y mdb. Las herramientas externas ausentes dan `UNSUPPORTED`, nunca `PASS`.
use std::path::{Path, PathBuf};

use pyxpic_validation::external::{self, analytic_rc, sim_rc, RC_TOL_VOLTS};
use pyxpic_validation::mdb::{self, first_mismatch, parse_evidence, script, Phase};
use pyxpic_validation::ngspice::{self, locate_exe, parse_wrdata, rc_netlist, Availability};
use pyxpic_validation::trace::{compare, compare_edges, Tolerance, Trace};
use pyxpic_validation::Status;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn ramp(name: &str, f: impl Fn(f64) -> f64) -> Trace {
    let t: Vec<f64> = (0..=100).map(|i| i as f64 * 1e-6).collect();
    let v = t.iter().map(|x| f(*x)).collect();
    Trace::new(name, "V", t, v).unwrap()
}

fn cmp(r: &Trace, g: &Trace, t: Tolerance) -> pyxpic_validation::trace::TraceDiff {
    compare(r, g, t).unwrap()
}

fn cmpe(r: &Trace, g: &Trace, th: f64, tol: f64) -> pyxpic_validation::trace::EdgeDiff {
    compare_edges(r, g, th, tol).unwrap()
}

const TOL: Tolerance = Tolerance { abs: 0.01, rel: 0.0 };

#[test]
fn a_trace_is_validated_and_interpolated() {
    assert!(Trace::new("x", "V", vec![], vec![]).is_err());
    assert!(Trace::new("x", "V", vec![0.0, 1.0], vec![0.0]).is_err());
    assert!(Trace::new("x", "V", vec![0.0, 0.0], vec![0.0, 1.0]).is_err(), "tiempos repetidos");
    assert!(Trace::new("x", "V", vec![1.0, 0.5], vec![0.0, 1.0]).is_err(), "tiempos decrecientes");
    assert!(Trace::new("x", "V", vec![0.0, 1.0], vec![0.0, f64::NAN]).is_err());
    let t = Trace::new("x", "V", vec![0.0, 2.0], vec![0.0, 4.0]).unwrap();
    assert_eq!(t.at(1.0), Some(2.0));
    assert_eq!(t.at(2.0), Some(4.0));
    assert_eq!(t.at(2.5), None);
    assert_eq!(t.at(-0.5), None);
}

#[test]
fn the_first_divergence_is_the_first_sample_out_of_tolerance_and_a_shift_is_not_hidden() {
    let reference = ramp("ref", |t| 5.0 * (1.0 - (-t / 20e-6).exp()));
    let same = cmp(&reference, &reference, TOL);
    assert_eq!((same.status, same.max_abs, same.first_divergence.clone()), (Status::Pass, 0.0, None));
    // un error que crece desde 40 µs: la primera divergencia es la primera muestra que excede 10 mV
    let drift = ramp("drift", |t| 5.0 * (1.0 - (-t / 20e-6).exp()) + if t >= 40e-6 { (t - 40e-6) * 1000.0 } else { 0.0 });
    let d = cmp(&reference, &drift, TOL);
    assert_eq!(d.status, Status::Fail);
    let first = d.first_divergence.unwrap();
    assert!((first.t - 51e-6).abs() < 1e-12, "{}", first.t); // (51−40) µs · 1000 V/s = 11 mV > 10 mV; a 50 µs hay exactamente 10 mV
    assert!((first.error - 0.011).abs() < 1e-9);
    // un retardo de 5 µs en toda la traza no se compensa: diverge
    let late = ramp("late", |t| 5.0 * (1.0 - (-(t - 5e-6).max(0.0) / 20e-6).exp()));
    assert_eq!(cmp(&reference, &late, TOL).status, Status::Fail);
    // muestras fuera del rango de la referencia: no se puede decidir
    let short = Trace::new("short", "V", reference.t[..=10].to_vec(), reference.v[..=10].to_vec()).unwrap();
    let u = cmp(&short, &reference, TOL);
    assert_eq!(u.status, Status::Inconclusive);
    assert_eq!(u.uncovered, 90);
    // la tolerancia relativa ensancha el margen con la magnitud
    let off = ramp("off", |t| 1.02 * 5.0 * (1.0 - (-t / 20e-6).exp()));
    assert_eq!(cmp(&reference, &off, Tolerance { abs: 0.0, rel: 0.01 }).status, Status::Fail);
    assert_eq!(cmp(&reference, &off, Tolerance { abs: 0.0, rel: 0.03 }).status, Status::Pass);
}

#[test]
fn missing_and_extra_edges_are_reported() {
    // una onda cuadrada que parte en bajo, sube a los `delay` y alterna cada `half`
    let sq = |half: f64, delay: f64, n: usize| {
        let t: Vec<f64> = (0..n).map(|i| i as f64 * 1e-7).collect();
        let v = t.iter().map(|x| if *x >= delay && (((x - delay) / half).floor() as i64) % 2 == 0 { 5.0 } else { 0.0 }).collect();
        Trace::new("sq", "V", t, v).unwrap()
    };
    let a = sq(10e-6, 5e-6, 400);
    assert_eq!(a.edges(2.5).len(), 4);
    assert_eq!(cmpe(&a, &a, 2.5, 1e-7).status, Status::Pass);
    // la segunda traza termina antes y pierde los últimos flancos
    let short = sq(10e-6, 5e-6, 250);
    let m = cmpe(&a, &short, 2.5, 1e-7);
    assert_eq!(m.status, Status::Fail);
    assert!(!m.missing.is_empty() && m.extra.is_empty(), "{m:?}");
    // la evaluada oscila el doble de rápido: flancos añadidos
    let fast = sq(5e-6, 5e-6, 400);
    assert!(!cmpe(&a, &fast, 2.5, 1e-7).extra.is_empty());
    // un retardo de 3 µs mayor que la tolerancia deja flancos perdidos y añadidos
    let late = sq(10e-6, 8e-6, 400);
    let l = cmpe(&a, &late, 2.5, 1e-6);
    assert_eq!(l.status, Status::Fail);
    assert!(!l.missing.is_empty() && !l.extra.is_empty());
    // dentro de la tolerancia se acepta y se informa el desplazamiento (no se oculta)
    let ok = cmpe(&a, &late, 2.5, 4e-6);
    assert_eq!(ok.status, Status::Pass);
    assert!((ok.max_shift_s - 3e-6).abs() < 2e-7, "{}", ok.max_shift_s);
}

#[test]
fn the_ngspice_adapter_builds_the_netlist_and_reads_wrdata_without_the_tool() {
    let n = rc_netlist(5.0, 10_000.0, 1.05e-9, 0.0, 4e-5, 2e-8, "out.dat");
    for want in ["V1 src 0 DC 5e0", "R1 src n 1e4", "C1 n 0 1.05e-9 IC=0e0", ".tran 2e-8 4e-5 UIC", "wrdata out.dat v(n)"] {
        assert!(n.contains(want), "falta `{want}` en\n{n}");
    }
    let t = parse_wrdata("v(n)", "time v(n)\n0.0e+00 0.0e+00\n1.0e-06 4.5e-01\n2.0e-06 8.6e-01\n").unwrap();
    assert_eq!((t.t.len(), t.v[1]), (3, 0.45));
    assert!(parse_wrdata("x", "0.0 abc\n").is_err());
    assert!(parse_wrdata("x", "0.0\n").is_err());
    assert!(parse_wrdata("x", "").is_err(), "sin datos");
    assert!(matches!(locate_exe("pyxpic-no-existe-ngspice"), Availability::Missing(_)));
    assert!(matches!(locate_exe("cargo"), Availability::Available { .. }), "un ejecutable presente se identifica");
}

#[test]
fn the_mdb_script_and_the_evidence_are_read_and_compared_register_by_register() {
    let phases = vec![
        Phase { label: "INIT".into(), stimuli: vec![], steps: 60, registers: vec![0x85, 0x86] },
        Phase { label: "RA0 ALTO".into(), stimuli: vec!["write pin RA0 high".into()], steps: 60, registers: vec![0x05, 0x06] },
    ];
    let s = script("PIC16F887", 4, "C:/x/c23.hex", &phases);
    for want in
        ["device PIC16F887", "hwtool sim", "set oscillator.frequency 4", "program C:/x/c23.hex", "reset MCLR", "echo === INIT", "stepi 60", "x /1xb 0x85", "write pin RA0 high", "x /1xb 0x6", "quit"]
    {
        assert!(s.contains(want), "falta `{want}`:\n{s}");
    }
    // la evidencia real de mdb que hay en el repositorio (PIC16F873A) se lee
    let text = std::fs::read_to_string(root().join("tests/mplab-x/evidencia-mdb-pic16f873a.txt")).unwrap();
    let ev = parse_evidence(&text).unwrap();
    assert_eq!(ev.len(), 4, "INIT, RA0 BAJO, RA0 ALTO y RA0 BAJO DE NUEVO");
    assert_eq!(ev[0].bytes, vec![0x3f, 0xfe, 0x06]);
    assert_eq!(ev[1].bytes, vec![0, 0]);
    assert_eq!(ev[2].bytes, vec![1, 1]);
    assert_eq!(ev[3].bytes, vec![0, 0]);
    assert!(parse_evidence("sin fases").is_err());
    assert!(parse_evidence("3f\n").is_err(), "una lectura antes de la primera fase");
    // el comparador encuentra la primera diferencia, fase y byte
    let mut got = ev.clone();
    assert_eq!(first_mismatch(&ev, &got).unwrap(), None);
    got[2].bytes[1] = 0;
    let m = first_mismatch(&ev, &got).unwrap().unwrap();
    assert_eq!((m.phase.as_str(), m.index, m.expected, m.got), ("RA0 ALTO", 1, 1, 0));
    got[0].bytes[2] = 0x07;
    assert!(first_mismatch(&ev, &got).unwrap().unwrap().phase.starts_with("INIT"), "la primera es la de la fase anterior");
    got.pop();
    assert!(first_mismatch(&ev, &got).is_err(), "fases distintas no se comparan");
    assert!(matches!(mdb::locate_exe("pyxpic-no-existe-mdb"), mdb::Availability::Missing(_)));
}

#[test]
fn the_rc_network_follows_the_closed_form_within_one_percent_of_the_step_and_a_wrong_reference_is_caught() {
    let dev = pyxpic_validation::c23::load_device(&root()).unwrap();
    let (trace, cx) = sim_rc(&dev, 2e-6, 20).unwrap();
    assert!((cx - 50e-12).abs() < 1e-12, "capacidad del pin {cx}");
    let good = cmp(&analytic_rc(&trace.t, cx, 1.0).unwrap(), &trace, Tolerance { abs: RC_TOL_VOLTS, rel: 0.0 });
    assert_eq!(good.status, Status::Pass, "{good:?}");
    assert!(good.max_abs < 0.02, "{}", good.max_abs);
    for scale in [0.5, 2.0] {
        let bad = cmp(&analytic_rc(&trace.t, cx, scale).unwrap(), &trace, Tolerance { abs: RC_TOL_VOLTS, rel: 0.0 });
        assert_eq!(bad.status, Status::Fail, "τ × {scale}");
        assert!(bad.first_divergence.unwrap().t <= 6e-6, "la divergencia aparece en los primeros microsegundos");
    }
}

#[test]
fn external_references_are_reported_apart_and_a_missing_tool_is_unsupported_never_a_pass() {
    let r = external::run(&root()).unwrap();
    let get = |id: &str| r.iter().find(|e| e.id == id).unwrap_or_else(|| panic!("falta {id}"));
    assert_eq!(get("N2-RC-analitica").status, Status::Pass);
    assert_eq!(get("N2-RC-control-negativo").status, Status::Pass);
    assert_eq!(get("N2-RC-analitica").kind, "analytic");
    let ng = get("N4-RC-ngspice");
    assert_eq!(ng.kind, "external-simulator");
    match ngspice::locate() {
        Availability::Missing(_) => assert_eq!(ng.status, Status::Unsupported, "{}", ng.detail),
        Availability::Available { .. } => {
            // con ngspice real el RC coincide y el control negativo (capacidad × 2) detecta la diferencia
            assert_eq!(ng.status, Status::Pass, "{ng:?}");
            assert_eq!(get("N4-RC-ngspice-control-negativo").status, Status::Pass);
            assert!(ng.reference.to_lowercase().contains("ngspice"));
        }
    }
    let md = get("N4-mdb-pic16f887-nucleo");
    if matches!(mdb::locate(), mdb::Availability::Missing(_)) && !root().join(external::MDB_EVIDENCE).exists() {
        assert_eq!(md.status, Status::Unsupported, "{md:?}");
    }
    // la evidencia de mdb existente no se presenta como una comparación aprobada
    assert_eq!(get("N4-mdb-pic16f873a").status, Status::Unsupported);
    // el informe las separa de lo físico
    let rep = pyxpic_validation::report::build(&root()).unwrap();
    assert_eq!(rep.json["physical"]["passed_with_independent_evidence"], 0);
    assert_eq!(rep.json["external_references"].as_array().unwrap().len(), r.len());
    assert!(rep.text.contains("Referencias independientes (aparte de las mediciones físicas)"));
}

#[test]
fn the_negative_control_fails_when_the_wrong_reference_is_not_detected() {
    let dev = pyxpic_validation::c23::load_device(&root()).unwrap();
    let (trace, cx) = sim_rc(&dev, 2e-6, 20).unwrap();
    assert_eq!(external::negative_control(&trace, cx, 2.0).status, Status::Pass);
    // con el factor 1 la «referencia equivocada» es la correcta: no se detecta nada y el control falla
    assert_eq!(external::negative_control(&trace, cx, 1.0).status, Status::Fail);
}

#[test]
fn tolerance_edges_polarity_and_reuse_are_exact() {
    let mk = |t: Vec<f64>, v: Vec<f64>| Trace::new("x", "V", t, v).unwrap();
    // el error exactamente igual a la tolerancia (valores representables) no es una divergencia
    let r = mk(vec![0.0, 1.0], vec![0.0, 0.0]);
    let g = mk(vec![0.0, 1.0], vec![0.0, 0.5]);
    assert_eq!(cmp(&r, &g, Tolerance { abs: 0.5, rel: 0.0 }).status, Status::Pass);
    assert_eq!(cmp(&r, &g, Tolerance { abs: 0.25, rel: 0.0 }).status, Status::Fail);
    // la tolerancia relativa usa la magnitud de la referencia, también si es negativa
    let rn = mk(vec![0.0, 1.0], vec![-4.0, -4.0]);
    let gn = mk(vec![0.0, 1.0], vec![-4.0, -3.5]);
    assert_eq!(cmp(&rn, &gn, Tolerance { abs: 0.0, rel: 0.25 }).status, Status::Pass);
    // un flanco de subida de la referencia no se empareja con uno de bajada del mismo instante
    let up = mk(vec![0.0, 1.0, 2.0], vec![0.0, 0.0, 5.0]);
    let down = mk(vec![0.0, 1.0, 2.0], vec![5.0, 5.0, 0.0]);
    let e = cmpe(&up, &down, 2.5, 0.5);
    assert_eq!((e.status, e.missing.len(), e.extra.len()), (Status::Fail, 1, 1));
    // un flanco evaluado no sirve para dos flancos de la referencia
    let two = mk(vec![0.0, 1.0, 2.0, 3.0, 4.0], vec![0.0, 5.0, 0.0, 5.0, 5.0]); // sube 0,5; baja 1,5; sube 2,5
    let one = mk(vec![0.0, 1.0, 2.0, 3.0, 4.0], vec![0.0, 0.0, 0.0, 5.0, 5.0]); // solo sube 2,5
    let e = cmpe(&two, &one, 2.5, 2.1);
    assert_eq!(e.status, Status::Fail);
    assert_eq!(e.missing.len(), 2, "{e:?}");
    // solo flancos añadidos también es un fallo
    let flat = mk(vec![0.0, 1.0, 2.0], vec![0.0, 0.0, 0.0]);
    let blip = mk(vec![0.0, 1.0, 2.0], vec![0.0, 5.0, 5.0]);
    let e = cmpe(&flat, &blip, 2.5, 0.5);
    assert_eq!((e.status, e.missing.len(), e.extra.len()), (Status::Fail, 0, 1));
}

#[test]
fn a_disturbance_between_the_samples_of_one_trace_is_seen_by_the_other_and_units_must_match() {
    // la referencia está muestreada cada 1 µs y trae un pulso de 0,5 V a los 10,5 µs; la evaluada cada 4 µs no lo ve, pero la referencia sí: se compara en las dos mallas
    let t: Vec<f64> = (0..=40).map(|i| i as f64 * 1e-6).collect();
    let mut v = vec![1.0; t.len()];
    v[10] = 1.5; // 10 µs
    let fine = Trace::new("fino", "V", t.clone(), v).unwrap();
    let coarse = Trace::new("grueso", "V", (0..=10).map(|i| i as f64 * 4e-6).collect(), vec![1.0; 11]).unwrap();
    let d = cmp(&fine, &coarse, TOL);
    assert_eq!(d.status, Status::Fail, "{d:?}");
    assert!((d.first_divergence.unwrap().t - 10e-6).abs() < 1e-12);
    // y al revés: la fina es la evaluada
    assert_eq!(cmp(&coarse, &fine, TOL).status, Status::Fail);
    // la perturbación es más corta que ambas mallas: no se puede ver y se dice (límite de resolución, no una falsa garantía)
    let blind = Trace::new("ciego", "V", t.clone(), vec![1.0; t.len()]).unwrap();
    assert_eq!(cmp(&blind, &coarse, TOL).status, Status::Pass);
    // un pulso estrecho resuelto por una malla fina de 0,1 µs dentro del intervalo se detecta aunque la otra sea de 5 µs
    let tf: Vec<f64> = (0..=500).map(|i| i as f64 * 1e-7).collect();
    let vf: Vec<f64> = tf.iter().map(|x| if (*x - 2.5e-6).abs() < 1.5e-7 { 3.0 } else { 0.0 }).collect();
    let pulse = Trace::new("pulso", "V", tf, vf).unwrap();
    let sparse = Trace::new("ralo", "V", vec![0.0, 5e-6, 10e-6, 15e-6, 20e-6, 25e-6, 30e-6, 35e-6, 40e-6, 45e-6, 50e-6], vec![0.0; 11]).unwrap();
    assert_eq!(cmp(&sparse, &pulse, TOL).status, Status::Fail);
    assert_eq!(cmp(&pulse, &sparse, TOL).status, Status::Fail);
    // la evaluada dura menos que la referencia: las muestras de la referencia sin contraparte dan INCONCLUSIVE
    let short = Trace::new("corto", "V", vec![0.0, 20e-6], vec![1.0, 1.0]).unwrap();
    let r = cmp(&coarse, &short, TOL);
    assert_eq!(r.status, Status::Inconclusive);
    assert!(r.uncovered >= 5, "{r:?}");
    // unidades incompatibles: no se compara
    let ma = Trace::new("corriente", "mA", t.clone(), vec![1.0; t.len()]).unwrap();
    assert!(compare(&blind, &ma, TOL).unwrap_err().contains("unidades incompatibles"));
    assert!(compare_edges(&blind, &ma, 0.5, 1e-6).is_err());
}

#[cfg(windows)]
fn fake_tool(name: &str, _unix: &str, win: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("pyxpic-fake-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{name}.cmd"));
    std::fs::write(&p, format!("@echo off\r\nif \"%1\"==\"--version\" (echo ngspice-99 falso & exit /b 0)\r\n{win}\r\n")).unwrap();
    p
}

#[cfg(not(windows))]
fn fake_tool(name: &str, unix: &str, _win: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("pyxpic-fake-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, format!("#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo ngspice-99 falso; exit 0; fi\n{unix}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

#[test]
fn an_installed_ngspice_that_fails_is_a_fail_not_unsupported() {
    use pyxpic_validation::external::ngspice_result_from;
    use pyxpic_validation::ngspice::{run_rc_with, RunError};
    let trace = Trace::new("sim", "V", vec![0.0, 1e-6], vec![0.0, 0.1]).unwrap();
    let go = |exe: &Path| run_rc_with(exe.to_str().unwrap(), 5.0, 1e4, 1e-9, 0.0, 1e-6, 1e-8);
    // ausente
    let missing = run_rc_with("pyxpic-no-existe-ngspice", 5.0, 1e4, 1e-9, 0.0, 1e-6, 1e-8);
    assert!(matches!(missing, Err(RunError::Missing(_))));
    assert_eq!(ngspice_result_from("x", "n".into(), missing, &trace).status, Status::Unsupported);
    // instalado y termina con error
    let bad = fake_tool("ng-falla", "echo 'Error: fallo' >&2; exit 3", "echo Error: fallo 1>&2 & exit /b 3");
    let r = go(&bad);
    assert!(matches!(r, Err(RunError::Failed(_))), "{r:?}");
    assert_eq!(ngspice_result_from("x", "n".into(), r, &trace).status, Status::Fail);
    // instalado, código 0 y sin archivo de resultados
    let empty = fake_tool("ng-vacio", "exit 0", "exit /b 0");
    let r = go(&empty);
    assert!(matches!(r, Err(RunError::Invalid(_))), "{r:?}");
    let res = ngspice_result_from("x", "n".into(), r, &trace);
    assert_eq!(res.status, Status::Fail);
    assert!(res.detail.contains("inválida"), "{}", res.detail);
    // salida que no es numérica
    let junk = fake_tool(
        "ng-basura",
        "f=$(grep -o 'wrdata [^ ]*' \"$2\" | cut -d' ' -f2); echo 'abc def' > \"$f\"; exit 0",
        "for /f \"tokens=2\" %%a in ('findstr wrdata %2') do >%%a echo abc def\r\nexit /b 0",
    );
    assert!(matches!(go(&junk), Err(RunError::Invalid(_))), "{:?}", go(&junk));
    // traza numérica válida pero que termina a la mitad de lo pedido: incompleta
    let half = fake_tool(
        "ng-media",
        "f=$(grep -o 'wrdata [^ ]*' \"$2\" | cut -d' ' -f2); printf '0 0\\n1e-7 0.1\\n' > \"$f\"; exit 0",
        "for /f \"tokens=2\" %%a in ('findstr wrdata %2') do (>%%a echo 0 0& >>%%a echo 1e-7 0.1)\r\nexit /b 0",
    );
    let r = run_rc_with(half.to_str().unwrap(), 5.0, 1e4, 1e-9, 0.0, 1e-6, 1e-8);
    match r {
        Err(RunError::Invalid(why)) => assert!(why.contains("incompleta"), "{why}"),
        other => panic!("{other:?}"),
    }
    // y si termina en lo pedido, se acepta
    let full = fake_tool(
        "ng-completo",
        "f=$(grep -o 'wrdata [^ ]*' \"$2\" | cut -d' ' -f2); printf '0 0\\n1e-6 0.1\\n' > \"$f\"; exit 0",
        "for /f \"tokens=2\" %%a in ('findstr wrdata %2') do (>%%a echo 0 0& >>%%a echo 1e-6 0.1)\r\nexit /b 0",
    );
    let (t, v) = run_rc_with(full.to_str().unwrap(), 5.0, 1e4, 1e-9, 0.0, 1e-6, 1e-8).unwrap();
    assert_eq!((t.t.len(), v.as_str()), (2, "ngspice-99 falso"));
}

#[test]
fn an_incomplete_ngspice_trace_and_a_good_one_are_classified() {
    use pyxpic_validation::external::ngspice_result_from;
    let trace = Trace::new("sim", "V", vec![0.0, 1e-6, 2e-6], vec![0.0, 1.0, 2.0]).unwrap();
    let same = (trace.clone(), "ngspice-99".to_string());
    assert_eq!(ngspice_result_from("x", "n".into(), Ok(same), &trace).status, Status::Pass);
    let off = (Trace::new("ref", "V", vec![0.0, 1e-6, 2e-6], vec![0.0, 1.0, 2.5]).unwrap(), "ngspice-99".to_string());
    let r = ngspice_result_from("x", "n".into(), Ok(off), &trace);
    assert_eq!(r.status, Status::Fail);
    assert!(r.detail.contains("primera divergencia a 2.00"), "{}", r.detail);
    let short = (Trace::new("ref", "V", vec![0.0, 1e-6], vec![0.0, 1.0]).unwrap(), "ngspice-99".to_string());
    assert_eq!(ngspice_result_from("x", "n".into(), Ok(short), &trace).status, Status::Inconclusive);
    let units = (Trace::new("ref", "mV", vec![0.0, 1e-6, 2e-6], vec![0.0, 1.0, 2.0]).unwrap(), "ngspice-99".to_string());
    assert_eq!(ngspice_result_from("x", "n".into(), Ok(units), &trace).status, Status::Fail);
}

#[test]
fn clipping_a_reference_keeps_the_span_and_never_invents_data() {
    let t = Trace::new("r", "V", vec![0.0, 1.0, 2.0, 3.0], vec![0.0, 10.0, 20.0, 30.0]).unwrap();
    let c = t.clip_end(1.5).unwrap();
    assert_eq!((c.t.clone(), c.v.clone()), (vec![0.0, 1.0, 1.5], vec![0.0, 10.0, 15.0]));
    assert_eq!(t.clip_end(3.0).unwrap().t, vec![0.0, 1.0, 2.0, 3.0]);
    assert!(t.clip_end(3.5).is_none(), "no llega: no se recorta ni se extrapola");
    let c = t.clip_start(0.5).unwrap();
    assert_eq!((c.t.clone(), c.v.clone()), (vec![0.5, 1.0, 2.0, 3.0], vec![5.0, 10.0, 20.0, 30.0]));
    assert!(t.clip_start(-1.0).is_none());
    // un margen de la referencia más allá del final del simulador no cuenta como falta de cobertura
    use pyxpic_validation::external::ngspice_result_from;
    let sim = Trace::new("sim", "V", vec![0.0, 1e-6, 2e-6], vec![0.0, 1.0, 2.0]).unwrap();
    let long = (Trace::new("ref", "V", vec![1e-9, 1e-6, 2e-6, 2.1e-6, 2.2e-6], vec![0.001, 1.0, 2.0, 2.1, 2.2]).unwrap(), "ngspice-99".to_string());
    assert_eq!(ngspice_result_from("x", "n".into(), Ok(long), &sim).status, Status::Pass);
}

#[test]
fn the_negative_control_only_passes_when_the_wrong_network_is_caught_with_a_located_divergence() {
    use pyxpic_validation::external::control_status;
    assert_eq!(control_status(Status::Fail, "2117 muestras, error máximo 1246 mV; primera divergencia a 0.22 µs"), Status::Pass);
    assert_eq!(control_status(Status::Fail, "ngspice está instalado y falló: x"), Status::Fail, "un fallo de la herramienta no demuestra nada");
    assert_eq!(control_status(Status::Pass, "coinciden"), Status::Fail, "si la red equivocada coincide el control no detecta nada");
    assert_eq!(control_status(Status::Unsupported, "sin ngspice"), Status::Unsupported);
    assert_eq!(control_status(Status::Inconclusive, "incompleta"), Status::Inconclusive);
}
