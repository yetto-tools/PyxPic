//! M3q: modelo térmico del chip. Dos nodos (unión y cápsula) con la red de resistencias del datasheet (DS40001291H 17.6: TH01 θJA, TH02 θJC) y una capacidad térmica en cada
//! nodo. El calor es la potencia que se disipa **dentro** del chip (TH04-TH06: IDD·VDD más la caída dentro de los drivers y los diodos de protección); lo que el chip entrega a
//! componentes externos no cuenta.
//!
//! Qué es documentado y qué no:
//! * θJA, θJC y TJ (150 °C, «para el cálculo de la potencia derrateada») salen de `electrical.json` y son del fabricante. θJA es un valor típico sin condiciones de placa ni de aire.
//! * Las **capacidades térmicas no están en el datasheet**: [`default_capacities`] da un orden de magnitud por paquete (masa de la cápsula y del dado por el calor específico del
//!   material) y se declara *Estimated*; quien conozca el montaje las cambia con `CircuitBuilder::thermal_capacities`.
//! * El PIC16F887 no tiene apagado térmico: aquí tampoco. TJ no es un umbral de destrucción: superarlo es un aviso y se lleva la cuenta del tiempo de exposición.
use pyxpic_device::ElectricalSpec;

use crate::lines::Confidence;

