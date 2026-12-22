//! V4: referencias independientes del motor. Los resultados de simuladores externos y de las soluciones analíticas se informan **aparte** de las mediciones físicas.
//!
//! * `analytic`: solución cerrada (RC); siempre disponible, no depende de otro programa.
//! * `ngspice`: se ejecuta si está instalado; si no, `UNSUPPORTED` con la causa.
//! * `mdb` (MPLAB X SIM): ídem; la evidencia ejecutada en otro equipo se identifica pero no se compara si el simulador no tiene datos del dispositivo.

use std::path::Path;

use pyxpic_sim::circuit::{CircuitBuilder, Part, GND};
use pyxpic_sim::consumption::Case;

use crate::c23::{load_device, Device};
use crate::trace::{compare, Tolerance, Trace};
use crate::{mdb, ngspice, Status};

#[derive(Clone, Debug)]
pub struct ExtResult {
    pub id: &'static str,
    pub name: String,
    pub level: &'static str,
    /// «analytic» o «external-simulator».
    pub kind: &'static str,
    pub reference: String,
    pub status: Status,
    pub detail: String,
}

/// Parámetros de la red RC de referencia: 10 kΩ y 1 nF desde 5 V, con la capacidad del pin del chip en paralelo.
pub const RC_VOLTS: f64 = 5.0;
pub const RC_OHMS: f64 = 10_000.0;
pub const RC_FARADS: f64 = 1e-9;
pub const RC_TOL_VOLTS: f64 = 0.01 * RC_VOLTS; // el 1 % de la amplitud del escalón (plan §6)

/// La traza de la red RC en el simulador, muestreada cada `dt_s`. Devuelve también la capacidad del pin que el simulador suma a la del condensador.
pub fn sim_rc(dev: &Device, dt_s: f64, n: usize) -> Result<(Trace, f64), String> {
    let mut b = CircuitBuilder::new(&dev.pack, &dev.sim, &dev.el, 1);
    let (vdd, src, node) = (b.net("VDD"), b.net("SRC"), b.net("N"));
    b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.2, ramp: None });
    b.add(Part::Supply { name: "VS".into(), net: src, volts: RC_VOLTS, ohms: 0.0, ramp: None });
    b.add(Part::Resistor { name: "R".into(), a: src, b: node, ohms: RC_OHMS, tol: 0.0 });
    b.add(Part::Capacitor { name: "C".into(), a: node, b: GND, farads: RC_FARADS, esr: 0.0 });
    b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).pic_pin("RD0", node)?.program([(0u32, 0x0000u16), (1, 0x2800), (0x2007, 0x3CD3), (0x2008, 0x3FFF)]);
    let mut c = b.build()?;
    c.sys.set_clock_hz(4_000_000);
    let (mut t, mut v) = (vec![0.0], vec![0.0]);
    for k in 1..=n {
        c.run_until((k as f64 * dt_s * 1e12) as u64);
        t.push(c.sys.cpu.time.ps() as f64 * 1e-12);
        v.push(c.net_volts("N").ok_or("sin tensión en N")?);
    }
    Ok((Trace::new("v(N) simulador", "V", t, v)?, c.pin_cap_f()))
}

/// La solución cerrada `V·(1 − e^(−t/τ))` en los tiempos dados, con `τ = R·(C + c_extra)`.
pub fn analytic_rc(times: &[f64], c_extra: f64, c_scale: f64) -> Result<Trace, String> {
    let tau = RC_OHMS * (RC_FARADS * c_scale + c_extra);
    Trace::new("v(N) analítica", "V", times.to_vec(), times.iter().map(|t| RC_VOLTS * (1.0 - (-t / tau).exp())).collect())
}

fn analytic_result(dev: &Device) -> Vec<ExtResult> {
    let mut out = Vec::new();
    let sim = sim_rc(dev, 2e-6, 20);
    let (trace, cx) = match sim {
        Ok(x) => x,
        Err(e) => {
            return vec![ExtResult {
                id: "N2-RC-analitica",
                name: "RC contra la solución cerrada".into(),
                level: "N2",
                kind: "analytic",
                reference: "V·(1−e^(−t/τ))".into(),
                status: Status::Fail,
                detail: e,
            }]
        }
    };
    let reference = analytic_rc(&trace.t, cx, 1.0).unwrap();
    let d = compare(&reference, &trace, Tolerance { abs: RC_TOL_VOLTS, rel: 0.0 }).unwrap();
    out.push(ExtResult {
        id: "N2-RC-analitica",
        name: "RC de 10 kΩ y 1 nF contra la solución cerrada".into(),
        level: "N2",
        kind: "analytic",
        reference: format!("V·(1−e^(−t/τ)), τ = R·(C + {:.1} pF del pin)", cx * 1e12),
        status: d.status,
        detail: format!(
            "{} muestras, error máximo {:.2} mV, medio {:.2} mV, tolerancia {:.0} mV{}",
            d.samples,
            d.max_abs * 1e3,
            d.mean_abs * 1e3,
            RC_TOL_VOLTS * 1e3,
            d.first_divergence.as_ref().map(|x| format!("; primera divergencia a {:.2} µs: {:.3} V contra {:.3} V", x.t * 1e6, x.got, x.reference)).unwrap_or_default()
        ),
    });
    out.push(negative_control(&trace, cx, 2.0));
    out
}

