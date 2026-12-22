//! C23 de extremo a extremo: medición → curvas por VDD → modelo eléctrico → circuito con firmware → comparación.

use std::path::{Path, PathBuf};

use pyxpic_device::{Cite, Curve, DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::circuit::{CircuitBuilder, Part, GND};
use pyxpic_sim::consumption::Case;
use pyxpic_sim::pin::PinSpec;

use crate::measurement::{scan_c23, C23File, Origin, Point, Role};
use crate::{decide, Status};

/// La tolerancia inicial de tensión de un GPIO (plan §6): una meta de ingeniería, no una garantía del fabricante.
pub const TOL_VOLTS: f64 = 0.100;

pub struct Device {
    pub pack: DevicePack,
    pub sim: SimRegisters,
    pub el: ElectricalSpec,
}

pub fn load_device(root: &Path) -> Result<Device, String> {
    let dir = root.join("devices/pic16f887");
    Ok(Device {
        pack: DevicePack::load(&dir).map_err(|e| format!("{}: {e:?}", dir.display()))?,
        sim: SimRegisters::load(&dir).map_err(|e| format!("{e:?}"))?,
        el: ElectricalSpec::load(&dir).map_err(|e| format!("{e:?}"))?,
    })
}

/// Normaliza las repeticiones (mediana por nivel, VDD y resistencia) y arma las curvas por VDD en A y V, igual que `hardware/calibracion/aplicar.py`.
pub fn fit_curves(points: &[Point], source: &str) -> Result<Vec<(String, Curve)>, String> {
    let mut keys: Vec<(bool, i64, u64)> = Vec::new();
    for p in points {
        let k = (p.high, (p.vdd * 100.0).round() as i64, p.r_ohm.to_bits());
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    let median = |mut v: Vec<f64>| {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let n = v.len();
        if n % 2 == 1 {
            v[n / 2]
        } else {
            (v[n / 2 - 1] + v[n / 2]) / 2.0
        }
    };
    type Series = (bool, i64, Vec<(f64, f64)>);
    let mut series: Vec<Series> = Vec::new();
    for &(high, vk, rb) in &keys {
        let reps: Vec<&Point> = points.iter().filter(|p| p.high == high && (p.vdd * 100.0).round() as i64 == vk && p.r_ohm.to_bits() == rb).collect();
        let r = f64::from_bits(rb);
        let v = median(reps.iter().map(|p| p.v_pin).collect());
        let vdd = median(reps.iter().map(|p| p.vdd).collect());
        let pt = if high { (v / r, vdd - v) } else { ((vdd - v) / r, v) };
        match series.iter_mut().find(|s| s.0 == high && s.1 == vk) {
            Some(s) => s.2.push(pt),
            None => series.push((high, vk, vec![pt])),
        }
    }
    let mut out = Vec::new();
    for (high, vk, mut pts) in series {
        pts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        if pts.len() < 2 || pts.iter().any(|p| p.0 <= 0.0 || p.1 < 0.0) {
            continue;
        }
        let vdd = vk as f64 / 100.0;
        let key = format!("{}@{vdd:.2}V", if high { "dc.voh_vs_ioh" } else { "dc.vol_vs_iol" });
        out.push((
            key,
            Curve {
                x: "A".into(),
                y: if high { "V_below_VDD" } else { "V" }.into(),
                points: pts.iter().map(|p| [p.0, p.1]).collect(),
                conditions: None,
                cite: Cite { doc: source.into(), page: 1, table: None },
            },
        ));
    }
    Ok(out)
}

/// El programa de `referencia/c23_pin_load.c` ensamblado a mano (ANSEL = ANSELH = 0, TRISA = 0xFE, TRISB = 0xFF, sin pull-ups y `for (;;) RA0 = RB0;`), con la configuración
/// INTRC_NOCLKOUT, sin WDT, PWRT ni BOR. **Solo para las comprobaciones de software**: una comparación física usa el HEX de la captura, identificado por su SHA-256.
pub fn equivalent_words() -> Vec<(u32, u16)> {
    let code: [u16; 18] = [0x1683, 0x1703, 0x0188, 0x0189, 0x1303, 0x30FE, 0x0085, 0x30FF, 0x0086, 0x1781, 0x0195, 0x1283, 0x1806, 0x2810, 0x1005, 0x280C, 0x1405, 0x280C];
    code.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x20F4), (0x2008, 0x3EFF)]).collect()
}

/// El HEX de referencia de C23 del repositorio (`hardware/calibracion/_hex/C23-pin-carga.hex`), si está, con su SHA-256.
pub fn reference_hex(root: &Path) -> Option<(Vec<(u32, u16)>, String)> {
    let bytes = std::fs::read(root.join("hardware/calibracion/_hex/C23-pin-carga.hex")).ok()?;
    let words = crate::hex::parse_hex(&String::from_utf8_lossy(&bytes)).ok()?;
    Some((words, crate::hex::sha256_hex(&bytes)))
}

