//! El consumo del chip (M3p): `IDD` ejecutando según el origen y la frecuencia del reloj, `IPD` en SLEEP y lo que suma cada módulo activo, todo de las tablas y gráficas del
//! fabricante que `electrical.json` trae como curvas (`idd.*`, `ipd.*`).
//!
//! Qué es cada dato (`Confidence`): lo que sale de una **tabla** (`.table`) es *Documented*; lo que sale de una **gráfica** (`.graph`, leída a ojo) es *Estimated*; lo que el
//! datasheet no da (el consumo en reset, la dependencia de IDD con la temperatura, el IPD a una temperatura distinta de 25, 85 y 125 °C, el consumo con un solo comparador, el
//! transitorio al despertar o al activar un módulo) se calcula con una regla del simulador y sale *Estimated*, nunca *Documented*.
//!
//! No cuenta lo que la red ya resuelve: IDD es el consumo del núcleo con los pines **en alta impedancia** (nota 2 de la tabla 17.2), de modo que las corrientes de los pines (drivers,
//! pull-ups, fugas, cargas externas) las pone la red y no están aquí.

use std::collections::HashMap;

use pyxpic_device::ElectricalSpec;

use crate::lines::Confidence;

/// ¿Típico (media a 25 °C) o máximo (peor caso de temperatura)?
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Case {
    Typical,
    Maximum,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Ec,
    Xt,
    Hs,
    Lp,
    ExtRc,
    Hfintosc,
    Lfintosc,
}

impl Mode {
    fn key(self) -> &'static str {
        match self {
            Mode::Ec => "ec",
            Mode::Xt => "xt",
            Mode::Hs => "hs",
            Mode::Lp => "lp",
            Mode::ExtRc => "extrc",
            Mode::Hfintosc => "hfintosc",
            Mode::Lfintosc => "lfintosc",
        }
    }

    /// El modo de consumo para el origen del reloj que da `System::clock_origin`.
    pub fn from_origin(o: &str) -> Option<Mode> {
        Some(match o {
            "EC" => Mode::Ec,
            "XT" => Mode::Xt,
            "HS" => Mode::Hs,
            "LP" => Mode::Lp,
            "RC" => Mode::ExtRc,
            "HFINTOSC" => Mode::Hfintosc,
            "LFINTOSC" => Mode::Lfintosc,
            _ => return None,
        })
    }
}

/// Los módulos que suman corriente al IPD o al IDD (nota 1 de la tabla 17.3: el consumo del módulo se suma al base).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Module {
    Wdt,
    Bor,
    Comparators,
    CvrefHigh,
    CvrefLow,
    T1osc,
    Adc,
    Vp6,
}

impl Module {
    const ALL: [Module; 8] = [Module::Wdt, Module::Bor, Module::Comparators, Module::CvrefHigh, Module::CvrefLow, Module::T1osc, Module::Adc, Module::Vp6];

    fn key(self) -> &'static str {
        match self {
            Module::Wdt => "wdt",
            Module::Bor => "bor",
            Module::Comparators => "comp",
            Module::CvrefHigh => "cvref_hi",
            Module::CvrefLow => "cvref_lo",
            Module::T1osc => "t1osc",
            Module::Adc => "adc",
            Module::Vp6 => "vp6",
        }
    }
}

/// Qué módulos están funcionando ahora. `comparators` cuenta cuántos de los dos están encendidos (el dato es de «los dos»: con uno se supone la mitad, estimado).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modules {
    pub wdt: bool,
    pub bor: bool,
    pub comparators: u8,
    pub cvref_high: bool,
    pub cvref_low: bool,
    pub t1osc: bool,
    pub adc: bool,
    pub vp6: bool,
}

/// En qué estado está el chip a efectos de consumo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Activity {
    /// Ejecutando con el reloj a `hz` de este origen (`None` = el origen no se conoce).
    Run { mode: Option<Mode>, hz: f64 },
    /// En SLEEP: el reloj del núcleo está parado.
    Sleep,
    /// Retenido en reset (POR, BOR, PWRT, MCLR).
    Reset,
}

/// Cuánto consume y con qué fiabilidad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Draw {
    pub amps: f64,
    pub confidence: Confidence,
}

#[derive(Clone, Debug)]
struct Series {
    x: f64,
    /// (frecuencia en MHz, corriente en A, de dónde sale ese punto): los puntos de tabla mandan donde los hay y los de gráfica completan el resto.
    pts: Vec<(f64, f64, Confidence)>,
}

/// Una tabla `y(VDD)` en amperios con su fiabilidad.
#[derive(Clone, Debug)]
struct Table {
    pts: Vec<(f64, f64)>,
}

