//! Verificador de las medidas de calibración (`hardware/calibracion/C2x-*/resultados/*.json`).
//!
//! Cada prueba de banco produce un archivo; este verificador lo **valida contra el datasheet** y contra lo que el simulador **supone**, y falla con un mensaje que dice qué
//! corregir. Mientras no hay medidas (hoy) cada comprobación se verifica con datos sintéticos (para probar el propio verificador) y las pruebas sobre archivos reales
//! imprimen `NOT_MEASURED` y no prueban nada físico: que no haya datos **no es una validación**. El estado de cada experimento (y que haya cero validaciones físicas aprobadas)
//! lo informa `pyxpic validate` (crate `pyxpic-validation`), con las pruebas que lo fijan. En cuanto llega un archivo real se aplica solo.

use std::path::{Path, PathBuf};

use pyxpic_device::{Cite, DevicePack, ElectricalSpec, Param, SimRegisters};
use pyxpic_sim::{Fill, System};
use serde_json::{json, Value};

fn calibracion() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../hardware/calibracion")
}

/// Los resultados reales de una prueba (se ignoran las plantillas con `"example": true`).
fn results(test_dir: &str) -> Vec<(PathBuf, Value)> {
    let dir = calibracion().join(test_dir).join("resultados");
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "json") {
                let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
                if v.get("example").and_then(Value::as_bool) != Some(true) {
                    out.push((p, v));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn median(mut xs: Vec<f64>) -> f64 {
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = xs.len();
    if n % 2 == 1 {
        xs[n / 2]
    } else {
        (xs[n / 2 - 1] + xs[n / 2]) / 2.0
    }
}

fn num(v: &Value, k: &str) -> Result<f64, String> {
    v.get(k).and_then(Value::as_f64).ok_or_else(|| format!("falta el número `{k}`"))
}

// ------------------------------------------------------------------------------------------------ C20
/// Las latencias `L` (µs) de un resultado C20; validadas.
fn c20_latencies(r: &Value) -> Result<Vec<f64>, String> {
    let tcy = r.get("tcy_us").and_then(Value::as_f64).unwrap_or(4e6 / 31_000.0);
    if !(100.0..160.0).contains(&tcy) {
        return Err(format!("Tcy de {tcy} µs: a 31 kHz debe ser ≈129 µs (¿se midió con el reloj equivocado?)"));
    }
    let caps = r.get("captures").and_then(Value::as_array).ok_or("falta `captures`")?;
    if caps.len() < 5 {
        return Err(format!("solo {} capturas: hacen falta al menos 5 (10 recomendadas)", caps.len()));
    }
    let mut out = Vec::new();
    for c in caps {
        let l = match c.get("run").and_then(Value::as_str) {
            Some("A") => num(c, "wake_to_marker_us")? - 1.75 * tcy,
            Some("B") => num(c, "wake_to_first_clkout_us")? - 0.5 * tcy,
            other => return Err(format!("corrida desconocida {other:?}")),
        };
        if !(0.0..50_000.0).contains(&l) {
            return Err(format!("latencia de {l:.0} µs fuera de lo razonable (0 a 50 ms): revisar el cursor o la corrida"));
        }
        out.push(l);
    }
    Ok(out)
}

/// ¿El simulador, con `osc.lfintosc_start_us = l`, tarda lo medido en despertar? Devuelve los ciclos que tardó y los que debía.
fn c20_roundtrip(l_us: f64) -> (u64, u64) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap();
    let sim = SimRegisters::load(&dir).unwrap();
    let mut e = ElectricalSpec::load(&dir).unwrap();
    e.params
        .insert("osc.lfintosc_start_us".into(), Param { unit: "µs".into(), min: None, typ: Some(l_us), max: None, conditions: None, cite: Cite { doc: "MEDIDA C20".into(), page: 1, table: None } });
    // BSF INTE ; OSCCON <- 0x01 (31 kHz) ; SLEEP ; NOP ; GOTO $
    let mut p = vec![0x1400 | 4 << 7 | 0x0B, 0x1683, 0x3001, 0x0080 | 0x0F, 0x1283];
    p.extend(std::iter::repeat_n(0u16, 70));
    p.extend([0x0063, 0x0000]);
    let end = p.len();
    p.push(0x2800 | end as u16);
    let config = ((0x3FFF & !0x7) | 0x4) & !0x8;
    let mut sys = System::new_with(&pack, &sim, Some(&e), Fill::Zero).unwrap();
    sys.load_words(p.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, config)]));
    while !sys.cpu.halted {
        sys.step();
    }
    for _ in 0..50 {
        sys.step();
    }
    let (a, b) = sys.bus.bit_of("INTF").unwrap();
    sys.bus.hw_set(a, 1 << b, 1 << b);
    let from = sys.cpu.cycles;
    while sys.cpu.halted {
        sys.step();
    }
    let tcy_us = 4e6 / 31_000.0;
    ((sys.cpu.cycles - from), ((l_us / tcy_us).ceil() as u64).max(1))
}