/// El montaje del protocolo C23: RA0 es la salida bajo prueba con la carga `r_ohm` a masa (`high`) o a VDD, y **RB0 elige el nivel** con un puente a VDD o a GND; el firmware
/// copia RB0 a RA0. Devuelve la tensión de RA0 y si el driver trabajó por encima de lo medido (resultado estimado: aviso `CurveExtrapolated`).
pub fn simulate_full(dev: &Device, el: &ElectricalSpec, vdd: f64, high: bool, r_ohm: f64, firmware: &[(u32, u16)]) -> Result<(f64, bool), String> {
    let mut b = CircuitBuilder::new(&dev.pack, &dev.sim, el, 1);
    let (v, ra0, rb0) = (b.net("VDD"), b.net("RA0N"), b.net("RB0N"));
    b.add(Part::Supply { name: "V1".into(), net: v, volts: vdd, ohms: 0.001, ramp: None });
    b.pic_power_datasheet(v, 1.0e6, Case::Typical).pic_pin("RA0", ra0)?.pic_pin("RB0", rb0)?.program(firmware.iter().copied());
    // el puente de selección de nivel (a VDD o a GND) y la carga del pin bajo prueba
    b.add(Part::Resistor { name: "SEL".into(), a: rb0, b: if high { v } else { GND }, ohms: 0.01, tol: 0.0 });
    b.add(Part::Resistor { name: "RL".into(), a: ra0, b: if high { GND } else { v }, ohms: r_ohm, tol: 0.0 });
    let mut c = b.build()?;
    c.sys.set_clock_hz(4_000_000);
    c.run_until(2_000_000_000);
    let extrapolated = c.diagnostics.iter().any(|d| d.kind == pyxpic_sim::circuit::DiagKind::CurveExtrapolated);
    Ok((c.net_volts("RA0N").ok_or_else(|| "sin tensión en RA0N".to_string())?, extrapolated))
}

/// Como [`simulate_full`] con el programa equivalente (comprobaciones de software).
pub fn simulate_point(dev: &Device, el: &ElectricalSpec, vdd: f64, high: bool, r_ohm: f64) -> Result<f64, String> {
    simulate_full(dev, el, vdd, high, r_ohm, &equivalent_words()).map(|r| r.0)
}

/// El modelo con las curvas ajustadas con los datos de calibración.
pub fn calibrated_spec(dev: &Device, cal: &[&C23File]) -> Result<(ElectricalSpec, Vec<String>), String> {
    let mut el = dev.el.clone();
    let pts: Vec<Point> = cal.iter().flat_map(|f| f.points.iter().cloned()).collect();
    let src = cal.iter().map(|f| format!("{} {}", f.sample, f.date)).collect::<Vec<_>>().join(", ");
    let curves = fit_curves(&pts, &format!("MEDIDA C23 {src}"))?;
    let names = curves.iter().map(|(k, _)| k.clone()).collect();
    for (k, c) in curves {
        el.curves.insert(k, c);
    }
    PinSpec::from_spec(&el)?;
    Ok((el, names))
}

#[derive(Clone, Debug)]
pub struct PointResult {
    pub file: PathBuf,
    pub sample: String,
    pub origin: Origin,
    pub high: bool,
    pub vdd: f64,
    pub r_ohm: f64,
    pub measured_v: f64,
    pub simulated_v: f64,
    /// simulado − medido (V)
    pub error_v: f64,
    /// El driver trabajó por encima de la corriente medida de su curva: el resultado es una estimación.
    pub extrapolated: bool,
    pub status: Status,
}

#[derive(Clone, Debug)]
pub struct Check {
    pub name: String,
    pub level: &'static str,
    pub status: Status,
    pub detail: String,
    /// «software» (datos sintéticos o del repositorio) o «físico» (capturas de banco).
    pub origin: &'static str,
}

pub struct C23Result {
    pub checks: Vec<Check>,
    pub points: Vec<PointResult>,
    pub physical: Status,
    pub physical_reason: String,
    pub calibration_files: usize,
    pub validation_files: usize,
    pub synthetic_files: usize,
    pub templates: usize,
    pub errors: Vec<(PathBuf, String)>,
    pub fitted: Vec<String>,
}

fn check(name: &str, level: &'static str, ok: bool, detail: String) -> Check {
    Check { name: name.into(), level, status: if ok { Status::Pass } else { Status::Fail }, detail, origin: "software" }
}

