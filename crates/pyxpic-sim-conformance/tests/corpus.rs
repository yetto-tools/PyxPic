//! El corpus de programas del compilador (`corpus/*.py`, sacado de las pruebas del simulador viejo) corre en **los dos motores** a través de `SimApi`:
//! el simulador congelado y el motor nuevo con su `Pic14Adapter`. Tienen que terminar en el mismo ciclo y dejar la misma RAM de propósito general.
//!
//! Los programas que el compilador rechaza (esas pruebas esperaban el error) o que no terminan en el presupuesto se saltan y se cuentan.

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_frontend::{analyze, TargetProfile};
use pyxpic_ir::{lower, verify};
use pyxpic_pic14::sim::Sim;
use pyxpic_pic14::{compile, Options};
use pyxpic_sim::adapter::Pic14Adapter;
use pyxpic_sim::{Fill, System};
use pyxpic_simapi::SimApi;

/// Rangos de RAM de propósito general del PIC16F887 (sin la zona común, que se refleja).
const GPR: [(usize, usize); 4] = [(0x20, 0x6F), (0xA0, 0xEF), (0x120, 0x16F), (0x1A0, 0x1EF)];

fn engine_new(img: &pyxpic_pic14::hex::Image) -> Pic14Adapter {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap();
    let sim = SimRegisters::load(&dir).unwrap();
    let e = ElectricalSpec::load(&dir).unwrap();
    let mut sys = System::new_with(&pack, &sim, Some(&e), Fill::Zero).unwrap();
    sys.load_words(img.iter());
    Pic14Adapter::new(sys)
}

/// Corre hasta `SLEEP` y devuelve (ciclos, RAM de propósito general), o `None` si no termina.
fn run<S: SimApi>(mut s: S) -> Option<(u64, Vec<u8>)> {
    if !s.run_until(2_000_000, |s| s.halted()) {
        return None;
    }
    let ram = GPR.iter().flat_map(|&(a, b)| (a..=b).map(|i| (i, 0u8))).map(|(i, _)| s.read(i)).collect();
    Some((s.cycles(), ram))
}

#[test]
fn the_compiler_corpus_gives_the_same_cycles_and_ram_on_both_engines() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("corpus");
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "py")).collect();
    files.sort();
    let (mut compared, mut rejected, mut unfinished) = (0, 0, 0);
    let mut diffs = Vec::new();
    let mut reasons: Vec<String> = Vec::new();
    for f in &files {
        let src = std::fs::read_to_string(f).unwrap();
        let r = analyze(&src, &TargetProfile::generic());
        let Some(p) = r.program else {
            rejected += 1;
            reasons.push(format!("{}: frontend: {}", f.file_name().unwrap().to_string_lossy(), r.diagnostics.render(&src, "t.py").lines().next().unwrap_or("")));
            continue;
        };
        let m = lower(&p);
        if verify(&m).is_err() {
            rejected += 1;
            continue;
        }
        let c = match compile(&m, &Options::default()) {
            Ok(c) => c,
            Err(e) => {
                rejected += 1;
                reasons.push(format!("{}: codegen: {e}", f.file_name().unwrap().to_string_lossy()));
                continue;
            }
        };
        let old = run(Sim::new(&c.image));
        let new = run(engine_new(&c.image));
        match (old, new) {
            (Some(o), Some(n)) => {
                compared += 1;
                let name = f.file_name().unwrap().to_string_lossy().to_string();
                if o.0 != n.0 {
                    diffs.push(format!("{name}: ciclos viejo {} / nuevo {}", o.0, n.0));
                } else if o.1 != n.1 {
                    let at = o.1.iter().zip(&n.1).position(|(a, b)| a != b).unwrap();
                    diffs.push(format!("{name}: RAM distinta en el byte {at} del GPR: viejo {:#04x} / nuevo {:#04x}", o.1[at], n.1[at]));
                }
            }
            (None, None) => unfinished += 1,
            (o, n) => diffs.push(format!("{}: termina en uno solo (viejo {}, nuevo {})", f.display(), o.is_some(), n.is_some())),
        }
    }
    println!("corpus: {} programas, {compared} comparados, {rejected} rechazados por el compilador, {unfinished} sin terminar en ninguno", files.len());
    if std::env::var("CORPUS_WHY").is_ok() {
        println!(
            "{}",
            reasons.join(
                "
"
            )
        );
    }
    assert!(compared >= 70, "el corpus debe comparar al menos 70 programas ({compared})");
    assert!(diffs.is_empty(), "{} diferencias:\n{}", diffs.len(), diffs.join("\n"));
}
