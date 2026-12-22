//! El modelo eléctrico de un pin de E/S (M3): driver, entrada, fuga, diodos de protección y pull-up débil, con los valores de `electrical.json` y su cita.
//!
//! - **Driver** (equivalente de Thevenin): un pin que saca 1 es una fuente de VDD con una resistencia `roh`; uno que saca 0, una fuente de 0 V con `rol`. Las resistencias salen de
//!   los **dos puntos del datasheet** (VOL con IOL y la caída de VOH con IOH, a VDD = 4,5 V, `dc.vol_v` y `dc.voh_drop_v`): `rol = VOL / IOL`, `roh = caída / IOH`. Con otra VDD la
//!   resistencia de un MOSFET en conducción escala como `1 / (VDD - VT)` (VT = 0,8 V); eso y la temperatura **no están en el datasheet** (laguna L37) hasta que C23 mida la curva.
//!   Si el chip trae las curvas `dc.vol_vs_iol` / `dc.voh_vs_ioh` (medidas con C23), mandan ellas.
//! - **Entrada**: el datasheet da el nivel que **garantiza** un 0 (`VIL` máximo) y un 1 (`VIH` mínimo), no el punto de conmutación. Entre los dos el nivel es indeterminado: el modelo
//!   **conserva el valor anterior** y lo avisa ([`Level::Indeterminate`]). Buffer TTL (`VIL` = 0,8 V y `VIH` = 2,0 V con 4,5 V ≤ VDD ≤ 5,5 V; con menos VDD, 0,15·VDD y 0,25·VDD + 0,8 V) o
//!   Schmitt Trigger (0,2·VDD y 0,8·VDD).
//! - **Fuga** (`dc.iil_io_ua`): corriente constante hacia el pin; **pull-up débil** (`dc.ipur_ua`, medida con VPIN = VSS y VDD = 5 V): una resistencia `VDD / IPUR` a VDD.
//! - **Diodos de protección** a VDD y a VSS: conducen cuando el pin se sale del rango (con la tensión de un diodo de silicio).

use pyxpic_device::{ElectricalSpec, Param};

/// VT del MOSFET de salida para escalar su resistencia con VDD (supuesto, laguna L37).
const VT: f64 = 0.8;
/// Corrientes de prueba de VOL y VOH del datasheet (DS40001291H tabla 17-4, D080 y D090): IOL = 8,5 mA y IOH = -3,0 mA, ambas con VDD = 4,5 V.
const IOL_TEST_A: f64 = 8.5e-3;
const IOH_TEST_A: f64 = 3.0e-3;
const VDD_TEST: f64 = 4.5;

/// El tipo de buffer de entrada.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Buffer {
    Ttl,
    Schmitt,
}

/// Lo que ve la lógica digital en el pin.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Level {
    Low,
    High,
    /// Entre VIL y VIH: el modelo conserva el nivel anterior y lo avisa.
    Indeterminate(bool),
}

impl Level {
    pub fn as_bool(self) -> bool {
        match self {
            Level::Low => false,
            Level::High => true,
            Level::Indeterminate(prev) => prev,
        }
    }
}

/// Los límites absolutos de un pin y su cita (para el monitor de esfuerzo).
#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    pub value: f64,
    pub cite: String,
}

/// Una serie medida de VOL o VOH a una VDD: puntos (corriente en A, tensión en V) ya normalizados, con la corriente creciente. La tensión de VOH es la **caída desde VDD**.
#[derive(Clone, Debug)]
pub struct Series {
    pub vdd: f64,
    pub points: Vec<[f64; 2]>,
}

impl Series {
    /// La mayor corriente medida (A): por encima la tensión es una extrapolación lineal, no un dato.
    pub fn max_amps(&self) -> f64 {
        self.points[self.points.len() - 1][0]
    }
}

/// Dos series se consideran de la misma VDD si difieren menos que esto (V). Entre series distintas no se interpola.
pub const SERIES_VDD_TOL: f64 = 0.05;

fn amps_factor(unit: &str) -> Result<f64, String> {
    match unit {
        "A" => Ok(1.0),
        "mA" => Ok(1e-3),
        "uA" | "µA" => Ok(1e-6),
        other => Err(format!("unidad de corriente `{other}` ambigua o desconocida (se admiten exactamente A, mA y µA)")),
    }
}