/// Los controles de software con los dos puntos sintéticos del plan (**no son una medida**): la curva cambia la red en la magnitud esperada y una curva defectuosa se detecta.
pub fn synthetic_checks(dev: &Device) -> Vec<Check> {
    let mut out = Vec::new();
    let mk = |scale: f64, y: &str| {
        let mut el = dev.el.clone();
        el.curves.insert(
            "dc.vol_vs_iol@5.00V".into(),
            Curve {
                x: "A".into(),
                y: y.into(),
                points: vec![[1e-3 * scale, 0.10], [2e-3 * scale, 0.20]],
                conditions: None,
                cite: Cite { doc: "SINTÉTICO C23 (no es una medida)".into(), page: 1, table: None },
            },
        );
        el
    };
    let r_load = 5.0 / 1.5e-3 - 100.0;
    match simulate_point(dev, &mk(1.0, "V"), 5.0, false, r_load) {
        Ok(v) => {
            let i = (5.0 - v) / r_load;
            out.push(check("curva sintética → tensión de la red", "N5", (v - 0.15).abs() < 0.005, format!("VOL = {v:.4} V (esperado 0,150 V)")));
            out.push(check("curva sintética → corriente de la carga", "N5", (i - 1.5e-3).abs() < 0.03e-3, format!("I = {:.4} mA (esperado 1,500 mA)", i * 1e3)));
        }
        Err(e) => out.push(check("curva sintética → circuito", "N5", false, e)),
    }
    // control negativo: el factor 1000 (los valores en mA sin convertir) da una tensión muy distinta y el comparador lo ve
    match (simulate_point(dev, &mk(1.0, "V"), 5.0, false, r_load), simulate_point(dev, &mk(1000.0, "V"), 5.0, false, r_load)) {
        (Ok(good), Ok(bad)) => out.push(check(
            "control negativo: un factor 1000 en el eje de corriente se detecta",
            "N5",
            decide((bad - good).abs(), Some(0.0), TOL_VOLTS) == Status::Fail,
            format!("{good:.4} V con la curva buena y {bad:.4} V con el factor 1000"),
        )),
        (a, b) => out.push(check("control negativo: factor 1000", "N5", false, format!("{a:?} {b:?}"))),
    }
    // control negativo: etiquetas ambiguas o ejes cambiados se rechazan al cargar
    let ambiguous = {
        let mut el = dev.el.clone();
        el.curves.insert(
            "dc.vol_vs_iol@5.00V".into(),
            Curve { x: "mA (corriente que absorbe)".into(), y: "V".into(), points: vec![[1.0, 0.1], [2.0, 0.2]], conditions: None, cite: Cite { doc: "x".into(), page: 1, table: None } },
        );
        PinSpec::from_spec(&el).is_err()
    };
    out.push(check("control negativo: unidades ambiguas rechazadas", "N1", ambiguous, "`mA (corriente que absorbe)` no se acepta como unidad".into()));
    // las VDD no se mezclan: a 3,3 V con una serie solo a 5 V el modelo no usa esa serie
    let el5 = mk(1.0, "V");
    match (simulate_point(dev, &el5, 3.3, false, r_load), simulate_point(dev, &dev.el, 3.3, false, r_load)) {
        (Ok(a), Ok(b)) => out.push(check("una serie a 5 V no se usa a 3,3 V", "N5", (a - b).abs() < 1e-9, format!("{a:.6} V con la serie y {b:.6} V sin ella"))),
        (a, b) => out.push(check("series por VDD", "N5", false, format!("{a:?} {b:?}"))),
    }
    out
}

/// Ejecuta C23: los controles de software y, si hay capturas, la comparación. **Solo las capturas físicas** (`origin: physical`, con el HEX identificado) pueden dar un resultado
/// físico; las sintéticas se evalúan aparte como una comprobación de software.
pub fn run(root: &Path) -> Result<C23Result, String> {
    run_at(root, &root.join("hardware/calibracion/C23-pines-voh-vol/resultados"))
}

struct Eval {
    points: Vec<PointResult>,
    status: Status,
    reason: String,
    fitted: Vec<String>,
}

