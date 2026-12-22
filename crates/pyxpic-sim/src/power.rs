//! La alimentación del chip (M3g): rampa de VDD, POR, BOR y PWRT (DS40001291H 14.2 y 14.4).
//!
//! El supervisor mira la tensión de VDD (una rampa lineal a trozos) en cada paso y dice cuándo el chip pierde la alimentación, cuándo sufre un brown-out y cuándo sale del
//! reset:
//! - **POR**: con VDD por debajo de `VPOR` el chip está sin alimentar; al subir de `VPOR` empieza el retardo. Si VDD cae por debajo de `VPOR` el chip lo pierde todo.
//! - **BOR** (`BOREN`): activo si `BOREN` = 11, o 10 salvo en SLEEP, o 01 con `SBOREN` = 1 (en `PCON`). El umbral es `VBOR` de 4,0 V (`BOR4V` = 1) o de 2,1 V. Si VDD
//!   está por debajo de `VBOR` durante al menos `TBOR` el chip se reinicia y se queda en reset hasta que VDD vuelve a subir de `VBOR`. Una caída más corta que `TBOR` no hace nada.
//! - **PWRT** (`PWRTE` = 0): tras cumplirse las condiciones anteriores el chip espera `TPWRT` más; si VDD vuelve a caer durante la espera, la espera se reinicia.
//!
//! Con el BOR apagado, una caída de VDD entre `VPOR` y el mínimo de funcionamiento **no reinicia** el chip: sigue ejecutando fuera de lo garantizado (laguna L45).

use pyxpic_device::ElectricalSpec;

use crate::bus::ResetKind;
use crate::time::SimTime;

/// Cuándo vigila el BOR.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BorMode {
    Off,
    On,
    /// Activo salvo en SLEEP (`BOREN` = 10).
    OnExceptSleep,
    /// Lo decide `SBOREN` (`BOREN` = 01).
    Software(bool),
}

/// La configuración de la alimentación (de la palabra de configuración y de `PCON`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SupplyConfig {
    pub bor: BorMode,
    /// `BOR4V` = 1: el umbral es de 4,0 V; si no, de 2,1 V.
    pub bor_4v: bool,
    pub pwrt: bool,
}

/// Los valores del datasheet (`electrical.json`).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SupplySpec {
    pub vpor: f64,
    pub vbor_4v: f64,
    pub vbor_2v1: f64,
    pub tbor_s: f64,
    pub pwrt_s: f64,
}

/// VPOR por omisión cuando el chip no la da (laguna L45).
pub const VPOR_DEFAULT: f64 = 1.6;

impl SupplySpec {
    pub fn from_spec(spec: &ElectricalSpec) -> Result<SupplySpec, String> {
        let get = |key: &str, pick: fn(&pyxpic_device::Param) -> Option<f64>| spec.param(key).and_then(pick).ok_or_else(|| format!("electrical.json: falta {key}"));
        let low = spec.param("reset.vbor_low_v").ok_or("electrical.json: falta reset.vbor_low_v")?;
        Ok(SupplySpec {
            vpor: spec.param("reset.vpor_v").and_then(|p| p.typ.or(p.max)).unwrap_or(VPOR_DEFAULT),
            vbor_4v: get("reset.vbor_4v_v", |p| p.typ)?,
            vbor_2v1: (low.min.ok_or("reset.vbor_low_v: falta el mínimo")? + low.max.ok_or("reset.vbor_low_v: falta el máximo")?) / 2.0,
            tbor_s: get("reset.tbor_us", |p| p.min)? * 1e-6,
            pwrt_s: get("reset.tpwrt_ms", |p| p.typ)? * 1e-3,
        })
    }

    fn vbor(&self, cfg: &SupplyConfig) -> f64 {
        if cfg.bor_4v {
            self.vbor_4v
        } else {
            self.vbor_2v1
        }
    }
}

/// La tensión de VDD en el tiempo: puntos `(hora, voltios)` unidos por rectas; antes del primero vale el primero y después del último el último.
#[derive(Clone, Debug, PartialEq)]
pub struct Ramp(Vec<(SimTime, f64)>);

impl Ramp {
    pub fn new(mut points: Vec<(SimTime, f64)>) -> Ramp {
        assert!(!points.is_empty(), "una rampa necesita al menos un punto");
        points.sort_by_key(|p| p.0);
        Ramp(points)
    }

