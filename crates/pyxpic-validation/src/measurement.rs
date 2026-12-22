//! El formato común de una captura de banco y su validación estricta.
//!
//! Un archivo de `hardware/calibracion/<prueba>/resultados/*.json` es **evidencia** solo si no es una plantilla (`"example": true`), declara su rol (`calibration` para ajustar
//! el modelo, `validation` para evaluarlo), la muestra (ejemplar del chip) y el instrumento, y todos sus números son finitos y están en las unidades del formato. Un archivo
//! ilegible o inválido es un **error**, no una ausencia de datos.

use std::path::{Path, PathBuf};

use serde_json::Value;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Role {
    Calibration,
    Validation,
}

/// Un punto de C23: el pin bajo prueba con una carga `r_ohm` (a masa si `high`, a VDD si no), la tensión medida en el pin y la VDD medida en el chip.
#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub high: bool,
    pub r_ohm: f64,
    pub v_pin: f64,
    pub vdd: f64,
}

#[derive(Clone, Debug)]
pub struct C23File {
    pub path: PathBuf,
    pub role: Role,
    pub sample: String,
    pub chip: String,
    pub date: String,
    pub instrument: String,
    pub temp_c: f64,
    /// Incertidumbre expandida de la tensión del pin (V), declarada con su cobertura. `None` = no se pudo estimar.
    pub u_volts: Option<f64>,
    pub points: Vec<Point>,
}

/// Lo que hay en la carpeta de resultados de una prueba.
#[derive(Debug, Default)]
pub struct Found {
    pub templates: Vec<PathBuf>,
    pub files: Vec<C23File>,
    /// Archivos ilegibles o inválidos con su causa: son un fallo, no ausencia de datos.
    pub errors: Vec<(PathBuf, String)>,
}

fn num(v: &Value, k: &str) -> Result<f64, String> {
    let x = v.get(k).and_then(Value::as_f64).ok_or_else(|| format!("falta el número `{k}`"))?;
    if x.is_finite() {
        Ok(x)
    } else {
        Err(format!("`{k}` no es finito"))
    }
}

fn text(v: &Value, k: &str) -> Result<String, String> {
    match v.get(k).and_then(Value::as_str).map(str::trim) {
        Some(s) if !s.is_empty() => Ok(s.to_string()),
        _ => Err(format!("falta el texto `{k}`")),
    }
}

/// Valida un archivo de resultados de C23 ya leído como JSON.
pub fn parse_c23(path: &Path, v: &Value) -> Result<C23File, String> {
    if v.get("test").and_then(Value::as_str) != Some("C23") {
        return Err("`test` debe ser \"C23\"".into());
    }
    let role = match v.get("role").and_then(Value::as_str) {
        Some("calibration") => Role::Calibration,
        Some("validation") => Role::Validation,
        other => return Err(format!("`role` debe ser \"calibration\" o \"validation\" (hay {other:?}): sin rol no se sabe si el dato ajusta el modelo o lo evalúa")),
    };
    let u_volts = match v.get("u_volts") {
        None | Some(Value::Null) => None,
        Some(x) => Some(x.as_f64().filter(|u| u.is_finite() && *u >= 0.0).ok_or("`u_volts` debe ser un número finito no negativo (incertidumbre expandida, V)")?),
    };
    let arr = v.get("points").and_then(Value::as_array).ok_or("falta `points`")?;
    if arr.is_empty() {
        return Err("`points` está vacío: un experimento sin puntos no es evidencia".into());
    }
    let mut points = Vec::new();
    for (i, p) in arr.iter().enumerate() {
        let high = match p.get("level").and_then(Value::as_str) {
            Some("high") => true,
            Some("low") => false,
            other => return Err(format!("punto {i}: nivel desconocido {other:?}")),
        };
        let (r_ohm, v_pin, vdd) =
            (num(p, "r_ohm").map_err(|e| format!("punto {i}: {e}"))?, num(p, "v_pin").map_err(|e| format!("punto {i}: {e}"))?, num(p, "vdd").map_err(|e| format!("punto {i}: {e}"))?);
        if r_ohm <= 0.0 || vdd <= 0.0 {
            return Err(format!("punto {i}: la resistencia y VDD deben ser positivas"));
        }
        if !(-0.3..=vdd + 0.3).contains(&v_pin) {
            return Err(format!("punto {i}: {v_pin} V fuera de 0..VDD ({vdd} V): medida o montaje mal"));
        }
        points.push(Point { high, r_ohm, v_pin, vdd });
    }
    Ok(C23File {
        path: path.to_path_buf(),
        role,
        sample: text(v, "sample")?,
        chip: text(v, "chip")?,
        date: text(v, "date")?,
        instrument: text(v, "instrument")?,
        temp_c: num(v, "temp_c")?,
        u_volts,
        points,
    })
}

/// Recorre `dir/*.json`: plantillas aparte, archivos válidos, y errores. Una muestra usada con dos roles es un error (reutilización de datos reservados para ajustar).
pub fn scan_c23(dir: &Path) -> Found {
    let mut f = Found::default();
    let Ok(rd) = std::fs::read_dir(dir) else { return f };
    let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    paths.sort();
    for p in paths {
        let parsed = std::fs::read_to_string(&p).map_err(|e| format!("ilegible: {e}")).and_then(|s| serde_json::from_str::<Value>(&s).map_err(|e| format!("JSON inválido: {e}")));
        match parsed {
            Err(e) => f.errors.push((p, e)),
            Ok(v) if v.get("example").and_then(Value::as_bool) == Some(true) => f.templates.push(p),
            Ok(v) => match parse_c23(&p, &v) {
                Ok(c) => f.files.push(c),
                Err(e) => f.errors.push((p, e)),
            },
        }
    }
    let mut seen: Vec<(String, Role, PathBuf)> = Vec::new();
    let mut dup = Vec::new();
    for c in &f.files {
        for (s, r, other) in &seen {
            if *s == c.sample && *r != c.role {
                dup.push((c.path.clone(), format!("la muestra `{}` ya se usó con el rol contrario en {}: los datos reservados para validar no pueden ajustar el modelo", c.sample, other.display())));
            }
        }
        seen.push((c.sample.clone(), c.role, c.path.clone()));
    }
    for (p, e) in dup {
        f.files.retain(|c| c.path != p);
        f.errors.push((p, e));
    }
    f
}
