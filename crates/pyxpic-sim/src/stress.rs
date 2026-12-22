//! El monitor de esfuerzo (M3e): compara lo que pasa en el circuito con los **máximos absolutos** del datasheet y avisa con su cita.
//!
//! Cada aviso es un [`StressEvent`] con el valor medido, el límite y de dónde sale (`DS40001291H p.236`). Es **por flanco**: un aviso se emite cuando el parámetro entra en
//! violación y no se repite mientras siga en ella; al salir y volver a entrar se avisa de nuevo. Los límites vienen de `electrical.json` (`abs_max.*`).
//!
//! Se avisa de: corriente que sale de un pin (`PinSource`) o que entra (`PinSink`), corriente por los diodos de protección (`Clamp`), pin por encima de VDD + 0,3 V o por debajo de
//! VSS - 0,3 V, VDD fuera de rango, corriente total por VDD y por VSS, y dos drivers peleando por la misma red (`Contention`, sin límite de datasheet).

use std::collections::HashSet;

use pyxpic_device::ElectricalSpec;

use crate::pin::PinSpec;
use crate::SimTime;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum StressKind {
    PinSource,
    PinSink,
    Clamp,
    OverVdd,
    UnderVss,
    VddRange,
    VddCurrent,
    VssCurrent,
    Contention,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StressEvent {
    pub at: SimTime,
    pub kind: StressKind,
    /// El pin o la red a que se refiere (`RB3`), si hay.
    pub subject: Option<String>,
    pub value: f64,
    pub limit: f64,
    /// De dónde sale el límite (documento y página); vacío si no es un límite de datasheet.
    pub cite: String,
}

/// Lo que el monitor mira de un pin en un instante.
#[derive(Clone, Debug, PartialEq)]
pub struct PinSample {
    pub name: String,
    pub volts: f64,
    /// Corriente que **sale** del pin hacia fuera (A); negativa si entra.
    pub amps: f64,
    /// Corriente por los diodos de protección (A, en valor absoluto).
    pub clamp_amps: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub vdd: f64,
    /// Corriente que entra por VDD y la que sale por VSS (A).
    pub i_vdd: f64,
    pub i_vss: f64,
    pub pins: Vec<PinSample>,
    /// Redes con dos drivers peleando.
    pub contention: Vec<String>,
}

pub struct StressMonitor {
    pin: PinSpec,
    vdd_max: (f64, String),
    i_vdd_max: (f64, String),
    i_vss_max: (f64, String),
    active: HashSet<(StressKind, Option<String>)>,
    /// Todo lo que está fuera de límites en la última instantánea: (tipo, sujeto, valor, límite, cita).
    pub(crate) now: Vec<(StressKind, Option<String>, f64, f64, String)>,
}

fn cite(spec: &ElectricalSpec, key: &str) -> Result<(f64, String), String> {
    let p = spec.param(key).ok_or_else(|| format!("electrical.json: falta {key}"))?;
    let v = p.max.ok_or_else(|| format!("{key}: sin máximo"))?;
    Ok((v, format!("{} p.{}", p.cite.doc, p.cite.page)))
}

impl StressMonitor {
    pub fn from_spec(spec: &ElectricalSpec) -> Result<StressMonitor, String> {
        let (i_vdd, c1) = cite(spec, "abs_max.i_vdd_ma")?;
        let (i_vss, c2) = cite(spec, "abs_max.i_vss_ma")?;
        Ok(StressMonitor { pin: PinSpec::from_spec(spec)?, vdd_max: cite(spec, "abs_max.vdd_v")?, i_vdd_max: (i_vdd * 1e-3, c1), i_vss_max: (i_vss * 1e-3, c2), active: HashSet::new(), now: Vec::new() })
    }

    /// Mira una instantánea y devuelve los avisos **nuevos** (los que acaban de entrar en violación).
    pub fn check(&mut self, at: SimTime, s: &Snapshot) -> Vec<StressEvent> {
        let mut now: Vec<(StressKind, Option<String>, f64, f64, String)> = Vec::new();
        if s.vdd > self.vdd_max.0 || s.vdd < -0.3 {
            let (limit, c) = if s.vdd > 0.0 { (self.vdd_max.0, self.vdd_max.1.clone()) } else { (-0.3, self.vdd_max.1.clone()) };
            now.push((StressKind::VddRange, None, s.vdd, limit, c));
        }
        if s.i_vdd > self.i_vdd_max.0 {
            now.push((StressKind::VddCurrent, None, s.i_vdd, self.i_vdd_max.0, self.i_vdd_max.1.clone()));
        }
        if s.i_vss > self.i_vss_max.0 {
            now.push((StressKind::VssCurrent, None, s.i_vss, self.i_vss_max.0, self.i_vss_max.1.clone()));
        }
        for p in &s.pins {
            let n = Some(p.name.clone());
            if p.amps > self.pin.source_max_a.value {
                now.push((StressKind::PinSource, n.clone(), p.amps, self.pin.source_max_a.value, self.pin.source_max_a.cite.clone()));
            }
            if -p.amps > self.pin.sink_max_a.value {
                now.push((StressKind::PinSink, n.clone(), -p.amps, self.pin.sink_max_a.value, self.pin.sink_max_a.cite.clone()));
            }
            if p.clamp_amps.abs() > self.pin.clamp_max_a.value {
                now.push((StressKind::Clamp, n.clone(), p.clamp_amps.abs(), self.pin.clamp_max_a.value, self.pin.clamp_max_a.cite.clone()));
            }
            if p.volts > s.vdd + self.pin.over_vdd_v.value {
                now.push((StressKind::OverVdd, n.clone(), p.volts - s.vdd, self.pin.over_vdd_v.value, self.pin.over_vdd_v.cite.clone()));
            }
            if p.volts < -self.pin.under_vss_v.value {
                now.push((StressKind::UnderVss, n, -p.volts, self.pin.under_vss_v.value, self.pin.under_vss_v.cite.clone()));
            }
        }
        for net in &s.contention {
            now.push((StressKind::Contention, Some(net.clone()), 0.0, 0.0, String::new()));
        }
        self.now = now.clone();
        let keys: HashSet<_> = now.iter().map(|e| (e.0, e.1.clone())).collect();
        let fresh: Vec<StressEvent> = now
            .into_iter()
            .filter(|e| !self.active.contains(&(e.0, e.1.clone())))
            .map(|(kind, subject, value, limit, cite)| StressEvent { at, kind, subject, value, limit, cite })
            .collect();
        self.active = keys;
        fresh
    }
}