fn evaluate(dev: &Device, files: &[&C23File], firmware: &[(u32, u16)], origin: Origin) -> Result<Eval, String> {
    let cal: Vec<&C23File> = files.iter().copied().filter(|f| f.role == Role::Calibration).collect();
    let val: Vec<&C23File> = files.iter().copied().filter(|f| f.role == Role::Validation).collect();
    if val.is_empty() {
        return Ok(Eval { points: vec![], status: Status::NotMeasured, reason: "no hay ninguna muestra reservada para validar: el ajuste no se evalúa con los mismos datos".into(), fitted: vec![] });
    }
    let (el, fitted) = if cal.is_empty() { (dev.el.clone(), Vec::new()) } else { calibrated_spec(dev, &cal)? };
    let mut points = Vec::new();
    for f in &val {
        for p in &f.points {
            let (sim, extrapolated) = simulate_full(dev, &el, p.vdd, p.high, p.r_ohm, firmware)?;
            let e = sim - p.v_pin;
            let mut status = decide(e.abs(), f.u_volts, TOL_VOLTS);
            if extrapolated && status == Status::Pass {
                status = Status::Inconclusive; // el simulador trabajó fuera de lo medido: resultado estimado
            }
            points.push(PointResult {
                file: f.path.clone(),
                sample: f.sample.clone(),
                origin,
                high: p.high,
                vdd: p.vdd,
                r_ohm: p.r_ohm,
                measured_v: p.v_pin,
                simulated_v: sim,
                error_v: e,
                extrapolated,
                status,
            });
        }
    }
    let status = if points.iter().any(|p| p.status == Status::Fail) {
        Status::Fail
    } else if points.iter().any(|p| p.status == Status::Inconclusive) {
        Status::Inconclusive
    } else {
        Status::Pass
    };
    let est = points.iter().filter(|p| p.extrapolated).count();
    let reason = format!(
        "{} puntos de {} archivo(s) de validación contra un modelo ajustado con {} archivo(s) de calibración{}",
        points.len(),
        val.len(),
        cal.len(),
        if est > 0 { format!("; {est} punto(s) fuera de la corriente medida (estimados)") } else { String::new() }
    );
    Ok(Eval { points, status, reason, fitted })
}

/// Como [`run`] con la carpeta de resultados indicada (las pruebas usan carpetas temporales con datos sintéticos).
pub fn run_at(root: &Path, results: &Path) -> Result<C23Result, String> {
    run_with_hex(root, results, reference_hex(root))
}

/// Como [`run_at`] con el HEX de referencia (palabras y SHA-256) dado explícitamente.
pub fn run_with_hex(root: &Path, results: &Path, hex: Option<(Vec<(u32, u16)>, String)>) -> Result<C23Result, String> {
    let dev = load_device(root)?;
    let mut checks = synthetic_checks(&dev);
    let found = scan_c23(results);
    let phys: Vec<&C23File> = found.files.iter().filter(|f| f.origin == Origin::Physical).collect();
    let synth: Vec<&C23File> = found.files.iter().filter(|f| f.origin == Origin::Synthetic).collect();
    let mut points = Vec::new();
    let mut fitted = Vec::new();
    if !synth.is_empty() {
        let ev = evaluate(&dev, &synth, &equivalent_words(), Origin::Synthetic)?;
        checks.push(Check { name: "comparación con capturas sintéticas (no es evidencia física)".into(), level: "N5", status: ev.status, detail: ev.reason, origin: "software" });
        points.extend(ev.points);
    }
    let (physical, reason);
    if !found.errors.is_empty() {
        physical = Status::Fail;
        reason = format!("{} archivo(s) de resultados ilegibles o inválidos", found.errors.len());
    } else if phys.is_empty() {
        physical = Status::NotMeasured;
        reason = match (found.templates.len(), synth.len()) {
            (0, 0) => "no hay capturas de banco".to_string(),
            (t, 0) => format!("solo hay {t} plantilla(s) (`example: true`): una plantilla no es evidencia"),
            (_, n) => format!("solo hay {n} captura(s) sintética(s): lo sintético prueba el software, no el chip"),
        };
    } else {
        match hex {
            None => {
                physical = Status::Inconclusive;
                reason = "falta el HEX de referencia de C23 (hardware/calibracion/_hex/C23-pin-carga.hex): sin él no se puede reproducir el montaje en el simulador".into();
            }
            Some((words, sha)) => {
                if let Some(f) = phys.iter().find(|f| f.firmware.as_ref().map(|x| x.1.as_str()) != Some(sha.as_str())) {
                    physical = Status::Fail;
                    reason = format!("{}: la captura se hizo con otro firmware (SHA-256 {:?}) que el HEX de referencia ({sha})", f.path.display(), f.firmware.as_ref().map(|x| &x.1));
                } else {
                    let ev = evaluate(&dev, &phys, &words, Origin::Physical)?;
                    physical = ev.status;
                    reason = ev.reason;
                    fitted = ev.fitted;
                    points.extend(ev.points);
                }
            }
        }
    }
    checks.push(Check { name: "comparación física de VOH/VOL (N6)".into(), level: "N6", status: physical, detail: reason.clone(), origin: "físico" });
    let count = |fs: &[&C23File], r: Role| fs.iter().filter(|f| f.role == r).count();
    Ok(C23Result {
        checks,
        points,
        physical,
        physical_reason: reason,
        calibration_files: count(&phys, Role::Calibration),
        validation_files: count(&phys, Role::Validation),
        synthetic_files: synth.len(),
        templates: found.templates.len(),
        errors: found.errors,
        fitted,
    })
}