    pub fn at(&self, t: SimTime) -> f64 {
        let i = self.0.partition_point(|p| p.0 <= t);
        if i == 0 {
            return self.0[0].1;
        }
        if i == self.0.len() {
            return self.0[i - 1].1;
        }
        let ((t0, v0), (t1, v1)) = (self.0[i - 1], self.0[i]);
        v0 + (v1 - v0) * (t.ps() - t0.ps()) as f64 / (t1.ps() - t0.ps()) as f64
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PowerEvent {
    /// VDD cayó por debajo de `VPOR`: el chip pierde todo.
    Lost,
    /// VDD estuvo por debajo de `VBOR` durante `TBOR`.
    BrownOut,
    /// El chip sale del reset (`Por` tras perder la alimentación, `Bor` tras un brown-out).
    Release(ResetKind),
}

#[derive(Copy, Clone, Debug, PartialEq)]
enum State {
    Hold { kind: ResetKind, ready_at: Option<SimTime> },
    Run { below_since: Option<SimTime> },
}

#[derive(Clone, Debug)]
pub struct Supervisor {
    pub spec: SupplySpec,
    pub ramp: Ramp,
    state: State,
}

pub fn bor_active(cfg: &SupplyConfig, asleep: bool) -> bool {
    match cfg.bor {
        BorMode::Off => false,
        BorMode::On => true,
        BorMode::OnExceptSleep => !asleep,
        BorMode::Software(on) => on,
    }
}

impl Supervisor {
    /// Empieza sin alimentación (en reset de encendido).
    pub fn new(spec: SupplySpec, ramp: Ramp) -> Supervisor {
        Supervisor { spec, ramp, state: State::Hold { kind: ResetKind::Por, ready_at: None } }
    }

    /// `true` mientras el chip está en reset (sin alimentar, en brown-out o esperando el PWRT).
    pub fn held(&self) -> bool {
        matches!(self.state, State::Hold { .. })
    }

    pub fn vdd(&self, t: SimTime) -> f64 {
        self.ramp.at(t)
    }

    /// Mira la tensión a la hora `now` (llamar en cada paso, con las horas crecientes) y dice si algo cambió.
    pub fn evaluate(&mut self, now: SimTime, cfg: &SupplyConfig, asleep: bool) -> Option<PowerEvent> {
        let v = self.ramp.at(now);
        self.evaluate_v(now, v, cfg, asleep)
    }

    /// Lo mismo con la tensión que da quien arma el circuito (la rampa no se usa): VDD sale de resolver la red.
    pub fn evaluate_v(&mut self, now: SimTime, v: f64, cfg: &SupplyConfig, asleep: bool) -> Option<PowerEvent> {
        let vbor = self.spec.vbor(cfg);
        match self.state {
            State::Run { below_since } => {
                if v < self.spec.vpor {
                    self.state = State::Hold { kind: ResetKind::Por, ready_at: None };
                    return Some(PowerEvent::Lost);
                }
                if bor_active(cfg, asleep) && v < vbor {
                    let since = below_since.unwrap_or(now);
                    if (now.ps() - since.ps()) as f64 * 1e-12 >= self.spec.tbor_s {
                        self.state = State::Hold { kind: ResetKind::Bor, ready_at: None };
                        return Some(PowerEvent::BrownOut);
                    }
                    self.state = State::Run { below_since: Some(since) };
                } else {
                    self.state = State::Run { below_since: None };
                }
                None
            }
            State::Hold { mut kind, ready_at } => {
                if v < self.spec.vpor {
                    kind = ResetKind::Por;
                }
                let need = if bor_active(cfg, false) { self.spec.vpor.max(vbor) } else { self.spec.vpor };
                if v < need {
                    self.state = State::Hold { kind, ready_at: None };
                    return None;
                }
                let ready = ready_at.unwrap_or_else(|| now.plus_ps(if cfg.pwrt { (self.spec.pwrt_s * 1e12) as u64 } else { 0 }));
                if now >= ready {
                    self.state = State::Run { below_since: None };
                    return Some(PowerEvent::Release(kind));
                }
                self.state = State::Hold { kind, ready_at: Some(ready) };
                None
            }
        }
    }
}
