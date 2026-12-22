//! C23 de extremo a extremo: medición → curvas por VDD → modelo eléctrico → circuito con firmware → comparación.

use std::path::{Path, PathBuf};

use pyxpic_device::{Cite, Curve, DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::circuit::{CircuitBuilder, Part, GND};
use pyxpic_sim::consumption::Case;
use pyxpic_sim::pin::PinSpec;

use crate::measurement::{scan_c23, C23File, Point, Role};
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
    let mut series: Vec<(bool, i64, Vec<(f64, f64)>)> = Vec::new();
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

/// El PIC con RB0 en `high`, VDD ideal de `vdd` voltios y una resistencia `r_ohm` del pin a masa (alto) o a VDD (bajo); devuelve la tensión del pin.
///
/// El firmware es el de las pruebas del simulador (TRISB = 0 y PORTB = nivel): lo que se valida aquí es la red con el driver del modelo, no el compilador.
pub fn simulate_point(dev: &Device, el: &ElectricalSpec, vdd: f64, high: bool, r_ohm: f64) -> Result<f64, String> {
    let level: u16 = if high { 0xFF } else { 0 };
    let words: Vec<(u32, u16)> =
        [0x1683u16, 0x0186, 0x1283, 0x3000 | level, 0x0086, 0x2806, 0x2806, 0x2806].iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x3CD3), (0x2008, 0x3FFF)]).collect();
    let mut b = CircuitBuilder::new(&dev.pack, &dev.sim, el, 1);
    let (v, n) = (b.net("VDD"), b.net("RB0N"));
    b.add(Part::Supply { name: "V1".into(), net: v, volts: vdd, ohms: 0.001, ramp: None });
    b.pic_power_datasheet(v, 1.0e6, Case::Typical).pic_pin("RB0", n)?.program(words);
    b.add(Part::Resistor { name: "RL".into(), a: n, b: if high { GND } else { v }, ohms: r_ohm, tol: 0.0 });
    let mut c = b.build()?;
    c.sys.set_clock_hz(4_000_000);
    c.run_until(400_000_000);
    c.net_volts("RB0N").ok_or_else(|| "sin tensión en RB0N".to_string())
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
    pub high: bool,
    pub vdd: f64,
    pub r_ohm: f64,
    pub measured_v: f64,
    pub simulated_v: f64,
    /// simulado − medido (V)
    pub error_v: f64,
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

/// Ejecuta C23: los controles de software y, si hay capturas reales, la comparación.
pub fn run(root: &Path) -> Result<C23Result, String> {
    run_at(root, &root.join("hardware/calibracion/C23-pines-voh-vol/resultados"))
}

/// Como [`run`] con la carpeta de resultados indicada (las pruebas usan carpetas temporales con datos sintéticos).
pub fn run_at(root: &Path, results: &Path) -> Result<C23Result, String> {
    let dev = load_device(root)?;
    let mut checks = synthetic_checks(&dev);
    let found = scan_c23(results);
    let cal: Vec<&C23File> = found.files.iter().filter(|f| f.role == Role::Calibration).collect();
    let val: Vec<&C23File> = found.files.iter().filter(|f| f.role == Role::Validation).collect();
    let mut points = Vec::new();
    let mut fitted = Vec::new();
    let (physical, reason);
    if !found.errors.is_empty() {
        physical = Status::Fail;
        reason = format!("{} archivo(s) de resultados ilegibles o inválidos", found.errors.len());
    } else if found.files.is_empty() {
        physical = Status::NotMeasured;
        reason =
            if found.templates.is_empty() { "no hay capturas de banco".into() } else { format!("solo hay {} plantilla(s) (`example: true`): una plantilla no es evidencia", found.templates.len()) };
    } else if val.is_empty() {
        physical = Status::NotMeasured;
        reason = "hay datos de calibración pero ninguna muestra reservada para validar: el ajuste no se evalúa con los mismos datos".into();
    } else {
        let (el, names) = if cal.is_empty() { (dev.el.clone(), Vec::new()) } else { calibrated_spec(&dev, &cal)? };
        fitted = names;
        for f in &val {
            for p in &f.points {
                let sim = simulate_point(&dev, &el, p.vdd, p.high, p.r_ohm)?;
                let e = sim - p.v_pin;
                points.push(PointResult {
                    file: f.path.clone(),
                    sample: f.sample.clone(),
                    high: p.high,
                    vdd: p.vdd,
                    r_ohm: p.r_ohm,
                    measured_v: p.v_pin,
                    simulated_v: sim,
                    error_v: e,
                    status: decide(e.abs(), f.u_volts, TOL_VOLTS),
                });
            }
        }
        physical = if points.iter().any(|p| p.status == Status::Fail) {
            Status::Fail
        } else if points.iter().any(|p| p.status == Status::Inconclusive) {
            Status::Inconclusive
        } else {
            Status::Pass
        };
        reason = format!("{} puntos de {} archivo(s) de validación contra un modelo ajustado con {} archivo(s) de calibración", points.len(), val.len(), cal.len());
    }
    for (name, status, detail) in [("comparación física de VOH/VOL (N6)", physical, reason.clone())] {
        checks.push(Check { name: name.into(), level: "N6", status, detail, origin: "físico" });
    }
    Ok(C23Result { checks, points, physical, physical_reason: reason, calibration_files: cal.len(), validation_files: val.len(), templates: found.templates.len(), errors: found.errors, fitted })
}
