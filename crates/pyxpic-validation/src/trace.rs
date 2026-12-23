//! Comparación de trazas temporales: el **primer instante de divergencia** y las métricas de error. Las trazas se comparan desde un origen común y sin desplazarlas en el
//! tiempo (un retardo no se oculta); los flancos perdidos o añadidos se cuentan aparte.

use crate::Status;

#[derive(Clone, Debug, PartialEq)]
pub struct Trace {
    pub name: String,
    pub unit: String,
    /// Tiempos en segundos, crecientes.
    pub t: Vec<f64>,
    pub v: Vec<f64>,
}

impl Trace {
    pub fn new(name: &str, unit: &str, t: Vec<f64>, v: Vec<f64>) -> Result<Trace, String> {
        if t.len() != v.len() || t.is_empty() {
            return Err(format!("traza `{name}`: tiempos y valores deben tener la misma longitud y no estar vacíos"));
        }
        if t.iter().chain(&v).any(|x| !x.is_finite()) {
            return Err(format!("traza `{name}`: hay valores no finitos"));
        }
        if t.windows(2).any(|w| w[1] <= w[0]) {
            return Err(format!("traza `{name}`: los tiempos deben crecer estrictamente"));
        }
        Ok(Trace { name: name.into(), unit: unit.into(), t, v })
    }

    /// El valor interpolado linealmente en `t` (`None` fuera del rango de la traza).
    pub fn at(&self, t: f64) -> Option<f64> {
        let (first, last) = (self.t[0], self.t[self.t.len() - 1]);
        if t < first - 1e-15 || t > last + 1e-15 {
            return None;
        }
        let i = self.t.partition_point(|x| *x <= t);
        if i == 0 {
            return Some(self.v[0]);
        }
        if i >= self.t.len() {
            return Some(self.v[self.v.len() - 1]);
        }
        let (t0, t1) = (self.t[i - 1], self.t[i]);
        Some(self.v[i - 1] + (self.v[i] - self.v[i - 1]) * (t - t0) / (t1 - t0))
    }

    /// La traza hasta `t_end` (con el punto final interpolado). `None` si no llega hasta `t_end`: recortar nunca inventa datos que no hay.
    pub fn clip_end(&self, t_end: f64) -> Option<Trace> {
        let v_end = self.at(t_end)?;
        let (mut t, mut v): (Vec<f64>, Vec<f64>) = self.t.iter().zip(&self.v).filter(|(x, _)| **x < t_end).map(|(a, b)| (*a, *b)).unzip();
        t.push(t_end);
        v.push(v_end);
        Trace::new(&self.name, &self.unit, t, v).ok()
    }

    /// La traza desde `t_start` (con el punto inicial interpolado). `None` si no llega a `t_start`.
    pub fn clip_start(&self, t_start: f64) -> Option<Trace> {
        let v0 = self.at(t_start)?;
        let (mut t, mut v) = (vec![t_start], vec![v0]);
        for (x, y) in self.t.iter().zip(&self.v).filter(|(x, _)| **x > t_start) {
            t.push(*x);
            v.push(*y);
        }
        Trace::new(&self.name, &self.unit, t, v).ok()
    }

    /// Los instantes en que la traza cruza `threshold` (interpolados): `(tiempo, subiendo)`.
    pub fn edges(&self, threshold: f64) -> Vec<(f64, bool)> {
        let mut out = Vec::new();
        for i in 1..self.t.len() {
            let (a, b) = (self.v[i - 1] - threshold, self.v[i] - threshold);
            if (a < 0.0 && b >= 0.0) || (a >= 0.0 && b < 0.0) {
                out.push((self.t[i - 1] + (self.t[i] - self.t[i - 1]) * (-a) / (b - a), b >= 0.0));
            }
        }
        out
    }
}

