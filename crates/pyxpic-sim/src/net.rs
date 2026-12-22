//! La red de nodos (M3b): resuelve la tensión de cada nodo y los flancos RC sin integrar paso a paso.
//!
//! Los nodos son `1..=n`; el nodo `0` es masa. Los elementos son lineales (y el diodo, resuelto con Newton): fuente de tensión con su resistencia serie (un driver de pin, una fuente de alimentación),
//! resistencia entre dos nodos, fuente de corriente y condensador a masa. La tensión de continua sale de un análisis nodal (eliminación de Gauss con pivote parcial);
//! con los condensadores abiertos.
//!
//! **Flancos RC**: para un nodo, el resto de la red es un equivalente de Thevenin (`veq`, `req`) y el condensador total `c` del nodo lo carga con `τ = req·c`.
//! `V(t) = veq + (v0 - veq)·e^(-t/τ)`, y el instante en que cruza un umbral se calcula en cerrado: `t = -τ·ln((target - veq)/(v0 - veq))`.
//! Esto es **exacto si solo ese nodo tiene condensador**; si otros nodos también lo tienen se toman en su régimen permanente (aproximación, laguna L38).

/// Resistencia mínima de una fuente (evita conductancias infinitas).
const MIN_OHMS: f64 = 1e-3;
/// Resistencia mínima de un elemento pasivo (los condensadores de la integración temporal son resistencias muy pequeñas).
const MIN_RESISTOR_OHMS: f64 = 1e-9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Element {
    /// Fuente de tensión `volts` con resistencia serie `ohms` conectada al nodo.
    Source { node: usize, volts: f64, ohms: f64 },
    /// Resistencia entre dos nodos (0 = masa).
    Resistor { a: usize, b: usize, ohms: f64 },
    /// Fuente de corriente que **entra** en el nodo.
    Current { node: usize, amps: f64 },
    /// Condensador del nodo a masa.
    Capacitor { node: usize, farads: f64 },
    /// Diodo de Shockley `I = is·(e^(V/nvt) - 1)` de `anode` a `cathode` (un LED es un diodo con otra `is` y `nvt`; ver [`Element::led`]).
    Diode { anode: usize, cathode: usize, is: f64, nvt: f64 },
}

/// La conductancia mínima en paralelo con cada diodo (ayuda a la convergencia, como GMIN de SPICE).
const GMIN: f64 = 1e-12;
/// Tensión térmica a 300 K.
pub const VT_300K: f64 = 0.025852;

impl Element {
    /// Un diodo que a `amps` tiene `volts` de caída directa con el factor de idealidad `n`: `is = amps / (e^(volts/nvt) - 1)`.
    pub fn diode_through(anode: usize, cathode: usize, volts: f64, amps: f64, n: f64) -> Element {
        let nvt = n * VT_300K;
        Element::Diode { anode, cathode, is: amps / ((volts / nvt).exp() - 1.0), nvt }
    }

    /// Un LED con caída `vf` a la corriente `if_a` (n = 2, típico de LED de GaAsP/GaN en el rango de uso).
    pub fn led(anode: usize, cathode: usize, vf: f64, if_a: f64) -> Element {
        Element::diode_through(anode, cathode, vf, if_a, 2.0)
    }
}

/// Limita el salto de la tensión de una unión entre iteraciones de Newton (`pnjlim` de SPICE) para que `exp` no desborde.
fn pnjlim(vnew: f64, vold: f64, vt: f64, is: f64) -> f64 {
    let vcrit = vt * (vt / (std::f64::consts::SQRT_2 * is)).ln();
    if vnew > vcrit && (vnew - vold).abs() > 2.0 * vt {
        if vold > 0.0 {
            let arg = 1.0 + (vnew - vold) / vt;
            if arg > 0.0 {
                vold + vt * arg.ln()
            } else {
                vcrit
            }
        } else {
            vt * (vnew / vt).ln()
        }
    } else {
        vnew
    }
}

#[derive(Clone, Debug, Default)]
pub struct Net {
    nodes: usize,
    elements: Vec<Element>,
}

impl Net {
    pub fn new(nodes: usize) -> Net {
        Net { nodes, elements: Vec::new() }
    }

    pub fn add(&mut self, e: Element) -> usize {
        self.elements.push(e);
        self.elements.len() - 1
    }