/// Lee las series de una curva `dc.vol_vs_iol@<VDD>V` o `dc.voh_vs_ioh@<VDD>V` y normaliza sus unidades a A y V (una sola vez, aquí).
fn parse_series(spec: &ElectricalSpec, base: &str, high: bool) -> Result<Vec<Series>, String> {
    let mut out: Vec<Series> = Vec::new();
    for (key, c) in &spec.curves {
        if !key.starts_with(base) {
            continue;
        }
        let rest = &key[base.len()..];
        let vdd: f64 = rest
            .strip_prefix("@")
            .and_then(|r| r.strip_suffix('V'))
            .and_then(|r| r.parse().ok())
            .filter(|v: &f64| v.is_finite() && *v > 0.0)
            .ok_or_else(|| format!("curva `{key}`: debe llevar su VDD en el nombre (`{base}@5.00V`): una serie sin condición no se usa"))?;
        let k = amps_factor(&c.x).map_err(|e| format!("curva `{key}`: eje X: {e}"))?;
        let want_y = if high { "V_below_VDD" } else { "V" };
        if c.y != want_y {
            return Err(format!("curva `{key}`: el eje Y debe ser `{want_y}` ({}), no `{}`", if high { "caída desde VDD" } else { "tensión del pin" }, c.y));
        }
        if c.points.len() < 2 {
            return Err(format!("curva `{key}`: necesita al menos dos puntos"));
        }
        let pts: Vec<[f64; 2]> = c.points.iter().map(|p| [p[0] * k, p[1]]).collect();
        for (i, p) in pts.iter().enumerate() {
            if !p[0].is_finite() || !p[1].is_finite() || p[0] <= 0.0 || p[1] < 0.0 {
                return Err(format!("curva `{key}`: punto {i} no válido ({}, {}): la corriente es positiva y finita y la tensión no es negativa", p[0], p[1]));
            }
            if i > 0 && p[0] <= pts[i - 1][0] {
                return Err(format!("curva `{key}`: la corriente debe crecer estrictamente (puntos {} y {i})", i - 1));
            }
        }
        if out.iter().any(|s| (s.vdd - vdd).abs() < SERIES_VDD_TOL) {
            return Err(format!("curva `{key}`: ya hay otra serie a esa VDD"));
        }
        out.push(Series { vdd, points: pts });
    }
    Ok(out)
}

#[derive(Clone, Debug)]
pub struct PinSpec {
    rol_ref: f64,
    roh_ref: f64,
    leak_a: f64,
    ipur_a: f64,
    cio_f: f64,
    curve_vol: Vec<Series>,
    curve_voh: Vec<Series>,
    pub sink_max_a: Limit,
    pub source_max_a: Limit,
    pub clamp_max_a: Limit,
    pub over_vdd_v: Limit,
    pub under_vss_v: Limit,
}

fn cite_of(spec: &ElectricalSpec, key: &str) -> String {
    spec.param(key).map(|p| format!("{} p.{}{}", p.cite.doc, p.cite.page, p.cite.table.as_ref().map(|t| format!(" ({t})")).unwrap_or_default())).unwrap_or_else(|| key.to_string())
}

/// La curva pasa por el origen (sin corriente no hay caída). Más allá del último punto se **extrapola** con la pendiente (resistencia) del último tramo: quedarse en el último
/// valor daría un driver de resistencia casi nula a corrientes enormes. Esa zona no está medida y `Series::max_amps` la delimita.
fn interp(points: &[[f64; 2]], x: f64) -> f64 {
    if x <= points[0][0] {
        return points[0][1] * x.max(0.0) / points[0][0];
    }
    for w in points.windows(2) {
        if x <= w[1][0] {
            let t = (x - w[0][0]) / (w[1][0] - w[0][0]);
            return w[0][1] + t * (w[1][1] - w[0][1]);
        }
    }
    let n = points.len();
    let (a, b) = (points[n - 2], points[n - 1]);
    b[1] + (x - b[0]) * (b[1] - a[1]) / (b[0] - a[0])
}