#[derive(Clone, Debug, Default)]
struct Ipd {
    typ: Option<Table>,
    max85: Option<Table>,
    max125: Option<Table>,
}

#[derive(Clone, Debug)]
pub struct Consumption {
    idd: HashMap<(Mode, Case), Vec<Series>>,
    ipd: HashMap<&'static str, Ipd>,
}

fn unit_scale(y: &str) -> f64 {
    if y.contains("µA") || y.contains("uA") {
        1e-6
    } else if y.contains("mA") {
        1e-3
    } else if y.contains("nA") {
        1e-9
    } else {
        1.0
    }
}

/// Interpola `y` en `x` por segmentos: fuera de los extremos prolonga la pendiente del último segmento hacia arriba y se queda en el primer valor hacia abajo. El segundo
/// resultado dice si `x` cae fuera del rango de los datos.
fn interp(pts: &[(f64, f64)], x: f64) -> (f64, bool) {
    if pts.len() == 1 {
        return (pts[0].1, (x - pts[0].0).abs() > 1e-9);
    }
    if x <= pts[0].0 {
        return (pts[0].1, x < pts[0].0 - 1e-9);
    }
    for w in pts.windows(2) {
        if x <= w[1].0 {
            let f = (x - w[0].0) / (w[1].0 - w[0].0);
            return (w[0].1 + f * (w[1].1 - w[0].1), false);
        }
    }
    let (a, b) = (pts[pts.len() - 2], pts[pts.len() - 1]);
    (b.1 + (x - b.0) * (b.1 - a.1) / (b.0 - a.0), x > b.0 + 1e-9)
}

/// Como `interp` con la procedencia de cada punto: en un punto exacto vale la de ese punto, entre dos puntos la peor de las dos (si uno pesa menos de un 0,2 % no cuenta) y fuera
/// del rango siempre *Estimated* como mucho.
fn interp_c(pts: &[(f64, f64, Confidence)], x: f64) -> (f64, Confidence, bool) {
    if pts.len() == 1 {
        let out = (x - pts[0].0).abs() > 1e-9;
        return (pts[0].1, if out { worse(pts[0].2, Confidence::Estimated) } else { pts[0].2 }, out);
    }
    if x <= pts[0].0 + 1e-9 {
        let out = x < pts[0].0 - 1e-9;
        return (pts[0].1, if out { worse(pts[0].2, Confidence::Estimated) } else { pts[0].2 }, out);
    }
    for w in pts.windows(2) {
        if x <= w[1].0 + 1e-9 {
            let f = ((x - w[0].0) / (w[1].0 - w[0].0)).clamp(0.0, 1.0);
            let conf = if f < 0.002 {
                w[0].2
            } else if f > 0.998 {
                w[1].2
            } else {
                worse(w[0].2, w[1].2)
            };
            return (w[0].1 + f * (w[1].1 - w[0].1), conf, false);
        }
    }
    let (a, b) = (pts[pts.len() - 2], pts[pts.len() - 1]);
    (b.1 + (x - b.0) * (b.1 - a.1) / (b.0 - a.0), worse(worse(a.2, b.2), Confidence::Estimated), true)
}

fn worse(a: Confidence, b: Confidence) -> Confidence {
    let rank = |c: Confidence| match c {
        Confidence::Measured => 0,
        Confidence::Documented => 1,
        Confidence::Estimated => 2,
        Confidence::Unknown => 3,
    };
    if rank(b) > rank(a) {
        b
    } else {
        a
    }
}