#[test]
fn c20_the_checker_accepts_a_plausible_result_and_rejects_nonsense() {
    let good = json!({"tcy_us": 129.0, "captures": (0..6).map(|i| json!({"run":"A","wake_to_marker_us": 600.0 + i as f64 * 4.0})).collect::<Vec<_>>()});
    let l = c20_latencies(&good).unwrap();
    assert!((l[0] - (600.0 - 1.75 * 129.0)).abs() < 1e-9);
    assert!(c20_latencies(&json!({"captures": []})).unwrap_err().contains("al menos 5"));
    assert!(c20_latencies(&json!({"tcy_us": 8.0, "captures": [1,2,3,4,5]})).unwrap_err().contains("Tcy"));
    let bad = json!({"captures": (0..5).map(|_| json!({"run":"A","wake_to_marker_us": 9.0e6})).collect::<Vec<_>>()});
    assert!(c20_latencies(&bad).unwrap_err().contains("fuera de lo razonable"));
}

#[test]
fn c20_a_measured_latency_makes_the_simulator_wake_in_that_time() {
    for l in [100.0, 300.0, 1_000.0, 2_500.0] {
        let (got, expect) = c20_roundtrip(l);
        assert_eq!(got, expect, "latencia de {l} µs");
    }
}

#[test]
fn c20_real_measurements_if_present() {
    let files = results("C20-lfintosc-arranque");
    if files.is_empty() {
        eprintln!("C20: NOT_MEASURED (laguna L1 abierta: el arranque en frío del LFINTOSC sigue siendo un parámetro que falta)");
    }
    for (path, r) in files {
        let l = c20_latencies(&r).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let m = median(l.clone());
        let (got, expect) = c20_roundtrip(m);
        assert_eq!(got, expect, "{}: el simulador con L = {m:.0} µs no reproduce la latencia medida", path.display());
        eprintln!(
            "C20 {}: L = {m:.0} µs (mín {:.0}, máx {:.0}); ejecuta `aplicar.py` para llevarlo a electrical.json",
            path.display(),
            l.iter().cloned().fold(f64::MAX, f64::min),
            l.iter().cloned().fold(0.0, f64::max)
        );
    }
}

// ------------------------------------------------------------------------------------------------ C21
fn signed_tun(t: i64) -> i64 {
    if t >= 16 {
        t - 32
    } else {
        t
    }
}

fn c21_check(r: &Value) -> Result<(), String> {
    let pts = r.get("points").and_then(Value::as_array).ok_or("falta `points`")?;
    let mut v: Vec<(i64, f64)> = Vec::new();
    for p in pts {
        let t = p.get("osctune").and_then(Value::as_i64).filter(|t| (0..32).contains(t)).ok_or("osctune fuera de 0..31")?;
        let f: Vec<f64> = p.get("clkout_hz").and_then(Value::as_array).ok_or("falta clkout_hz")?.iter().filter_map(Value::as_f64).collect();
        if f.is_empty() {
            return Err(format!("TUN = {t}: sin lecturas"));
        }
        v.push((signed_tun(t), median(f)));
    }
    v.sort_by_key(|x| x.0);
    for w in v.windows(2) {
        if w[1].1 < w[0].1 * (1.0 - 5e-4) {
            return Err(format!("la frecuencia baja al subir TUN de {} a {}: {:.0} -> {:.0} Hz (curva no monótona: montaje o chip defectuoso)", w[0].0, w[1].0, w[0].1, w[1].1));
        }
    }
    if let Some(&(_, f0)) = v.iter().find(|x| x.0 == 0) {
        if !(0.95e6..=1.05e6).contains(&f0) {
            return Err(format!("con TUN = 0 CLKOUT debe ser ≈1 MHz (±5 %, OS08), no {f0:.0} Hz"));
        }
    }
    Ok(())
}