impl PinSpec {
    /// Construye el modelo desde `electrical.json`. Falla (con el nombre del parámetro) si falta un dato que el modelo necesita.
    pub fn from_spec(spec: &ElectricalSpec) -> Result<PinSpec, String> {
        let get = |key: &str, pick: fn(&Param) -> Option<f64>| spec.param(key).and_then(pick).ok_or_else(|| format!("electrical.json: falta {key}"));
        let vol = get("dc.vol_v", |p| p.max)?;
        let drop = get("dc.voh_drop_v", |p| p.max)?;
        let leak = spec.param("dc.iil_io_ua").and_then(|p| p.typ.or(p.max)).unwrap_or(0.0) * 1e-6;
        let ipur = spec.param("dc.ipur_ua").and_then(|p| p.typ).unwrap_or(0.0) * 1e-6;
        let cio = spec.param("dc.cio_pf").and_then(|p| p.max).unwrap_or(0.0) * 1e-12;
        let limit = |key: &str| -> Result<Limit, String> { Ok(Limit { value: get(key, |p| p.max)?, cite: cite_of(spec, key) }) };
        Ok(PinSpec {
            rol_ref: vol / IOL_TEST_A,
            roh_ref: drop / IOH_TEST_A,
            leak_a: leak,
            ipur_a: ipur,
            cio_f: cio,
            curve_vol: parse_series(spec, "dc.vol_vs_iol", false)?,
            curve_voh: parse_series(spec, "dc.voh_vs_ioh", true)?,
            sink_max_a: Limit { value: limit("abs_max.pin_sink_ma")?.value * 1e-3, cite: cite_of(spec, "abs_max.pin_sink_ma") },
            source_max_a: Limit { value: limit("abs_max.pin_source_ma")?.value * 1e-3, cite: cite_of(spec, "abs_max.pin_source_ma") },
            clamp_max_a: Limit { value: limit("abs_max.iik_ma")?.value * 1e-3, cite: cite_of(spec, "abs_max.iik_ma") },
            over_vdd_v: limit("abs_max.vpin_over_vdd_v")?,
            under_vss_v: Limit { value: 0.3, cite: cite_of(spec, "abs_max.vpin_over_vdd_v") },
        })
    }

    /// Una copia con las resistencias del driver multiplicadas (`rol_k` para el 0, `roh_k` para el 1) y la fuga y el pull-up cambiados (si se dan): el modelo de un chip concreto.
    pub fn scaled(&self, rol_k: f64, roh_k: f64, leak_a: Option<f64>, ipur_a: Option<f64>) -> PinSpec {
        let mut p = self.clone();
        p.rol_ref *= rol_k;
        p.roh_ref *= roh_k;
        p.leak_a = leak_a.unwrap_or(p.leak_a);
        p.ipur_a = ipur_a.unwrap_or(p.ipur_a);
        p
    }

    fn scale(vdd: f64) -> f64 {
        (VDD_TEST - VT) / (vdd - VT).max(0.1)
    }

    /// Resistencia del driver con el pin en 0 (`low`) o en 1, a esa VDD.
    pub fn driver_ohms(&self, high: bool, vdd: f64) -> f64 {
        if high {
            self.roh_ref * Self::scale(vdd)
        } else {
            self.rol_ref * Self::scale(vdd)
        }
    }

    /// La tensión del pin con el driver en 1 (o 0) entregando (o absorbiendo) `amps`, sacada de la curva medida si el chip la trae y si no del equivalente de Thevenin.
    pub fn driver_volts(&self, high: bool, vdd: f64, amps: f64) -> f64 {
        match self.series(high, vdd) {
            Some(s) => {
                let v = interp(&s.points, amps.abs());
                if high {
                    vdd - v
                } else {
                    v
                }
            }
            None if high => vdd - amps * self.driver_ohms(true, vdd),
            None => amps * self.driver_ohms(false, vdd),
        }
    }

    /// La serie medida a esta VDD (con tolerancia `SERIES_VDD_TOL`), si la hay. Sin ella el modelo es el de Thevenin del datasheet: no se mezclan ni se interpolan VDD.
    pub fn series(&self, high: bool, vdd: f64) -> Option<&Series> {
        let list = if high { &self.curve_voh } else { &self.curve_vol };
        list.iter().find(|s| (s.vdd - vdd).abs() < SERIES_VDD_TOL)
    }

    /// ¿Hay alguna curva medida de este chip?
    pub fn has_curves(&self) -> bool {
        !self.curve_vol.is_empty() || !self.curve_voh.is_empty()
    }

