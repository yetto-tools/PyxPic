//! El caso del PIC16F887 para MPLAB X SIM: HEX determinista, guion, lo que da el simulador de PyxPic y el ejecutor de `mdb`. Estas pruebas no sustituyen a MPLAB X: la
//! «evidencia» que fabrican es un control del comparador, nunca una comparación con el simulador de Microchip.
use std::path::{Path, PathBuf};
use std::time::Duration;

use pyxpic_validation::c23::load_device;
use pyxpic_validation::hex::{parse_hex, sha256_hex, write_hex};
use pyxpic_validation::mdb::*;
use pyxpic_validation::Status;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn raw_from(sections: &[Section]) -> String {
    sections.iter().map(|s| format!("/*=== {}*/\nStop at\n{}", s.label, s.bytes.iter().map(|b| format!("{b:02x}   \n")).collect::<String>())).collect()
}

#[test]
fn the_hex_writer_round_trips_and_is_deterministic() {
    let w = case_words();
    let hex = case_hex();
    assert_eq!(hex, write_hex(&w));
    assert_eq!(parse_hex(&hex).unwrap().iter().copied().collect::<std::collections::BTreeMap<_, _>>(), w.iter().copied().collect(), "ida y vuelta, con la configuración en 0x2007/0x2008");
    assert!(hex.ends_with(":00000001FF\n"));
    // el HEX del caso es un artefacto fijo: la evidencia de otro equipo se liga a este SHA-256. Cambiar el programa o el formato de los registros obliga a rehacer la evidencia.
    assert_eq!(sha256_hex(hex.as_bytes()), "67fbbad82413c686bb350c831f4d732aabc45968c558e5af3841ff482f3d1170");
    assert!(hex.lines().any(|l| l.starts_with(":10")), "registros de 16 bytes de datos (8 palabras)");
    assert!(hex.lines().all(|l| &l[1..3] <= "10"), "ningún registro pasa de 16 bytes");
    assert!(hex.lines().all(|l| l.starts_with(':')));
    // con segmentos altos y huecos
    let words = vec![(0u32, 0x1234u16), (1, 0x3FFF), (5, 0x0001), (0x9000, 0x2ABC)];
    assert_eq!(parse_hex(&write_hex(&words)).unwrap(), words);
    assert_eq!(sha256_hex(hex.as_bytes()).len(), 64);
}

#[test]
fn the_simulator_gives_the_values_the_program_implies() {
    let dev = load_device(&root()).unwrap();
    let s = sim_sections(&dev, &case_words(), &case_phases()).unwrap();
    // orden de lecturas: 0x20 0x21 0x22 0x23 0x24 TMR0 STATUS INTCON OPTION_REG
    assert_eq!(s[0].bytes[..4], [5, 0, 8, 0xFF], "5, sin interrupciones, 5+3 y 8-9");
    assert_eq!(s[0].bytes[6] & 0x01, 0, "SUBWF con préstamo: C = 0");
    assert_eq!(s[1].bytes[8], 0x80, "OPTION_REG");
    assert_eq!(s[1].bytes[7], 0x20, "INTCON: T0IE sin GIE");
    assert_eq!(s[4].bytes[1], 4, "cuatro interrupciones de Timer0 en ~1900 ciclos (una cada 512)");
    assert_eq!(s[5].bytes[1], 12, "y doce en ~6400 ciclos");
    assert_eq!(s[3].bytes[7], 0x24, "T0IF levantada con GIE aún en 0");
    assert_eq!(s[2].bytes[4], 200 - 100 / 2 + 1, "la cuenta atrás de la espera: 100 instrucciones después de salir de la configuración (2 por vuelta)");
}

#[test]
fn the_script_has_every_phase_and_the_reads_in_order() {
    let ph = case_phases();
    let s = case_script("C:/x/c.hex");
    assert!(s.starts_with("device PIC16F887\nhwtool sim\nset oscillator.frequency 4\nprogram C:/x/c.hex\nreset MCLR\n"));
    assert_eq!(s.matches("stepi").count(), ph.len());
    assert_eq!(s.matches("x /1xb").count(), ph.len() * 9);
    assert!(s.contains("echo === ALU (9 instrucciones)\nstepi 9\nx /1xb 0x20\n"));
    assert!(s.ends_with("quit\n"));
}