#[test]
fn c21_checker_requires_a_monotonic_curve() {
    let curve = |slope: f64| {
        let points: Vec<Value> = [0, 1, 8, 15, 16, 24, 31].iter().map(|&t| json!({"osctune": t, "clkout_hz": [1e6 * (1.0 + slope * signed_tun(t) as f64)]})).collect();
        json!({ "points": points })
    };
    assert!(c21_check(&curve(0.004)).is_ok());
    assert!(c21_check(&curve(-0.004)).unwrap_err().contains("no monótona"));
}

#[test]
fn c21_real_measurements_if_present() {
    let files = results("C21-osctune");
    if files.is_empty() {
        eprintln!("C21: NOT_MEASURED (laguna L3 abierta: OSCTUNE no se modela)");
    }
    for (p, r) in files {
        c21_check(&r).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    }
}

// ------------------------------------------------------------------------------------------------ C22
/// La suposición del simulador (`adc.rs`) sobre lo que ve el programa tras el aborto por SLEEP: GO sigue en 1 y no hay resultado ni ADIF.
fn c22_check(r: &Value) -> Result<(), String> {
    let events = r.get("events").and_then(Value::as_array).ok_or("falta `events`")?;
    if events.is_empty() {
        return Err("sin eventos".into());
    }
    for e in events {
        let sc = e.get("scenario").and_then(Value::as_i64).ok_or("falta scenario")?;
        let (adcon0, adresh, pir1) = (num(e, "adcon0")? as u8, num(e, "adresh")? as u8, num(e, "pir1")? as u8);
        let (go, adif, fresh) = (adcon0 & 2 != 0, pir1 & 0x40 != 0, adresh != 0x5A);
        match sc {
            1 if !go => return Err("escenario 1: el chip BORRA GO/DONE al abortar por SLEEP; el simulador lo deja en 1. Corregir `adc.rs` (on_sleep) y su aviso.".into()),
            1 if adif || fresh => return Err("escenario 1: el chip actualizó ADRES o puso ADIF tras abortar: el aborto no es tal. Revisar `adc.rs`.".into()),
            2 | 3 if !fresh || !adif => return Err(format!("escenario {sc}: con FRC la conversión debía terminar dormido (ADRES nuevo y ADIF = 1)")),
            4 if !fresh => return Err("escenario 4: tras abortar con GO = 0 y pedir otra conversión, el resultado debía actualizarse".into()),
            _ => {}
        }
    }
    Ok(())
}

#[test]
fn c22_checker_flags_what_contradicts_the_simulators_assumption() {
    let ev = |sc, adcon0, adresh, pir1| json!({"scenario": sc, "adcon0": adcon0, "adresh": adresh, "adresl": 0, "pir1": pir1});
    assert!(c22_check(&json!({"events": [ev(1, 0x43, 0x5A, 0), ev(2, 0xC1, 0x80, 0x40)]})).is_ok());
    assert!(c22_check(&json!({"events": [ev(1, 0x41, 0x5A, 0)]})).unwrap_err().contains("BORRA GO/DONE"));
    assert!(c22_check(&json!({"events": [ev(2, 0xC1, 0x5A, 0)]})).unwrap_err().contains("FRC"));
}

#[test]
fn c22_real_measurements_if_present() {
    let files = results("C22-adc-sleep");
    if files.is_empty() {
        eprintln!("C22: NOT_MEASURED (laguna L5b abierta: el estado de GO/DONE tras abortar por SLEEP no está en el datasheet)");
    }
    for (p, r) in files {
        c22_check(&r).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    }
}

// ------------------------------------------------------------------------------------------------ C23
fn c23_check(r: &Value) -> Result<(), String> {
    for p in r.get("points").and_then(Value::as_array).ok_or("falta `points`")? {
        let (rl, v, vdd) = (num(p, "r_ohm")?, num(p, "v_pin")?, num(p, "vdd")?);
        if !(-0.3..=vdd + 0.3).contains(&v) {
            return Err(format!("{v} V fuera de 0..VDD ({vdd} V): medida o montaje mal"));
        }
        // D080 y D090 se midieron a VDD = 4,5 V (DS40001291H p.245): solo se aplican a esa VDD (4,5 V ± 50 mV); a otra tensión el datasheet no da el límite y no se extiende
        let in_spec_vdd = (4.45..=4.55).contains(&vdd);
        match p.get("level").and_then(Value::as_str) {
            Some("high") => {
                let i = v / rl * 1e3; // mA que entrega
                if in_spec_vdd && i <= 3.0 && v < vdd - 0.7 {
                    return Err(format!("VOH = {v} V con {i:.1} mA y VDD = {vdd} V: el datasheet exige ≥ VDD − 0,7 V (D090)"));
                }
            }
            Some("low") => {
                let i = (vdd - v) / rl * 1e3; // mA que absorbe
                if in_spec_vdd && i <= 8.5 && v > 0.6 {
                    return Err(format!("VOL = {v} V con {i:.1} mA: el datasheet exige ≤ 0,6 V (D080)"));
                }
            }
            other => return Err(format!("nivel desconocido {other:?}")),
        }
    }
    Ok(())
}