/// La tolerancia admitida en cada punto: `abs + rel·|referencia|`.
#[derive(Copy, Clone, Debug)]
pub struct Tolerance {
    pub abs: f64,
    pub rel: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Divergence {
    pub t: f64,
    pub reference: f64,
    pub got: f64,
    pub error: f64,
}

#[derive(Clone, Debug)]
pub struct TraceDiff {
    pub samples: usize,
    /// Muestras de la traza evaluada que caen fuera del rango de la referencia (no se pueden comparar).
    pub uncovered: usize,
    pub max_abs: f64,
    pub mean_abs: f64,
    pub first_divergence: Option<Divergence>,
    pub status: Status,
}

/// Compara `got` con `reference` en **los instantes de las dos trazas** (cada una interpolada en las muestras de la otra): una perturbación que una de las dos resuelve
/// y la otra no queda a la vista. `FAIL` si algún punto excede la tolerancia, `INCONCLUSIVE` si alguna muestra no tiene contraparte (rangos distintos), `PASS` si no.
/// Trazas con unidades distintas no se comparan (`Err`). Un pulso que cae entre las muestras de **ambas** trazas no se puede detectar: la resolución es la de las muestras.
pub fn compare(reference: &Trace, got: &Trace, tol: Tolerance) -> Result<TraceDiff, String> {
    if reference.unit != got.unit {
        return Err(format!("unidades incompatibles: `{}` en {} y `{}` en {}", reference.name, reference.unit, got.name, got.unit));
    }
    let mut times: Vec<f64> = reference.t.iter().chain(&got.t).copied().collect();
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    times.dedup();
    let (mut n, mut uncovered, mut sum, mut max) = (0usize, 0usize, 0.0f64, 0.0f64);
    let mut first = None;
    for t in times {
        let (Some(r), Some(g)) = (reference.at(t), got.at(t)) else {
            uncovered += 1;
            continue;
        };
        n += 1;
        let e = g - r;
        sum += e.abs();
        max = max.max(e.abs());
        if first.is_none() && e.abs() > tol.abs + tol.rel * r.abs() {
            first = Some(Divergence { t, reference: r, got: g, error: e });
        }
    }
    let status = if first.is_some() {
        Status::Fail
    } else if uncovered > 0 || n == 0 {
        Status::Inconclusive
    } else {
        Status::Pass
    };
    Ok(TraceDiff { samples: n, uncovered, max_abs: max, mean_abs: if n > 0 { sum / n as f64 } else { 0.0 }, first_divergence: first, status })
}

#[derive(Clone, Debug, PartialEq)]
pub struct EdgeDiff {
    pub reference: usize,
    pub got: usize,
    /// Flancos de la referencia sin uno de la misma polaridad a menos de `tol_s` en la traza evaluada.
    pub missing: Vec<f64>,
    /// Flancos de la traza evaluada sin pareja en la referencia.
    pub extra: Vec<f64>,
    pub max_shift_s: f64,
    pub status: Status,
}

/// Compara los cruces de `threshold`: cada flanco de la referencia debe tener uno de la misma polaridad a menos de `tol_s`; los sobrantes se informan como añadidos.
pub fn compare_edges(reference: &Trace, got: &Trace, threshold: f64, tol_s: f64) -> Result<EdgeDiff, String> {
    if reference.unit != got.unit {
        return Err(format!("unidades incompatibles: {} y {}", reference.unit, got.unit));
    }
    let (re, ge) = (reference.edges(threshold), got.edges(threshold));
    let mut used = vec![false; ge.len()];
    let (mut missing, mut shift) = (Vec::new(), 0.0f64);
    for (t, up) in &re {
        let best = ge.iter().enumerate().filter(|(i, (g, u))| !used[*i] && u == up && (g - t).abs() <= tol_s).min_by(|a, b| (a.1 .0 - t).abs().partial_cmp(&(b.1 .0 - t).abs()).unwrap());
        match best {
            Some((i, (g, _))) => {
                used[i] = true;
                shift = shift.max((g - t).abs());
            }
            None => missing.push(*t),
        }
    }
    let extra: Vec<f64> = ge.iter().enumerate().filter(|(i, _)| !used[*i]).map(|(_, (t, _))| *t).collect();
    let status = if missing.is_empty() && extra.is_empty() { Status::Pass } else { Status::Fail };
    Ok(EdgeDiff { reference: re.len(), got: ge.len(), missing, extra, max_shift_s: shift, status })
}
