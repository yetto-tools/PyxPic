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
    sim_rc_at(dev, 4_000_000, dt_s, n)
}

/// Como `sim_rc` con el reloj del chip a `hz`: el simulador entrega la tensión al final de cada ciclo de instrucción, así que `dt_s` no puede ser menor que `4/hz`.
pub fn sim_rc_at(dev: &Device, hz: u64, dt_s: f64, n: usize) -> Result<(Trace, f64), String> {
    let mut b = CircuitBuilder::new(&dev.pack, &dev.sim, &dev.el, 1);
    let (vdd, src, node) = (b.net("VDD"), b.net("SRC"), b.net("N"));
    b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.2, ramp: None });
    b.add(Part::Supply { name: "VS".into(), net: src, volts: RC_VOLTS, ohms: 0.0, ramp: None });
    b.add(Part::Resistor { name: "R".into(), a: src, b: node, ohms: RC_OHMS, tol: 0.0 });
    b.add(Part::Capacitor { name: "C".into(), a: node, b: GND, farads: RC_FARADS, esr: 0.0 });
    b.pic_power_datasheet(vdd, 1.0e6, Case::Typical).pic_pin("RD0", node)?.program([(0u32, 0x0000u16), (1, 0x2800), (0x2007, 0x3CD3), (0x2008, 0x3FFF)]);
    let mut c = b.build()?;
    c.sys.set_clock_hz(hz);
    let (mut t, mut v) = (vec![0.0], vec![0.0]);
    for k in 1..=n {
        c.run_until((k as f64 * dt_s * 1e12) as u64);
        let now = c.sys.cpu.time.ps() as f64 * 1e-12;
        if now <= *t.last().unwrap() {
            continue; // una instrucción de dos ciclos ya pasó por este objetivo: no se repite el instante
        }
        t.push(now);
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

/// El estado de un control negativo a partir del de la comparación con la red equivocada: aprueba si la comparación **falló con una divergencia localizada**; si la red equivocada
/// coincide, el control falla (no detecta nada); si no se pudo decidir (herramienta ausente o fallida, trazas incompletas) el control no aprueba.
pub fn control_status(comparison: Status, detail: &str) -> Status {
    match comparison {
        Status::Fail if detail.contains("primera divergencia") => Status::Pass,
        Status::Fail => Status::Fail, // falló por otra causa (herramienta, salida inválida): no demuestra que la diferencia se detecte
        Status::Pass => Status::Fail,
        other => other,
    }
}

fn ngspice_results(dev: &Device) -> Vec<ExtResult> {
    let main = ngspice_result(dev);
    // control negativo con la herramienta real: el simulador contra una red de ngspice con el doble de capacidad tiene que fallar
    let neg = match (&main.status, sim_rc_at(dev, 16_000_000, 2.5e-7, 160)) {
        (Status::Unsupported, _) => ExtResult {
            id: "N4-RC-ngspice-control-negativo",
            name: "control negativo con ngspice (capacidad × 2)".into(),
            level: "N4",
            kind: "external-simulator",
            reference: main.reference.clone(),
            status: Status::Unsupported,
            detail: main.detail.clone(),
        },
        (_, Ok((trace, cx))) => {
            let run = ngspice::run_rc(RC_VOLTS, RC_OHMS, 2.0 * (RC_FARADS + cx), 0.0, *trace.t.last().unwrap() + 1e-7, 2e-8);
            let r = ngspice_result_from("N4-RC-ngspice-control-negativo", "control negativo con ngspice (capacidad × 2)".into(), run, &trace);
            // el control aprueba si la comparación **falla**; que no haya podido decidir o que ngspice falle no es una aprobación
            let status = control_status(r.status, &r.detail);
            ExtResult { status, detail: format!("{}: {}", if status == Status::Pass { "la diferencia se detecta" } else { "el control no se cumple" }, r.detail), ..r }
        }
        (_, Err(e)) => ExtResult {
            id: "N4-RC-ngspice-control-negativo",
            name: "control negativo con ngspice (capacidad × 2)".into(),
            level: "N4",
            kind: "external-simulator",
            reference: "ngspice".into(),
            status: Status::Fail,
            detail: e,
        },
    };
    vec![main, neg]
}

fn ngspice_result(dev: &Device) -> ExtResult {
    let id = "N4-RC-ngspice";
    let name = "RC contra ngspice".to_string();
    // el simulador se muestrea cada 0,25 µs (reloj de 16 MHz) (τ ≈ 10 µs): la interpolación lineal entre muestras gruesas por sí sola metería decenas de mV de error en la comparación
    let (trace, cx) = match sim_rc_at(dev, 16_000_000, 2.5e-7, 160) {
        Ok(x) => x,
        Err(e) => return ExtResult { id, name, level: "N4", kind: "external-simulator", reference: "ngspice".into(), status: Status::Fail, detail: e },
    };
    // ngspice recibe la capacidad total (condensador + pin): la misma red
    ngspice_result_from(id, name, ngspice::run_rc(RC_VOLTS, RC_OHMS, RC_FARADS + cx, 0.0, *trace.t.last().unwrap() + 1e-7, 2e-8), &trace)
}

/// Clasifica lo que pasó con ngspice: ausente → `UNSUPPORTED`; instalado que falla o deja una salida inválida → `FAIL`; trazas que no se pueden decidir → `INCONCLUSIVE`; si no, la comparación.
pub fn ngspice_result_from(id: &'static str, name: String, run: Result<(Trace, String), ngspice::RunError>, trace: &Trace) -> ExtResult {
    let mk = |status, reference: String, detail: String| ExtResult { id, name: name.clone(), level: "N4", kind: "external-simulator", reference, status, detail };
    match run {
        Ok((reference, version)) => {
            // ngspice se pidió con un margen al final: se recorta al intervalo del simulador; si no llega hasta allí no se decide
            let Some(reference) = reference.clip_end(*trace.t.last().unwrap()) else {
                return mk(Status::Inconclusive, version, "la traza de ngspice no cubre el intervalo del simulador".into());
            };
            // el instante inicial es la condición inicial que se le dio a ngspice, no un resultado suyo: se compara desde su primer instante calculado
            let Some(trace) = &trace.clip_start(reference.t[0]) else {
                return mk(Status::Inconclusive, version, "la traza del simulador no cubre el primer instante de ngspice".into());
            };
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

/// Dónde se busca la evidencia de `mdb` de otro equipo y dónde se guarda la de esta ejecución.
pub const MDB_EVIDENCE: &str = "tests/mplab-x/evidencia-mdb-pic16f887-nucleo.txt";
pub const MDB_META: &str = "tests/mplab-x/evidencia-mdb-pic16f887-nucleo.meta";

fn mdb_results(root: &Path, dev: &Device, out_dir: Option<&Path>) -> Vec<ExtResult> {
    let mk = |id, name: &str, reference: String, status, detail: String| ExtResult { id, name: name.into(), level: "N4", kind: "external-simulator", reference, status, detail };
    let mut out = Vec::new();
    let name = "caso del PIC16F887 (ALU, SFR, Timer0 e interrupción) contra MPLAB X SIM";
    // 1) si `mdb` está instalado se ejecuta el caso ahora
    let exe = std::env::var("MDB").unwrap_or_else(|_| "mdb".into());
    let dfp = std::env::var("MDB_DFP_VERSION").unwrap_or_else(|_| "no declarada (definir MDB_DFP_VERSION)".into());
    let work = out_dir.map(Path::to_path_buf).unwrap_or_else(|| std::env::temp_dir().join(format!("pyxpic-mdb-{}", std::process::id())));
    match mdb::run_case(&exe, &work, std::time::Duration::from_secs(300), &dfp) {
        Ok((raw, mut meta)) => {
            meta.commit = std::env::var("GITHUB_SHA").unwrap_or_default();
            let _ = std::fs::write(work.join("evidencia.meta"), meta.render());
            let (status, detail) = if meta.dfp.starts_with("no declarada") {
                (Status::Inconclusive, format!("falta declarar la versión del DFP (MDB_DFP_VERSION); evidencia en {}", work.display()))
            } else {
                mdb::compare_evidence(dev, &raw, &meta)
            };
            out.push(mk(mdb::CASE_ID, name, format!("mdb ejecutado aquí: {}", meta.tool), status, format!("{detail}; salida cruda en {}", work.display())));
            return out;
        }
        Err(mdb::RunError::Failed(why)) => {
            out.push(mk(mdb::CASE_ID, name, format!("mdb ({exe})"), Status::Fail, format!("mdb está instalado y falló: {why}")));
            return out;
        }
        Err(mdb::RunError::Missing(_)) => {}
    }
    // 2) evidencia ejecutada en otro equipo (salida de mdb + metadatos con el SHA-256 del HEX)
    let (ev, meta) = (root.join(MDB_EVIDENCE), root.join(MDB_META));
    match (std::fs::read_to_string(&ev), std::fs::read_to_string(&meta)) {
        (Ok(raw), Ok(m)) => match mdb::Meta::parse(&m) {
            Ok(meta) => {
                let (status, detail) = mdb::compare_evidence(dev, &raw, &meta);
                out.push(mk(mdb::CASE_ID, name, format!("evidencia de otro equipo: MPLAB X {}, DFP {}", meta.mplab_x, meta.dfp), status, detail));
            }
            Err(e) => out.push(mk(mdb::CASE_ID, name, "evidencia de otro equipo".into(), Status::Fail, format!("metadatos inválidos ({e})"))),
        },
        _ => out.push(mk(
            mdb::CASE_ID,
            name,
            "MPLAB X SIM".into(),
            Status::Unsupported,
            format!(
                "mdb no está instalado y no hay evidencia ({MDB_EVIDENCE} y {MDB_META}): generar el caso con `pyxpic validate mdb-export DIR`, ejecutarlo con mdb y guardar la salida y los metadatos"
            ),
        )),
    }
    // la evidencia anterior (PIC16F873A) se conserva como antecedente: no es comparable
    let old = root.join("tests/mplab-x/evidencia-mdb-pic16f873a.txt");
    if let Ok(text) = std::fs::read_to_string(&old) {
        out.push(mk(
            "N4-mdb-pic16f873a",
            "evidencia de mdb para el PIC16F873A (GPIO)",
            "MPLAB X v6.35, DFP 1.9.176 (resultado-pic16f873a-gpio.md)".into(),
            Status::Unsupported,
            match mdb::parse_evidence(&text) {
                Ok(s) if !root.join("devices/pic16f873a/simregs.json").exists() => format!(
                    "la evidencia se lee ({} fases) pero no es comparable: el PIC16F873A no tiene datos de simulación en el repositorio y el HEX recompilado ya no tiene el SHA-256 registrado",
                    s.len()
                ),
                Ok(_) => "hay datos de simulación del PIC16F873A: falta el adaptador de la comparación".into(),
                Err(e) => format!("la evidencia no se pudo leer: {e}"),
            },
        ));
    }
    out
}

/// Todas las referencias independientes con su estado.
pub fn run(root: &Path) -> Result<Vec<ExtResult>, String> {
    run_with(root, None)
}

/// Como `run`, guardando en `out_dir` el HEX, el guion y la salida cruda de `mdb` si se ejecuta.
pub fn run_with(root: &Path, out_dir: Option<&Path>) -> Result<Vec<ExtResult>, String> {
    let dev = load_device(root)?;
    let mut out = analytic_result(&dev);
    out.extend(ngspice_results(&dev));
    out.extend(mdb_results(root, &dev, out_dir));
    Ok(out)
}