    /// La resistencia con que el driver participa en la red cuando entrega o absorbe `amps`: la secante `V(I)/I` de la serie medida a esa VDD, o la de Thevenin.
    pub fn driver_ohms_at(&self, high: bool, vdd: f64, amps: f64) -> f64 {
        match self.series(high, vdd) {
            Some(s) => {
                let i = amps.abs().max(s.points[0][0] * 1e-3);
                interp(&s.points, i) / i
            }
            None => self.driver_ohms(high, vdd),
        }
    }

    /// Fuga del pin (A): corriente que entra al pin, constante.
    pub fn leak_a(&self) -> f64 {
        self.leak_a
    }

    /// La resistencia del pull-up débil a VDD, si el chip da su corriente: `VDD / IPUR` (IPUR se midió a VDD = 5 V y VPIN = VSS).
    pub fn pullup_ohms(&self) -> Option<f64> {
        (self.ipur_a > 0.0).then(|| 5.0 / self.ipur_a)
    }

    /// Capacidad del pin (F), el máximo del datasheet.
    pub fn cap_f(&self) -> f64 {
        self.cio_f
    }

    /// Los umbrales del buffer a esa VDD: (VIL máximo, VIH mínimo).
    pub fn thresholds(buffer: Buffer, vdd: f64) -> (f64, f64) {
        match buffer {
            Buffer::Schmitt => (0.2 * vdd, 0.8 * vdd),
            Buffer::Ttl if (4.5..=5.5).contains(&vdd) => (0.8, 2.0),
            Buffer::Ttl => (0.15 * vdd, 0.25 * vdd + 0.8),
        }
    }

    /// Lo que lee la lógica con `v` en el pin; `prev` es el nivel anterior (se conserva en la zona indeterminada).
    pub fn read(buffer: Buffer, vdd: f64, v: f64, prev: bool) -> Level {
        let (vil, vih) = Self::thresholds(buffer, vdd);
        if v >= vih {
            Level::High
        } else if v <= vil {
            Level::Low
        } else {
            Level::Indeterminate(prev)
        }
    }
}

/// Un escalón de lo que hay fuera del pin: desde `at`, una fuente de `volts` con `ohms` en serie (un driver externo, un pulsador con su resistencia, un divisor).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ExternalStep {
    pub at: crate::SimTime,
    pub volts: f64,
    pub ohms: f64,
}

/// Convierte lo que hay fuera de un pin **de entrada** (fuentes con resistencia y la capacidad `cap_f` del pin y de lo que cuelga) en los flancos digitales que ve el
/// chip: cada escalón carga el condensador con `τ = R·C` y el flanco cae en el instante en que la tensión cruza `VIH` (subiendo) o `VIL` (bajando), calculado en forma
/// cerrada con la red de nodos. Entre `VIL` y `VIH` el nivel no cambia. `v0` es la tensión del pin antes del primer escalón. El primer elemento es el nivel inicial.
pub fn input_wave(buffer: Buffer, vdd: f64, cap_f: f64, v0: f64, steps: &[ExternalStep]) -> Vec<(crate::SimTime, Option<bool>)> {
    use crate::net::{Element, Net};
    let (vil, vih) = PinSpec::thresholds(buffer, vdd);
    let mut out = Vec::new();
    let Some(first) = steps.first() else { return out };
    let mut v = v0;
    let mut level = PinSpec::read(buffer, vdd, v0, false).as_bool();
    out.push((first.at, Some(level)));
    for (k, s) in steps.iter().enumerate() {
        let mut net = Net::new(1);
        net.add(Element::Source { node: 1, volts: s.volts, ohms: s.ohms });
        net.add(Element::Capacitor { node: 1, farads: cap_f });
        let next = steps.get(k + 1).map(|n| n.at.ps().saturating_sub(s.at.ps()) as f64 * 1e-12);
        let target = if level { vil } else { vih };
        let dt = net.time_to_cross(1, v, target).ok().flatten();
        if let Some(dt) = dt.filter(|dt| next.map_or(true, |n| *dt <= n)) {
            level = !level;
            out.push((s.at.plus_ps((dt * 1e12).round() as u64), Some(level)));
        }
        if let Some(n) = next {
            v = net.rc_voltage(1, v, n).unwrap_or(s.volts);
        }
    }
    out
}
