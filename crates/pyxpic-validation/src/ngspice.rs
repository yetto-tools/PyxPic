//! Referencia externa: ngspice. Genera la lista de conexiones de una red equivalente, la ejecuta en modo batch y lee las trazas. Si ngspice no está instalado el resultado es
//! `UNSUPPORTED` con la causa: **nunca** un `PASS`. Se localiza con la variable `NGSPICE` o en el `PATH`.
//!
//! Las redes de referencia comparten topología, valores y condiciones iniciales con las del simulador; un modelo compartido puede compartir errores (plan, N4).

use std::path::PathBuf;
use std::process::Command;

use crate::trace::Trace;

#[derive(Clone, Debug, PartialEq)]
pub enum Availability {
    Available { path: PathBuf, version: String },
    Missing(String),
}

pub fn locate() -> Availability {
    locate_exe(&std::env::var("NGSPICE").unwrap_or_else(|_| "ngspice".into()))
}

/// Comprueba un ejecutable concreto (las pruebas usan uno inexistente y uno que sí está).
pub fn locate_exe(exe: &str) -> Availability {
    match Command::new(exe).arg("--version").output() {
        Ok(o) if o.status.success() => {
            let text = String::from_utf8_lossy(&o.stdout);
            let version = text.lines().find(|l| l.to_ascii_lowercase().contains("ngspice")).unwrap_or("ngspice (versión no identificada)").trim().to_string();
            Availability::Available { path: PathBuf::from(exe), version }
        }
        Ok(o) => Availability::Missing(format!("`{exe} --version` terminó con {}", o.status)),
        Err(e) => Availability::Missing(format!("no se pudo ejecutar `{exe}`: {e} (instalar ngspice o definir NGSPICE)")),
    }
}

/// Una fuente de `volts` con `r_ohm` en serie hacia un condensador de `farads` a masa, con carga inicial `v0`: el circuito RC de las pruebas.
pub fn rc_netlist(volts: f64, r_ohm: f64, farads: f64, v0: f64, tstop_s: f64, tstep_s: f64, out_file: &str) -> String {
    format!("* PyxPic: RC de referencia\nV1 src 0 DC {volts:e}\nR1 src n {r_ohm:e}\nC1 n 0 {farads:e} IC={v0:e}\n.tran {tstep_s:e} {tstop_s:e} UIC\n.control\nrun\nset wr_vecnames\nwrdata {out_file} v(n)\nquit\n.endc\n.end\n")
}

/// Lee un archivo `wrdata` (columnas: tiempo, valor) de una traza.
pub fn parse_wrdata(name: &str, text: &str) -> Result<Trace, String> {
    let (mut t, mut v) = (Vec::new(), Vec::new());
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.chars().next().is_some_and(|c| c.is_alphabetic()) {
            continue; // la fila de nombres (`set wr_vecnames`)
        }
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 2 {
            return Err(format!("línea {}: se esperaban dos columnas", i + 1));
        }
        t.push(cols[0].parse::<f64>().map_err(|_| format!("línea {}: tiempo no numérico", i + 1))?);
        v.push(cols[1].parse::<f64>().map_err(|_| format!("línea {}: valor no numérico", i + 1))?);
    }
    Trace::new(name, "V", t, v)
}

/// Ejecuta la red RC en ngspice. `Err(Availability::Missing)` si no está instalado.
pub fn run_rc(volts: f64, r_ohm: f64, farads: f64, v0: f64, tstop_s: f64, tstep_s: f64) -> Result<(Trace, String), Result<String, String>> {
    let Availability::Available { path, version } = locate() else {
        let Availability::Missing(why) = locate() else { unreachable!() };
        return Err(Err(why));
    };
    let dir = std::env::temp_dir().join(format!("pyxpic-ngspice-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| Err(e.to_string()))?;
    let (cir, out) = (dir.join("rc.cir"), dir.join("rc.dat"));
    std::fs::write(&cir, rc_netlist(volts, r_ohm, farads, v0, tstop_s, tstep_s, &out.display().to_string().replace('\\', "/"))).map_err(|e| Err(e.to_string()))?;
    let o = Command::new(&path).arg("-b").arg(&cir).output().map_err(|e| Err(e.to_string()))?;
    if !o.status.success() {
        return Err(Err(format!("ngspice terminó con {}: {}", o.status, String::from_utf8_lossy(&o.stderr))));
    }
    let text = std::fs::read_to_string(&out).map_err(|e| Err(format!("ngspice no escribió {}: {e}", out.display())))?;
    parse_wrdata("v(n)", &text).map(|t| (t, version)).map_err(Err)
}