/// Capacidad térmica (J/K) de la unión (el dado de silicio y su pegado) y de la cápsula con sus patillas para cada paquete: **estimaciones** de orden de magnitud, no datos del
/// fabricante. Dado de ~3 x 3 x 0,3 mm de silicio (2,3 g/cm³ · 0,7 J/g·K ≈ 4 mJ/K) con el pegado; cápsula: masa típica (PDIP40 ≈ 5 g, TQFP44 ≈ 0,4 g, QFN44 ≈ 0,15 g) por ≈ 0,9 J/g·K.
pub fn default_capacities(package: &str) -> Option<(f64, f64)> {
    match package.to_ascii_lowercase().as_str() {
        "pdip40" => Some((0.005, 4.5)),
        "tqfp44" => Some((0.005, 0.36)),
        "qfn44" => Some((0.005, 0.14)),
        "pdip28" => Some((0.004, 2.0)),
        "soic28" => Some((0.004, 0.55)),
        "ssop28" => Some((0.004, 0.25)),
        "qfn28" => Some((0.004, 0.10)),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct Thermal {
    pub package: String,
    /// °C/W, unión a ambiente (TH01) y unión a cápsula (TH02).
    pub theta_ja: f64,
    pub theta_jc: f64,
    /// TH03: la temperatura de unión del cálculo de la potencia derrateada.
    pub tj_max_c: f64,
    /// Potencia total máxima absoluta (W), si el datasheet la da.
    pub pd_abs_w: Option<f64>,
    /// J/K: unión y cápsula.
    pub c_die: f64,
    pub c_case: f64,
    pub capacity_confidence: Confidence,
    tj: f64,
    tc: f64,
    /// La potencia media sobre la constante de tiempo de la unión (W): lo que el chip disipa de forma sostenida, no un pico más corto que lo que tarda la unión en notarlo.
    p_avg: f64,
    pub peak_tj_c: f64,
    pub energy_j: f64,
    /// Segundos acumulados con la unión por encima de TJ.
    pub seconds_over_tj: f64,
    pub elapsed_s: f64,
    soaked: bool,
}

impl Thermal {
    /// `package` es el nombre del paquete (`PDIP40`, `TQFP44`...). `capacities` sustituye a las estimaciones por omisión (J/K: unión, cápsula).
    pub fn from_spec(spec: &ElectricalSpec, package: &str, capacities: Option<(f64, f64)>, ambient_c: f64) -> Result<Thermal, String> {
        let key = package.to_ascii_lowercase();
        let get = |k: String| spec.param(&k).and_then(|p| p.typ).ok_or_else(|| format!("electrical.json: falta {k} (resistencia térmica del paquete {package})"));
        let theta_ja = get(format!("thermal.theta_ja.{key}"))?;
        let theta_jc = get(format!("thermal.theta_jc.{key}"))?;
        if !(theta_ja > theta_jc && theta_jc > 0.0) {
            return Err(format!("{package}: θJA = {theta_ja} °C/W debe ser mayor que θJC = {theta_jc} °C/W"));
        }
        let tj_max_c = spec.param("thermal.tj_max_c").and_then(|p| p.max.or(p.typ)).ok_or("electrical.json: falta thermal.tj_max_c")?;
        let pd_abs_w = spec.param("abs_max.pd_mw").and_then(|p| p.max).map(|mw| mw * 1e-3);
        let (c_die, c_case, capacity_confidence) = match capacities {
            Some((a, b)) => (a, b, Confidence::Estimated),
            None => {
                let (a, b) = default_capacities(&key).ok_or_else(|| format!("sin capacidad térmica estimada para el paquete {package}: indíquela con thermal_capacities"))?;
                (a, b, Confidence::Estimated)
            }
        };
        if !(c_die > 0.0 && c_case > 0.0) {
            return Err("las capacidades térmicas deben ser positivas".into());
        }
        Ok(Thermal { package: package.to_string(), theta_ja, theta_jc, tj_max_c, pd_abs_w, c_die, c_case, capacity_confidence, tj: ambient_c, tc: ambient_c, p_avg: 0.0, peak_tj_c: ambient_c, energy_j: 0.0, seconds_over_tj: 0.0, elapsed_s: 0.0, soaked: false })
    }

    /// Parte con la unión y la cápsula a esta temperatura (un chip que ya venía caliente).
    pub fn soak(&mut self, tj_c: f64) {
        self.tj = tj_c;
        self.tc = tj_c;
        self.peak_tj_c = tj_c;
        self.soaked = true;
    }

    /// Un ejemplar nuevo: toda la historia física del anterior (temperaturas, potencia media, energía, tiempo sobre TJ, tiempo transcurrido, pico) vuelve a cero y parte del ambiente.
    pub fn replace(&mut self, ambient_c: f64) {
        self.tj = ambient_c;
        self.tc = ambient_c;
        self.p_avg = 0.0;
        self.peak_tj_c = ambient_c;
        self.energy_j = 0.0;
        self.seconds_over_tj = 0.0;
        self.elapsed_s = 0.0;
        self.soaked = false;
    }

    /// Antes del primer paso: si no se fijó una temperatura de arranque, el chip está a la del ambiente.
    pub fn start_at(&mut self, ambient_c: f64) {
        if self.elapsed_s == 0.0 && !self.soaked {
            self.tj = ambient_c;
            self.tc = ambient_c;
            self.peak_tj_c = ambient_c;
        }
    }

    pub fn junction_c(&self) -> f64 {
        self.tj
    }

    pub fn case_c(&self) -> f64 {
        self.tc
    }

    pub fn sustained_power_w(&self) -> f64 {
        self.p_avg
    }

    /// Constante de tiempo de la unión respecto a la cápsula (s).
    pub fn die_tau_s(&self) -> f64 {
        self.c_die * self.theta_jc
    }

    /// La temperatura de unión a la que llegaría con esta potencia sostenida y este ambiente.
    pub fn steady_junction_c(&self, ambient_c: f64, watts: f64) -> f64 {
        ambient_c + watts * self.theta_ja
    }

    /// PDER (TH07) a este ambiente.
    pub fn derated_power_w(&self, ambient_c: f64) -> f64 {
        ((self.tj_max_c - ambient_c) / self.theta_ja).max(0.0)
    }

    /// La potencia máxima admisible (nota 3 de 17.6): la menor entre la máxima absoluta y la derrateada.
    pub fn power_limit_w(&self, ambient_c: f64) -> f64 {
        let d = self.derated_power_w(ambient_c);
        self.pd_abs_w.map_or(d, |a| a.min(d))
    }

    /// Las temperaturas (unión, cápsula) tras `dt` segundos con `watts` constantes desde el estado actual, sin cambiarlo. La solución del sistema lineal de dos nodos es exacta.
    fn state_after(&self, ambient_c: f64, watts: f64, dt: f64) -> (f64, f64) {
        // La resistencia cápsula-ambiente no es un dato del datasheet: se toma como θJA − θJC (aproximación del modelo: supone que todo el calor pasa por la cápsula).
        let (rjc, rca) = (self.theta_jc, self.theta_ja - self.theta_jc);
        let (a, b, c) = (1.0 / (self.c_die * rjc), 1.0 / (self.c_case * rjc), 1.0 / (self.c_case * rca));
        // x = T - Ta; dx/dt = A·x + B·P; estado estacionario: (Tj - Ta, Tc - Ta) = (P·θJA, P·Rca)
        let ss = [watts * self.theta_ja, watts * rca];
        let y0 = [self.tj - ambient_c - ss[0], self.tc - ambient_c - ss[1]];
        let m = [[-a, a], [b, -(b + c)]];
        let tr = -(a + b + c);
        let det = a * c;
        let disc = (tr * tr - 4.0 * det).max(0.0).sqrt();
        let (l1, l2) = ((tr + disc) / 2.0, (tr - disc) / 2.0);
        let y = if (l1 - l2).abs() < 1e-300 {
            y0
        } else {
            let (e1, e2) = ((l1 * dt).exp(), (l2 * dt).exp());
            // exp(A·t) = (e^{l1 t}·(A - l2·I) - e^{l2 t}·(A - l1·I)) / (l1 - l2)
            let row = |i: usize| {
                let f = |l: f64, j: usize| m[i][j] - if i == j { l } else { 0.0 };
                (0..2).map(|j| (e1 * f(l2, j) - e2 * f(l1, j)) / (l1 - l2) * y0[j]).sum::<f64>()
            };
            [row(0), row(1)]
        };
        (ambient_c + ss[0] + y[0], ambient_c + ss[1] + y[1])
    }

    /// Avanza `dt` segundos con `watts` constantes y el ambiente a `ambient_c`. La temperatura no depende del paso; el tiempo sobre TJ tampoco: si la unión cruza TJ dentro del paso, se
    /// busca la hora del cruce (se supone un solo cruce por paso: con la potencia constante la unión es monótona salvo un arranque con la cápsula mucho más caliente que la unión).
    pub fn advance(&mut self, ambient_c: f64, watts: f64, dt: f64) {
        if dt <= 0.0 {
            return;
        }
        let was_above = self.tj > self.tj_max_c;
        let (tj, tc) = self.state_after(ambient_c, watts, dt);
        let above = tj > self.tj_max_c;
        self.seconds_over_tj += match (was_above, above) {
            (true, true) => dt,
            (false, false) => 0.0,
            _ => {
                let (mut lo, mut hi) = (0.0, dt);
                for _ in 0..60 {
                    let mid = 0.5 * (lo + hi);
                    if (self.state_after(ambient_c, watts, mid).0 > self.tj_max_c) == was_above {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                let cross = 0.5 * (lo + hi);
                if was_above {
                    cross
                } else {
                    dt - cross
                }
            }
        };
        self.tj = tj;
        self.tc = tc;
        let alpha = 1.0 - (-dt / self.die_tau_s()).exp();
        self.p_avg += alpha * (watts - self.p_avg);
        self.energy_j += watts * dt;
        self.elapsed_s += dt;
        self.peak_tj_c = self.peak_tj_c.max(self.tj);
    }
}