#[test]
fn c23_checker_enforces_the_datasheet_points() {
    let ok = json!({"points": [{"level":"high","r_ohm":2200.0,"v_pin":4.3,"vdd":4.5}, {"level":"low","r_ohm":1000.0,"v_pin":0.2,"vdd":4.5}]});
    assert!(c23_check(&ok).is_ok());
    let bad_high = json!({"points": [{"level":"high","r_ohm":2200.0,"v_pin":3.5,"vdd":4.5}]});
    assert!(c23_check(&bad_high).unwrap_err().contains("D090"));
    let bad_low = json!({"points": [{"level":"low","r_ohm":1000.0,"v_pin":0.9,"vdd":4.5}]});
    assert!(c23_check(&bad_low).unwrap_err().contains("D080"));
    // a 5,0 V y a 3,3 V el datasheet no da D080/D090: el mismo punto no es una violación
    let at_5v = json!({"points": [{"level":"high","r_ohm":2200.0,"v_pin":3.5,"vdd":5.0}, {"level":"low","r_ohm":1000.0,"v_pin":0.9,"vdd":5.0}]});
    assert!(c23_check(&at_5v).is_ok());
    // a 3,3 V el datasheet no da D080/D090: el mismo punto no es una violación
    let low_vdd = json!({"points": [{"level":"high","r_ohm":2200.0,"v_pin":2.4,"vdd":3.3}, {"level":"low","r_ohm":330.0,"v_pin":0.9,"vdd":3.3}]});
    assert!(c23_check(&low_vdd).is_ok());
}

#[test]
fn c23_real_measurements_if_present() {
    let files = results("C23-pines-voh-vol");
    if files.is_empty() {
        eprintln!("C23: NOT_MEASURED (laguna L8 abierta: la curva VOH/VOL solo existe como dos puntos del datasheet)");
    }
    for (p, r) in files {
        c23_check(&r).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    }
}

// ------------------------------------------------------------------------------------------------ C24
fn c24_check(r: &Value) -> Result<(), String> {
    for c in r.get("chips").and_then(Value::as_array).ok_or("falta `chips`")? {
        for p in c.get("ra0_period_s").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_f64) {
            let twdt_ms = p / 2.0 * 1e3;
            if !(10.0..=29.0).contains(&twdt_ms) {
                return Err(format!("TWDT = {twdt_ms:.1} ms fuera de 10..29 ms (parámetro 31, p.253): chip defectuoso o medida mala"));
            }
        }
        for f in c.get("clkout_hz").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_f64) {
            if !(0.95e6..=1.05e6).contains(&f) {
                return Err(format!("CLKOUT = {f:.0} Hz: a 4 MHz debe estar en 1 MHz ± 5 % (OS08, p.250)"));
            }
        }
    }
    Ok(())
}

#[test]
fn c24_checker_enforces_the_datasheet_bands() {
    let ok = json!({"chips": [{"ra0_period_s": [0.033], "clkout_hz": [1.004e6]}]});
    assert!(c24_check(&ok).is_ok());
    assert!(c24_check(&json!({"chips": [{"ra0_period_s": [0.1]}]})).unwrap_err().contains("TWDT"));
    assert!(c24_check(&json!({"chips": [{"clkout_hz": [0.8e6]}]})).unwrap_err().contains("CLKOUT"));
}

#[test]
fn c24_real_measurements_if_present() {
    let files = results("C24-wdt-oscilador");
    if files.is_empty() {
        eprintln!("C24: NOT_MEASURED (laguna L9 abierta: la dispersión de TWDT y del HFINTOSC entre chips no está medida)");
    }
    for (p, r) in files {
        c24_check(&r).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    }
}