/// Control negativo: una referencia con la capacidad multiplicada por `c_scale` tiene que **fallar** (con su primer instante de divergencia); si no falla, el control falla.
pub fn negative_control(trace: &Trace, c_extra: f64, c_scale: f64) -> ExtResult {
    let wrong = analytic_rc(&trace.t, c_extra, c_scale).unwrap();
    let neg = compare(&wrong, trace, Tolerance { abs: RC_TOL_VOLTS, rel: 0.0 }).unwrap();
    ExtResult {
        id: "N2-RC-control-negativo",
        name: format!("control negativo: la referencia con la capacidad × {c_scale} se detecta"),
        level: "N2",
        kind: "analytic",
        reference: format!("C × {c_scale}"),
        status: if neg.status == Status::Fail { Status::Pass } else { Status::Fail },
        detail: format!("divergencia detectada: {:?}", neg.first_divergence.map(|x| (x.t, x.error))),
    }
}

fn ngspice_result(dev: &Device) -> ExtResult {
    let id = "N4-RC-ngspice";
    let name = "RC contra ngspice".to_string();
    let (trace, cx) = match sim_rc(dev, 2e-6, 20) {
        Ok(x) => x,
        Err(e) => return ExtResult { id, name, level: "N4", kind: "external-simulator", reference: "ngspice".into(), status: Status::Fail, detail: e },
    };
    // ngspice recibe la capacidad total (condensador + pin): la misma red
    ngspice_result_from(id, name, ngspice::run_rc(RC_VOLTS, RC_OHMS, RC_FARADS + cx, 0.0, *trace.t.last().unwrap(), 2e-8), &trace)
}

/// Clasifica lo que pasó con ngspice: ausente → `UNSUPPORTED`; instalado que falla o deja una salida inválida → `FAIL`; trazas que no se pueden decidir → `INCONCLUSIVE`; si no, la comparación.
pub fn ngspice_result_from(id: &'static str, name: String, run: Result<(Trace, String), ngspice::RunError>, trace: &Trace) -> ExtResult {
    let mk = |status, reference: String, detail: String| ExtResult { id, name: name.clone(), level: "N4", kind: "external-simulator", reference, status, detail };
    match run {
        Ok((reference, version)) => {
            let d = match compare(&reference, trace, Tolerance { abs: RC_TOL_VOLTS, rel: 0.0 }) {
                Ok(d) => d,
                Err(e) => return mk(Status::Fail, version, e),
            };
            let detail = format!(
                "{} muestras ({} sin contraparte), error máximo {:.2} mV{}",
                d.samples,
                d.uncovered,
                d.max_abs * 1e3,
                d.first_divergence.as_ref().map(|x| format!("; primera divergencia a {:.2} µs", x.t * 1e6)).unwrap_or_default()
            );
            mk(d.status, version, detail)
        }
        Err(ngspice::RunError::Missing(why)) => mk(Status::Unsupported, "ngspice".into(), why),
        Err(ngspice::RunError::Failed(why)) => mk(Status::Fail, "ngspice".into(), format!("ngspice está instalado y falló: {why}")),
        Err(ngspice::RunError::Invalid(why)) => mk(Status::Fail, "ngspice".into(), format!("salida de ngspice inválida o incompleta: {why}")),
    }
}

fn mdb_results(root: &Path) -> Vec<ExtResult> {
    let mut out = Vec::new();
    let status_tool = match mdb::locate() {
        mdb::Availability::Available(p) => ExtResult {
            id: "N4-mdb-disponible",
            name: "MPLAB X SIM (mdb)".into(),
            level: "N4",
            kind: "external-simulator",
            reference: p.display().to_string(),
            status: Status::Unsupported,
            detail: "mdb está disponible, pero todavía no hay un caso del PIC16F887 con su guion y su evidencia: ejecutarlo queda para V4 (ver tests/mplab-x)".into(),
        },
        mdb::Availability::Missing(why) => {
            ExtResult { id: "N4-mdb-disponible", name: "MPLAB X SIM (mdb)".into(), level: "N4", kind: "external-simulator", reference: "MPLAB X SIM".into(), status: Status::Unsupported, detail: why }
        }
    };
    out.push(status_tool);
    // la evidencia que ya existe es del PIC16F873A, que el simulador de circuitos no tiene (no hay simregs.json de ese dispositivo)
    let ev = root.join("tests/mplab-x/evidencia-mdb-pic16f873a.txt");
    if let Ok(text) = std::fs::read_to_string(&ev) {
        let parsed = mdb::parse_evidence(&text);
        let has_sim = root.join("devices/pic16f873a/simregs.json").exists();
        out.push(ExtResult {
            id: "N4-mdb-pic16f873a",
            name: "evidencia de mdb para el PIC16F873A (GPIO)".into(),
            level: "N4",
            kind: "external-simulator",
            reference: "MPLAB X v6.35, DFP 1.9.176 (resultado-pic16f873a-gpio.md)".into(),
            status: Status::Unsupported,
            detail: match (parsed, has_sim) {
                (Ok(s), false) => format!("la evidencia se lee ({} fases) pero no es comparable: el dispositivo PIC16F873A no tiene datos de simulación en el repositorio y el HEX recompilado ya no tiene el SHA-256 registrado", s.len()),
                (Ok(_), true) => "hay datos de simulación del PIC16F873A: falta el adaptador de la comparación".into(),
                (Err(e), _) => format!("la evidencia no se pudo leer: {e}"),
            },
        });
    }
    out
}

/// Todas las referencias independientes con su estado.
pub fn run(root: &Path) -> Result<Vec<ExtResult>, String> {
    let dev = load_device(root)?;
    let mut out = analytic_result(&dev);
    out.push(ngspice_result(&dev));
    out.extend(mdb_results(root));
    Ok(out)
}
