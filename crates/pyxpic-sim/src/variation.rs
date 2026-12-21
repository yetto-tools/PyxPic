//! La variación por chip (M3f): cada instancia sortea sus parámetros dentro de lo que garantiza el datasheet (`electrical.json`), de forma reproducible con la semilla.
//!
//! Cada parámetro usa **su propio flujo** del generador (derivado de la semilla y del nombre de la clave): agregar o quitar parámetros no cambia lo que sale de los demás.
//!
//! Cómo se sortea un parámetro según los valores que da el datasheet (supuestos de modelo, laguna L41):
//! - **mín y máx** (con o sin típico): normal centrada en el típico (o en el punto medio) con σ = (máx - mín)/6, truncada a [mín, máx].
//! - **típico y máx**: típico + |normal|·σ con σ = (máx - típ)/3, sin pasar de máx. **Típico y mín**: lo mismo hacia abajo.
//! - **solo máx**: uniforme en [0,5·máx, máx] (un chip real rara vez está justo en la garantía). **Solo mín**: uniforme en [mín, 1,5·mín].
//! - **solo típico**: el típico.
//!
//! Los `abs_max.*` y `thermal.*` son límites y no se sortean.

use std::collections::BTreeMap;

use pyxpic_device::{ElectricalSpec, Param};

use crate::pin::PinSpec;
use crate::rng::Rng;

/// El número de flujo de una clave (FNV-1a de 64 bits): estable entre corridas y entre versiones.
fn stream_of(key: &str) -> u64 {
    key.bytes().fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3))
}

/// El factor `1 + tol·u` de un componente con tolerancia `tol` (por ejemplo 0,05 = ±5 %): `u` es uniforme en [-1, 1] y reproducible con la semilla y el nombre del componente.
/// (La distribución dentro de la tolerancia es un supuesto: los fabricantes dan el límite, no la forma.)
pub fn tolerance_factor(seed: u64, name: &str, tol: f64) -> f64 {
    1.0 + tol * (Rng::stream(seed, stream_of(&format!("part:{name}"))).next_f64() * 2.0 - 1.0)
}

/// Una normal estándar (Box-Muller).
fn normal(r: &mut Rng) -> f64 {
    let u1 = 1.0 - r.next_f64();
    let u2 = r.next_f64();
    (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
}

/// El valor de `p` para la instancia `seed` (la clave fija el flujo).
pub fn sample(p: &Param, key: &str, seed: u64) -> f64 {
    let mut r = Rng::stream(seed, stream_of(key));
    match (p.min, p.typ, p.max) {
        (Some(lo), t, Some(hi)) => (t.unwrap_or((lo + hi) / 2.0) + normal(&mut r) * (hi - lo) / 6.0).clamp(lo, hi),
        (None, Some(t), Some(hi)) => (t + normal(&mut r).abs() * (hi - t) / 3.0).min(hi),
        (Some(lo), Some(t), None) => (t - normal(&mut r).abs() * (t - lo) / 3.0).max(lo),
        (None, None, Some(hi)) => hi * (0.5 + 0.5 * r.next_f64()),
        (Some(lo), None, None) => lo * (1.0 + 0.5 * r.next_f64()),
        (None, Some(t), None) => t,
        (None, None, None) => 0.0,
    }
}

/// Los parámetros sorteados de un chip.
#[derive(Clone, Debug)]
pub struct ChipVariation {
    pub seed: u64,
    values: BTreeMap<String, f64>,
}

impl ChipVariation {
    pub fn draw(spec: &ElectricalSpec, seed: u64) -> ChipVariation {
        let values = spec.params.iter().filter(|(k, _)| !k.starts_with("abs_max.") && !k.starts_with("thermal.")).map(|(k, p)| (k.clone(), sample(p, k, seed))).collect();
        ChipVariation { seed, values }
    }

    pub fn get(&self, key: &str) -> Option<f64> {
        self.values.get(key).copied()
    }

    /// El modelo de pin de este chip: las resistencias del driver escalan con lo que el chip sorteó de VOL y de la caída de VOH respecto al máximo del datasheet, y la
    /// fuga y el pull-up valen lo sorteado.
    pub fn pin_spec(&self, base: &PinSpec, spec: &ElectricalSpec) -> PinSpec {
        let k = |key: &str| match (self.get(key), spec.param(key).and_then(|p| p.max)) {
            (Some(v), Some(m)) if m > 0.0 => v / m,
            _ => 1.0,
        };
        base.scaled(k("dc.vol_v"), k("dc.voh_drop_v"), self.get("dc.iil_io_ua").map(|u| u * 1e-6), self.get("dc.ipur_ua").map(|u| u * 1e-6))
    }
}