// ------------------------------------------------------------------------------------------------ C25
/// Los informes de C25 (id y datos) y lo que el simulador supone de cada uno; falla con lo que hay que corregir.
fn c25_check(r: &Value) -> Result<(), String> {
    let reports = r.get("reports").and_then(Value::as_array).ok_or("falta `reports`")?;
    if reports.is_empty() {
        return Err("sin informes".into());
    }
    let mut abd_deltas = Vec::new();
    for rep in reports {
        let id = rep.get("id").and_then(Value::as_i64).ok_or("falta id")?;
        let d: Vec<u8> = rep.get("data").and_then(Value::as_array).ok_or("falta data")?.iter().map(|x| x.as_u64().unwrap_or(999) as u8).collect();
        let want = match id {
            1 | 2 | 3 | 4 | 5 => [0, 4, 4, 6, 6, 4][id as usize],
            6 => 16,
            _ => return Err(format!("informe desconocido {id}")),
        };
        if d.len() != want {
            return Err(format!("informe {id}: {} bytes, se esperaban {want}", d.len()));
        }
        match id {
            1 | 2 => {
                let (rcsta, rcreg, pir1, txsta) = (d[0], d[1], d[2], d[3]);
                if rcsta & 4 == 0 || rcreg != 0 || pir1 & 0x20 == 0 {
                    return Err(format!("informe {id}: la ruptura recibida por el propio chip debía dar FERR = 1, RCREG = 0 y RCIF = 1 (vio RCSTA {rcsta:#04x}, RCREG {rcreg:#04x}, PIR1 {pir1:#04x}). Revisar `eusart.rs` (SENDB) y L35."));
                }
                if txsta & 8 != 0 {
                    return Err(format!("informe {id}: SENDB sigue en 1 tras la ruptura; el simulador lo borra al terminar la parada (`eusart.rs`, brk_end)"));
                }
            }
            3 => {
                let (v, n, baudctl, pir1) = (d[0], u16::from(d[2]) << 8 | u16::from(d[1]), d[3], d[4]);
                if baudctl & 1 != 0 {
                    return Err(format!("informe 3 (variante {v}): ABDEN sigue en 1; el simulador lo borra al medir. Si solo falla con CREN = 0 (variantes 2 y 3), ABDEN exige CREN: corregir `run_abd` en `eusart.rs`."));
                }
                if pir1 & 0x20 == 0 {
                    return Err(format!("informe 3 (variante {v}): sin RCIF tras los autobaudios"));
                }
                if baudctl & 0x80 != 0 {
                    return Err(format!("informe 3 (variante {v}): ABDOVF = 1 con un 0x55 de ~8 ms (reloj de 128 µs): no debía desbordar"));
                }
                // cada bit dura (1024 + 32 v) µs más 2 µs de las instrucciones del bit-bang; el reloj es FOSC/512 = 128 µs y la ventana, 8 bits
                let x = 8.0 * (1024.0 + 32.0 * f64::from(v) + 2.0) / 128.0;
                abd_deltas.push(f64::from(n) - x);
            }
            4 => {
                let (v, p1a, b1, b2, p1b, rcreg) = (d[0], d[1], d[2], d[3], d[4], d[5]);
                let (rcif_a, wue_a, wue_b, rcif_b) = (p1a & 0x20 != 0, b1 & 2 != 0, b2 & 2 != 0, p1b & 0x20 != 0);
                if !wue_a {
                    return Err(format!("informe 4 (variante {v}): WUE se borró antes del flanco de subida de la ruptura; el simulador lo mantiene hasta ese flanco"));
                }
                if wue_b {
                    return Err(format!("informe 4 (variante {v}): WUE sigue en 1 tras el flanco de subida; el simulador lo borra"));
                }
                match v {
                    0 if !rcif_a || !rcif_b || rcreg != 0 => {
                        return Err(format!("informe 4 (CREN = 1): el despertar debía subir RCIF con la linea baja (vio {rcif_a}), mantenerlo tras la ruptura ({rcif_b}) y dejar RCREG = 0 (vio {rcreg:#04x}). Corregir `wake_and_baud` y L35."));
                    }
                    1 if rcif_a || rcif_b => {
                        return Err("informe 4 (CREN = 0): el chip SUBE RCIF con WUE aunque CREN = 0; el simulador no. Corregir `present_rx`/`tick_asleep` en `eusart.rs` (RCIF sin CREN) y L35.".into());
                    }
                    _ => {}
                }
            }
            5 => {
                if d[0] != 0x22 {
                    return Err(format!("informe 5: con BF = 1 al terminar el segundo byte el SSPBUF del chip es {:#04x}; el simulador lo sobrescribe (0x22). Corregir `mssp.rs` y L25.", d[0]));
                }
            }
            _ => {
                if d.iter().any(|&b| b > 1) {
                    return Err("informe 6: valores de latch fuera de 0/1".into());
                }
            }
        }
    }
    if !abd_deltas.is_empty() {
        let mean = abd_deltas.iter().sum::<f64>() / abd_deltas.len() as f64;
        // el simulador cuenta ⌊ventana / reloj⌋: con fases repartidas la diferencia con la ventana exacta cae entre -1 y 0 (media ≈ -0,5)
        if !(-0.95..=0.05).contains(&mean) {
            return Err(format!("autobaudios: el contador del chip queda {mean:+.2} relojes respecto a la ventana de 8 bits; el simulador cuenta ⌊ventana/reloj⌋ (≈ -0,5). Si el chip da ≈ +1, el contador «empieza en 1» (L35): sumar 1 en `run_abd`."));
        }
    }
    Ok(())
}