impl Consumption {
    /// Las curvas de `electrical.json`; `None` si el chip no trae ninguna `idd.*`.
    pub fn from_spec(spec: &ElectricalSpec) -> Option<Consumption> {
        // por (modo, caso, VDD) se juntan los puntos de gráfica (estimados) y de tabla (documentados); donde coinciden en frecuencia manda la tabla
        let mut raw: HashMap<(Mode, Case, u64), (f64, Vec<(f64, f64, Confidence)>)> = HashMap::new();
        let mut ipd: HashMap<&'static str, Ipd> = HashMap::new();
        let modes = [Mode::Ec, Mode::Xt, Mode::Hs, Mode::Lp, Mode::ExtRc, Mode::Hfintosc, Mode::Lfintosc];
        let parse_v = |vdd: &str| vdd.strip_prefix('v').and_then(|s| s.replace('p', ".").parse::<f64>().ok());
        for (key, c) in &spec.curves {
            let parts: Vec<&str> = key.split('.').collect();
            let scale = unit_scale(&c.y);
            match parts.as_slice() {
                ["idd", mode, case, vdd, src] => {
                    let Some(m) = modes.into_iter().find(|m| m.key() == *mode) else { continue };
                    let case = if *case == "max" { Case::Maximum } else { Case::Typical };
                    let Some(v) = parse_v(vdd) else { continue };
                    let conf = if *src == "graph" { Confidence::Estimated } else { Confidence::Documented };
                    let e = raw.entry((m, case, v.to_bits())).or_insert_with(|| (v, Vec::new()));
                    e.1.extend(c.points.iter().map(|p| (p[0], p[1] * scale, conf)));
                }
                ["ipd", module, case, _] => {
                    let Some(k) = std::iter::once("base").chain(Module::ALL.iter().map(|m| m.key())).find(|k| k == module) else { continue };
                    let e = ipd.entry(k).or_default();
                    let t = Table { pts: c.points.iter().map(|p| (p[0], p[1] * scale)).collect() };
                    match *case {
                        "typ" => e.typ = Some(t),
                        "max85" => e.max85 = Some(t),
                        "max125" => e.max125 = Some(t),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        // los modos que la tabla da con una sola frecuencia (`idd.<modo>.f<n>khz|mhz.v<vdd>`)
        for (key, p) in &spec.params {
            let parts: Vec<&str> = key.split('.').collect();
            let ["idd", mode, f, vdd] = parts.as_slice() else { continue };
            let Some(m) = modes.into_iter().find(|m| m.key() == *mode) else { continue };
            let Some(v) = parse_v(vdd) else { continue };
            let mhz = if let Some(k) = f.strip_prefix('f').and_then(|s| s.strip_suffix("khz")) { k.parse::<f64>().ok().map(|k| k / 1000.0) } else { f.strip_prefix('f').and_then(|s| s.strip_suffix("mhz")).and_then(|s| s.parse::<f64>().ok()) };
            let Some(mhz) = mhz else { continue };
            let scale = unit_scale(&p.unit);
            for (case, val) in [(Case::Typical, p.typ), (Case::Maximum, p.max)] {
                if let Some(val) = val {
                    raw.entry((m, case, v.to_bits())).or_insert_with(|| (v, Vec::new())).1.push((mhz, val * scale, Confidence::Documented));
                }
            }
        }
        let mut idd: HashMap<(Mode, Case), Vec<Series>> = HashMap::new();
        for ((m, case, _), (v, mut pts)) in raw {
            // la tabla sustituye al punto de la gráfica que cae en su misma frecuencia
            let tables: Vec<f64> = pts.iter().filter(|p| p.2 == Confidence::Documented).map(|p| p.0).collect();
            pts.retain(|p| p.2 == Confidence::Documented || !tables.iter().any(|f| (f - p.0).abs() < 1e-9));
            pts.sort_by(|a, b| a.0.total_cmp(&b.0));
            idd.entry((m, case)).or_default().push(Series { x: v, pts });
        }
        if idd.is_empty() {
            return None;
        }
        for list in idd.values_mut() {
            list.sort_by(|a, b| a.x.total_cmp(&b.x));
        }
        Some(Consumption { idd, ipd })
    }

    /// IDD con el reloj de `mode` a `hz` y esta VDD. Por debajo de 2 V baja linealmente hasta 0 (el datasheet no llega: estimado); fuera de las frecuencias de la curva se prolonga
    /// la pendiente (estimado).
    pub fn idd(&self, mode: Mode, hz: f64, vdd: f64, case: Case, temp_c: f64) -> Option<Draw> {
        let series = self.idd.get(&(mode, case)).or_else(|| self.idd.get(&(mode, Case::Typical)))?;
        let mhz = hz / 1e6;
        let mut conf = Confidence::Documented;
        let mut at: Vec<(f64, f64, Confidence)> = Vec::new();
        for s in series {
            let (y, c, _) = interp_c(&s.pts, mhz);
            at.push((s.x, y, c));
        }
        let lo = at[0].0;
        let amps = if vdd < lo {
            conf = worse(conf, Confidence::Estimated);
            interp_c(&at, lo).0 * (vdd / lo).clamp(0.0, 1.0)
        } else {
            let (y, c, _) = interp_c(&at, vdd);
            conf = worse(conf, c);
            y
        };
        // el típico es a 25 °C y el datasheet no da cómo cambia IDD con la temperatura: a otra temperatura es una estimación (el máximo ya cubre el peor caso)
        if case == Case::Typical && (temp_c - 25.0).abs() > 1e-9 {
            conf = worse(conf, Confidence::Estimated);
        }
        Some(Draw { amps: amps.max(0.0), confidence: conf })
    }

    /// Un valor de IPD (base o de un módulo) a esta VDD y temperatura. Los datos de tabla son el típico a 25 °C y el máximo a 85 y 125 °C; los dos perfiles se mantienen separados
    /// (ver abajo) y el típico no se deduce del máximo.
    fn ipd_at(&self, key: &str, vdd: f64, temp_c: f64, case: Case) -> Option<Draw> {
        let e = self.ipd.get(key)?;
        let val = |t: &Option<Table>| -> Option<(f64, bool)> {
            let t = t.as_ref()?;
            let (y, out) = interp(&t.pts, vdd);
            Some((y.max(0.0), out))
        };
        let (typ, max85, max125) = (val(&e.typ)?, val(&e.max85)?, val(&e.max125)?);
        let mut conf = Confidence::Documented;
        if typ.1 || max85.1 || max125.1 {
            conf = Confidence::Estimated;
        }
        // Perfiles separados. Típico: el fabricante da el IPD típico **solo a 25 °C**; a otra temperatura no hay dato (el máximo a 85 y 125 °C incluye 3σ y el peor caso, no es el
        // típico a esa temperatura) y se mantiene el de 25 °C como *Unknown*: es solo una referencia aproximada (el IPD suele crecer con la temperatura, pero el datasheet no lo garantiza para el típico), no una cota ni una estimación de lo que ocurre. Máximo: el de 85 °C vale de -40 a 85 °C
        // (documentado); de 85 a 125 °C se interpola geométricamente con el de 125 °C (estimado) y fuera de -40 a 125 °C se sujeta al extremo (estimado).
        let amps = match case {
            Case::Typical => {
                if (temp_c - 25.0).abs() > 1e-9 {
                    conf = Confidence::Unknown;
                }
                typ.0
            }
            Case::Maximum => {
                if temp_c <= 85.0 {
                    if temp_c < -40.0 {
                        conf = worse(conf, Confidence::Estimated);
                    }
                    max85.0
                } else {
                    conf = worse(conf, Confidence::Estimated);
                    max85.0 * (max125.0 / max85.0.max(1e-15)).powf(((temp_c - 85.0) / 40.0).min(1.0))
                }
            }
        };
        Some(Draw { amps, confidence: conf })
    }

    /// Lo que suman los módulos activos (`Draw` con la fiabilidad del peor de ellos).
    pub fn modules(&self, m: &Modules, vdd: f64, temp_c: f64, case: Case) -> Draw {
        let mut total = Draw { amps: 0.0, confidence: Confidence::Documented };
        let mut add = |k: Module, share: f64, est: bool| {
            if let Some(d) = self.ipd_at(k.key(), vdd, temp_c, case) {
                total.amps += d.amps * share;
                total.confidence = worse(total.confidence, d.confidence);
                if est {
                    total.confidence = worse(total.confidence, Confidence::Estimated);
                }
            }
        };
        if m.wdt {
            add(Module::Wdt, 1.0, false);
        }
        if m.bor {
            add(Module::Bor, 1.0, false);
        }
        if m.comparators > 0 {
            add(Module::Comparators, f64::from(m.comparators) / 2.0, m.comparators < 2);
        }
        if m.cvref_high {
            add(Module::CvrefHigh, 1.0, false);
        }
        if m.cvref_low {
            add(Module::CvrefLow, 1.0, false);
        }
        if m.t1osc {
            add(Module::T1osc, 1.0, false);
        }
        if m.adc {
            add(Module::Adc, 1.0, false);
        }
        if m.vp6 {
            add(Module::Vp6, 1.0, false);
        }
        total
    }

    /// El consumo total en este estado: IDD (o IPD base en SLEEP y en reset) más los módulos activos.
    ///
    /// En reset el datasheet no da corriente: se supone la de SLEEP (núcleo y reloj parados) más los módulos que siguen vivos; es una suposición (*Estimated*) que **subestima** un
    /// reset con el reloj en marcha (MCLR bajo con un oscilador EC).
    pub fn draw(&self, act: Activity, m: &Modules, vdd: f64, temp_c: f64, case: Case) -> Option<Draw> {
        let mods = self.modules(m, vdd, temp_c, case);
        let base = match act {
            Activity::Run { mode, hz } => {
                let Some(mode) = mode else {
                    // sin origen conocido se toma el de EC y se dice que se adivina
                    let d = self.idd(Mode::Ec, hz, vdd, case, temp_c)?;
                    return Some(Draw { amps: d.amps + mods.amps, confidence: worse(worse(d.confidence, mods.confidence), Confidence::Unknown) });
                };
                self.idd(mode, hz, vdd, case, temp_c)?
            }
            Activity::Sleep => self.ipd_at("base", vdd, temp_c, case)?,
            Activity::Reset => {
                let d = self.ipd_at("base", vdd, temp_c, case)?;
                Draw { amps: d.amps, confidence: worse(d.confidence, Confidence::Estimated) }
            }
        };
        Some(Draw { amps: base.amps + mods.amps, confidence: worse(base.confidence, mods.confidence) })
    }
}