    pub fn set(&mut self, i: usize, e: Element) {
        self.elements[i] = e;
    }

    pub fn nodes(&self) -> usize {
        self.nodes
    }

    fn check(&self, n: usize) {
        assert!(n <= self.nodes, "el nodo {n} no existe (hay {})", self.nodes);
    }

    /// La matriz de conductancias (`n`×`n`, sin masa) y el vector de corrientes inyectadas.
    fn stamp(&self, vds: &[f64]) -> (Vec<Vec<f64>>, Vec<f64>) {
        let mut nd = 0;
        let n = self.nodes;
        let mut g = vec![vec![0.0; n]; n];
        let mut i = vec![0.0; n];
        let conduct = |g: &mut Vec<Vec<f64>>, a: usize, b: usize, y: f64| {
            if a > 0 {
                g[a - 1][a - 1] += y;
            }
            if b > 0 {
                g[b - 1][b - 1] += y;
            }
            if a > 0 && b > 0 {
                g[a - 1][b - 1] -= y;
                g[b - 1][a - 1] -= y;
            }
        };
        for e in &self.elements {
            match *e {
                Element::Source { node, volts, ohms } => {
                    self.check(node);
                    let y = 1.0 / ohms.max(MIN_OHMS);
                    conduct(&mut g, node, 0, y);
                    if node > 0 {
                        i[node - 1] += volts * y;
                    }
                }
                Element::Resistor { a, b, ohms } => {
                    self.check(a);
                    self.check(b);
                    // (el condensador de un paso de 1 ns con 10 µF es una resistencia de 0,1 mΩ: no se recorta como una fuente)
                    conduct(&mut g, a, b, 1.0 / ohms.max(MIN_RESISTOR_OHMS));
                }
                Element::Current { node, amps } => {
                    self.check(node);
                    if node > 0 {
                        i[node - 1] += amps;
                    }
                }
                Element::Capacitor { node, .. } => self.check(node),
                Element::Diode { anode, cathode, is, nvt } => {
                    self.check(anode);
                    self.check(cathode);
                    let vd = vds[nd];
                    nd += 1;
                    let ex = (vd / nvt).exp();
                    let gd = is / nvt * ex + GMIN;
                    let ieq = is * (ex - 1.0) + GMIN * vd - gd * vd;
                    conduct(&mut g, anode, cathode, gd);
                    if anode > 0 {
                        i[anode - 1] -= ieq;
                    }
                    if cathode > 0 {
                        i[cathode - 1] += ieq;
                    }
                }
            }
        }
        (g, i)
    }

    /// Las tensiones de los nodos `1..=n` en continua. Error si un nodo queda flotante (sin camino a masa ni a una fuente).
    pub fn solve_dc(&self) -> Result<Vec<f64>, String> {
        let mut vds = vec![0.0; self.diodes()];
        for _ in 0..200 {
            let (g, i) = self.stamp(&vds);
            let v = solve(g, i).map_err(|node| format!("el nodo {} está flotante (sin camino a masa)", node + 1))?;
            if vds.is_empty() {
                return Ok(v);
            }
            let mut done = true;
            for (k, (vd_old, new)) in vds.iter_mut().zip(self.junction_volts(&v)).enumerate() {
                let (is, nvt) = self.diode_params(k);
                let lim = pnjlim(new, *vd_old, nvt, is);
                done &= (lim - new).abs() < 1e-12 && (new - *vd_old).abs() < 1e-9;
                *vd_old = lim;
            }
            if done {
                return Ok(v);
            }
        }
        Err("el análisis no convergió (diodos)".to_string())
    }

    fn diodes(&self) -> usize {
        self.elements.iter().filter(|e| matches!(e, Element::Diode { .. })).count()
    }

    fn diode_params(&self, k: usize) -> (f64, f64) {
        self.elements.iter().filter_map(|e| if let Element::Diode { is, nvt, .. } = *e { Some((is, nvt)) } else { None }).nth(k).unwrap()
    }

    fn junction_volts(&self, v: &[f64]) -> Vec<f64> {
        let at = |n: usize| if n == 0 { 0.0 } else { v[n - 1] };
        self.elements.iter().filter_map(|e| if let Element::Diode { anode, cathode, .. } = *e { Some(at(anode) - at(cathode)) } else { None }).collect()
    }