#[test]
fn comparing_evidence_reports_the_first_difference_and_refuses_a_foreign_hex() {
    let dev = load_device(&root()).unwrap();
    let sim = sim_sections(&dev, &case_words(), &case_phases()).unwrap();
    let meta = Meta { hex_sha256: sha256_hex(case_hex().as_bytes()), mplab_x: "v0.0 (prueba)".into(), dfp: "0.0 (prueba)".into(), tool: "falsa".into(), commit: String::new() };
    // control del comparador: una «evidencia» idéntica al simulador coincide
    let (st, d) = compare_evidence(&dev, &raw_from(&sim), &meta);
    assert_eq!(st, Status::Pass, "{d}");
    // un byte distinto: FAIL con la fase y el registro
    let mut bad = sim.clone();
    bad[3].bytes[5] ^= 1; // TMR0 de la cuarta fase
    let (st, d) = compare_evidence(&dev, &raw_from(&bad), &meta);
    assert_eq!(st, Status::Fail);
    assert!(d.contains("T0IF levantada") && d.contains("TMR0") && d.contains("v0.0"), "{d}");
    // otra diferencia anterior gana
    bad[1].bytes[7] ^= 0x04;
    assert!(compare_evidence(&dev, &raw_from(&bad), &meta).1.contains("Timer0 configurado"));
    // evidencia de otro HEX: no es comparable
    let other = Meta { hex_sha256: "00".repeat(32), ..meta.clone() };
    assert_eq!(compare_evidence(&dev, &raw_from(&sim), &other).0, Status::Inconclusive);
    // salida incompleta o ilegible: FAIL
    assert_eq!(compare_evidence(&dev, &raw_from(&sim[..3]), &meta).0, Status::Fail);
    assert_eq!(compare_evidence(&dev, "no es la salida de mdb", &meta).0, Status::Fail);
}

#[test]
fn the_metadata_must_say_who_produced_the_evidence() {
    let m = Meta { hex_sha256: "ab".into(), mplab_x: "v6.35".into(), dfp: "1.9.176".into(), tool: "C:/mdb.bat".into(), commit: "123".into() };
    assert_eq!(Meta::parse(&m.render()).unwrap(), m);
    assert!(Meta::parse("hex_sha256=ab\nmplab_x=v6.35\n").unwrap_err().contains("dfp"));
    assert!(Meta::parse("hex_sha256=ab\nmplab_x=v6\ndfp=1\nmalo=1\n").is_err());
    assert!(Meta::parse("sin igual\n").is_err());
    assert_eq!(version_from_path("C:\\Program Files\\Microchip\\MPLABX\\v6.35\\mplab_platform\\bin\\mdb.bat").as_deref(), Some("v6.35"));
    assert_eq!(version_from_path("/opt/microchip/mplabx/v6.20/mplab_platform/bin/mdb.sh").as_deref(), Some("v6.20"));
    assert_eq!(version_from_path("/usr/bin/mdb"), None);
}

#[cfg(windows)]
fn fake_mdb(name: &str, _unix: &str, body: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pyxpic-mdbfake-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{name}.cmd"));
    std::fs::write(&p, format!("@echo off\r\nif \"%1\"==\"--version\" exit /b 0\r\n{body}\r\n")).unwrap();
    p
}

#[cfg(not(windows))]
fn fake_mdb(name: &str, body: &str, _win: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("pyxpic-mdbfake-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, format!("#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then exit 0; fi\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

fn wd(n: &str) -> PathBuf {
    std::env::temp_dir().join(format!("pyxpic-mdbrun-{}-{n}", std::process::id()))
}

#[test]
fn the_runner_distinguishes_missing_failing_and_hanging_mdb() {
    // ausente
    assert!(matches!(run_case("pyxpic-no-existe-mdb", &wd("a"), Duration::from_secs(5), "x"), Err(RunError::Missing(_))));
    // instalado y termina con error
    let bad = fake_mdb("mdb-falla", "echo error de mdb; exit 4", "echo error de mdb\r\nexit /b 4");
    match run_case(bad.to_str().unwrap(), &wd("b"), Duration::from_secs(20), "x") {
        Err(RunError::Failed(why)) => assert!(why.contains("error de mdb"), "{why}"),
        other => panic!("{other:?}"),
    }
    // que no termina: se detiene por plazo
    let hang = fake_mdb("mdb-cuelga", "sleep 30", "ping -n 30 127.0.0.1 >nul");
    let t = std::time::Instant::now();
    match run_case(hang.to_str().unwrap(), &wd("c"), Duration::from_secs(1), "x") {
        Err(RunError::Failed(why)) => assert!(why.contains("no terminó"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(t.elapsed() < Duration::from_secs(15));
    // termina bien: devuelve la salida cruda y los metadatos con el SHA-256 del HEX que se le dio
    let ok = fake_mdb("mdb-bien", "echo '/*=== X*/'", "echo /*=== X*/\r\nexit /b 0");
    let (raw, meta) = run_case(ok.to_str().unwrap(), &wd("d"), Duration::from_secs(20), "1.2.3").unwrap();
    assert!(raw.contains("X"));
    assert_eq!(meta.hex_sha256, sha256_hex(case_hex().as_bytes()));
    assert_eq!(meta.dfp, "1.2.3");
    assert!(std::fs::read_to_string(wd("d").join("pic16f887-nucleo.mdb")).unwrap().contains("stepi 3000"));
    assert_eq!(std::fs::read_to_string(wd("d").join("pic16f887-nucleo.hex")).unwrap(), case_hex());
}
