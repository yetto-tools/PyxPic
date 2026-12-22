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
    let same = compare(&reference, &reference, TOL);
    assert_eq!((same.status, same.max_abs, same.first_divergence.clone()), (Status::Pass, 0.0, None));
    // un error que crece desde 40 µs: la primera divergencia es la primera muestra que excede 10 mV
    let drift = ramp("drift", |t| 5.0 * (1.0 - (-t / 20e-6).exp()) + if t >= 40e-6 { (t - 40e-6) * 1000.0 } else { 0.0 });
    let d = compare(&reference, &drift, TOL);
    assert_eq!(d.status, Status::Fail);
    let first = d.first_divergence.unwrap();
    assert!((first.t - 51e-6).abs() < 1e-12, "{}", first.t); // (51−40) µs · 1000 V/s = 11 mV > 10 mV; a 50 µs hay exactamente 10 mV
    assert!((first.error - 0.011).abs() < 1e-9);
    // un retardo de 5 µs en toda la traza no se compensa: diverge
    let late = ramp("late", |t| 5.0 * (1.0 - (-(t - 5e-6).max(0.0) / 20e-6).exp()));
    assert_eq!(compare(&reference, &late, TOL).status, Status::Fail);
    // muestras fuera del rango de la referencia: no se puede decidir
    let short = Trace::new("short", "V", reference.t[..=10].to_vec(), reference.v[..=10].to_vec()).unwrap();
    let u = compare(&short, &reference, TOL);
    assert_eq!(u.status, Status::Inconclusive);
    assert_eq!(u.uncovered, 90);
    // la tolerancia relativa ensancha el margen con la magnitud
    let off = ramp("off", |t| 1.02 * 5.0 * (1.0 - (-t / 20e-6).exp()));
    assert_eq!(compare(&reference, &off, Tolerance { abs: 0.0, rel: 0.01 }).status, Status::Fail);
    assert_eq!(compare(&reference, &off, Tolerance { abs: 0.0, rel: 0.03 }).status, Status::Pass);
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
    assert_eq!(compare_edges(&a, &a, 2.5, 1e-7).status, Status::Pass);
    // la segunda traza termina antes y pierde los últimos flancos
    let short = sq(10e-6, 5e-6, 250);
    let m = compare_edges(&a, &short, 2.5, 1e-7);
    assert_eq!(m.status, Status::Fail);
    assert!(!m.missing.is_empty() && m.extra.is_empty(), "{m:?}");
    // la evaluada oscila el doble de rápido: flancos añadidos
    let fast = sq(5e-6, 5e-6, 400);
    assert!(!compare_edges(&a, &fast, 2.5, 1e-7).extra.is_empty());
    // un retardo de 3 µs mayor que la tolerancia deja flancos perdidos y añadidos
    let late = sq(10e-6, 8e-6, 400);
    let l = compare_edges(&a, &late, 2.5, 1e-6);
    assert_eq!(l.status, Status::Fail);
    assert!(!l.missing.is_empty() && !l.extra.is_empty());
    // dentro de la tolerancia se acepta y se informa el desplazamiento (no se oculta)
    let ok = compare_edges(&a, &late, 2.5, 4e-6);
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
    for want in ["device PIC16F887", "hwtool sim", "set oscillator.frequency 4", "program C:/x/c23.hex", "reset MCLR", "echo === INIT", "stepi 60", "x /1xb 0x85", "write pin RA0 high", "x /1xb 0x6", "quit"] {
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
    let good = compare(&analytic_rc(&trace.t, cx, 1.0).unwrap(), &trace, Tolerance { abs: RC_TOL_VOLTS, rel: 0.0 });
    assert_eq!(good.status, Status::Pass, "{good:?}");
    assert!(good.max_abs < 0.02, "{}", good.max_abs);
    for scale in [0.5, 2.0] {
        let bad = compare(&analytic_rc(&trace.t, cx, scale).unwrap(), &trace, Tolerance { abs: RC_TOL_VOLTS, rel: 0.0 });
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
        Availability::Available { .. } => assert!(matches!(ng.status, Status::Pass | Status::Fail | Status::Inconclusive), "{:?}", ng),
    }
    let md = get("N4-mdb-disponible");
    if matches!(mdb::locate(), mdb::Availability::Missing(_)) {
        assert_eq!(md.status, Status::Unsupported);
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
    assert_eq!(compare(&r, &g, Tolerance { abs: 0.5, rel: 0.0 }).status, Status::Pass);
    assert_eq!(compare(&r, &g, Tolerance { abs: 0.25, rel: 0.0 }).status, Status::Fail);
    // la tolerancia relativa usa la magnitud de la referencia, también si es negativa
    let rn = mk(vec![0.0, 1.0], vec![-4.0, -4.0]);
    let gn = mk(vec![0.0, 1.0], vec![-4.0, -3.5]);
    assert_eq!(compare(&rn, &gn, Tolerance { abs: 0.0, rel: 0.25 }).status, Status::Pass);
    // un flanco de subida de la referencia no se empareja con uno de bajada del mismo instante
    let up = mk(vec![0.0, 1.0, 2.0], vec![0.0, 0.0, 5.0]);
    let down = mk(vec![0.0, 1.0, 2.0], vec![5.0, 5.0, 0.0]);
    let e = compare_edges(&up, &down, 2.5, 0.5);
    assert_eq!((e.status, e.missing.len(), e.extra.len()), (Status::Fail, 1, 1));
    // un flanco evaluado no sirve para dos flancos de la referencia
    let two = mk(vec![0.0, 1.0, 2.0, 3.0, 4.0], vec![0.0, 5.0, 0.0, 5.0, 5.0]); // sube 0,5; baja 1,5; sube 2,5
    let one = mk(vec![0.0, 1.0, 2.0, 3.0, 4.0], vec![0.0, 0.0, 0.0, 5.0, 5.0]); // solo sube 2,5
    let e = compare_edges(&two, &one, 2.5, 2.1);
    assert_eq!(e.status, Status::Fail);
    assert_eq!(e.missing.len(), 2, "{e:?}");
    // solo flancos añadidos también es un fallo
    let flat = mk(vec![0.0, 1.0, 2.0], vec![0.0, 0.0, 0.0]);
    let blip = mk(vec![0.0, 1.0, 2.0], vec![0.0, 5.0, 5.0]);
    let e = compare_edges(&flat, &blip, 2.5, 0.5);
    assert_eq!((e.status, e.missing.len(), e.extra.len()), (Status::Fail, 0, 1));
}