    /// La corriente (A) por un elemento con las tensiones de nodo `v` (de [`Net::solve_dc`]): la que va de `a` a `b` en resistencia y diodo (ánodo a cátodo) y la que
    /// **sale** de la fuente hacia su nodo. Cero para condensadores (continua) y fuentes de corriente: es su valor.
    pub fn current(&self, idx: usize, v: &[f64]) -> f64 {
        let at = |n: usize| if n == 0 { 0.0 } else { v[n - 1] };
        match self.elements[idx] {
            Element::Source { node, volts, ohms } => (volts - at(node)) / ohms.max(MIN_OHMS),
            Element::Resistor { a, b, ohms } => (at(a) - at(b)) / ohms.max(MIN_RESISTOR_OHMS),
            Element::Current { amps, .. } => amps,
            Element::Capacitor { .. } => 0.0,
            Element::Diode { anode, cathode, is, nvt } => is * (((at(anode) - at(cathode)) / nvt).exp() - 1.0),
        }
    }

    /// El equivalente de Thevenin visto desde `node`: (tensión en vacío, resistencia).
    pub fn thevenin(&self, node: usize) -> Result<(f64, f64), String> {
        assert!(node >= 1 && node <= self.nodes);
        let v = self.solve_dc()?;
        let vds = self.junction_volts(&v);
        let (g, _) = self.stamp(&vds);
        let veq = v[node - 1];
        let mut e = vec![0.0; self.nodes];
        e[node - 1] = 1.0;
        let req = solve(g, e).map_err(|n| format!("el nodo {} está flotante", n + 1))?[node - 1];
        Ok((veq, req))
    }

    /// El condensador total del nodo.
    pub fn capacitance(&self, node: usize) -> f64 {
        self.elements.iter().map(|e| if let Element::Capacitor { node: n, farads } = *e { if n == node { farads } else { 0.0 } } else { 0.0 }).sum()
    }

    /// La tensión del nodo `t` segundos después de estar en `v0`.
    pub fn rc_voltage(&self, node: usize, v0: f64, t: f64) -> Result<f64, String> {
        let (veq, req) = self.thevenin(node)?;
        let c = self.capacitance(node);
        if c <= 0.0 {
            return Ok(veq);
        }
        Ok(veq + (v0 - veq) * (-t / (req * c)).exp())
    }

    /// Cuánto tarda el nodo en cruzar `target` yendo desde `v0`; `None` si no lo cruza nunca (el régimen permanente queda de este lado) o ya está en él.
    /// Sin condensador el nodo salta de golpe: tarda 0 si el régimen permanente está al otro lado.
    pub fn time_to_cross(&self, node: usize, v0: f64, target: f64) -> Result<Option<f64>, String> {
        let (veq, req) = self.thevenin(node)?;
        let c = self.capacitance(node);
        let rising = target > v0;
        let reachable = if rising { veq > target } else { veq < target };
        if !reachable || v0 == target {
            return Ok(None);
        }
        if c <= 0.0 {
            return Ok(Some(0.0));
        }
        Ok(Some(-req * c * ((target - veq) / (v0 - veq)).ln()))
    }
}

/// Resuelve `G·x = b` por Gauss con pivote parcial; `Err(k)` si la columna `k` no tiene pivote (nodo flotante).
fn solve(mut g: Vec<Vec<f64>>, mut b: Vec<f64>) -> Result<Vec<f64>, usize> {
    let n = b.len();
    for k in 0..n {
        let p = (k..n).max_by(|&a, &c| g[a][k].abs().total_cmp(&g[c][k].abs())).unwrap();
        if g[p][k].abs() < 1e-15 {
            return Err(k);
        }
        g.swap(k, p);
        b.swap(k, p);
        for r in k + 1..n {
            let f = g[r][k] / g[k][k];
            for c in k..n {
                g[r][c] -= f * g[k][c];
            }
            b[r] -= f * b[k];
        }
    }
    let mut x = vec![0.0; n];
    for k in (0..n).rev() {
        let s: f64 = (k + 1..n).map(|c| g[k][c] * x[c]).sum();
        x[k] = (b[k] - s) / g[k][k];
    }
    Ok(x)
}