#[test]
fn c25_checker_flags_what_contradicts_the_simulators_assumptions() {
    let rep = |id: i64, d: Vec<u8>| json!({"id": id, "data": d});
    let good = vec![
        rep(1, vec![0x94, 0, 0x20, 0x24]),
        rep(3, vec![0, 64, 0, 0x40, 0x20, 0]),
        rep(4, vec![0, 0x20, 0x02, 0x00, 0x20, 0]),
        rep(4, vec![1, 0, 0x02, 0x00, 0, 0]),
        rep(5, vec![0x22, 1, 0, 0x08]),
        rep(6, vec![0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0]),
    ];
    assert!(c25_check(&json!({"reports": good})).is_ok());
    let with = |i: usize, r: Value| {
        let mut g = good.clone();
        g[i] = r;
        json!({"reports": g})
    };
    assert!(c25_check(&with(0, rep(1, vec![0x90, 0, 0x20, 0x24]))).unwrap_err().contains("FERR"));
    assert!(c25_check(&with(0, rep(1, vec![0x94, 0, 0x20, 0x2C]))).unwrap_err().contains("SENDB"));
    assert!(c25_check(&with(1, rep(3, vec![0, 65, 0, 0x40, 0x20, 0]))).unwrap_err().contains("sumar 1"));
    assert!(c25_check(&with(1, rep(3, vec![2, 65, 0, 0x41, 0, 0]))).unwrap_err().contains("ABDEN"));
    assert!(c25_check(&with(3, rep(4, vec![1, 0x20, 0x02, 0, 0x20, 0]))).unwrap_err().contains("SUBE RCIF"));
    assert!(c25_check(&with(4, rep(5, vec![0x11, 1, 0, 0]))).unwrap_err().contains("mssp.rs"));
    assert!(c25_check(&json!({"reports": [rep(3, vec![0, 64])]})).unwrap_err().contains("bytes"));
    // la plantilla que se entrega al usuario es coherente con el verificador
    let t: Value = serde_json::from_str(&std::fs::read_to_string(calibracion().join("C25-autolazo/resultados/plantilla.json")).unwrap()).unwrap();
    assert!(c25_check(&t).is_ok(), "{:?}", c25_check(&t));
}

#[test]
fn c25_real_measurements_if_present() {
    let files = results("C25-autolazo");
    if files.is_empty() {
        eprintln!("C25: NOT_MEASURED (lagunas L35, L25 y L31 abiertas: ruptura, autobaudios y despertar del EUSART, SPI con BF = 1 y RMW sobre un pin flotante)");
    }
    for (p, r) in files {
        c25_check(&r).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    }
}

#[test]
fn every_template_is_valid_json_marked_as_an_example() {
    for t in ["C20-lfintosc-arranque", "C21-osctune", "C22-adc-sleep", "C23-pines-voh-vol", "C24-wdt-oscilador", "C25-autolazo"] {
        let p: &Path = &calibracion().join(t).join("resultados").join("plantilla.json");
        let v: Value = serde_json::from_str(&std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap();
        assert_eq!(v["example"], true, "{t}: la plantilla debe llevar \"example\": true para que los verificadores la ignoren");
        assert!(v["test"].as_str().is_some_and(|s| t.starts_with(s)), "{t}");
    }
}
