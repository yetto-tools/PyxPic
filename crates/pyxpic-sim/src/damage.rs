//! M3r: salud de los componentes, averías persistentes y exposición al esfuerzo.
//!
//! Lo que el datasheet documenta del daño es cualitativo: superar un máximo absoluto «puede causar daño permanente» (DS40001291H p. 239) y TJ = 150 °C es solo el valor del cálculo de la
//! potencia derrateada. **No da** un tiempo de destrucción, una probabilidad de avería ni un mecanismo. Por eso el simulador:
//! * en modo [`SimMode::Preventive`] registra cada exposición (episodio con su historial de tensión, corriente, potencia y temperatura) y la presenta como **consecuencia posible**
//!   ([`Validation::PossibleConsequence`]), nunca como predicción;
//! * en modo [`SimMode::Physical`] solo aplica una degradación si el usuario aporta una [`Rule`] con su **fuente** (una página del datasheet o una medición): el límite que dispara la regla
//!   es el del datasheet, el tiempo y el efecto son de la fuente; sin fuente la regla se rechaza;
//! * en modo [`SimMode::FaultInjection`] (y en el físico) el usuario provoca una avería concreta ([`PinFault`], [`CoreFault`]) para estudiar sus consecuencias.
//!
//! Una avería cambia los elementos de la red (driver, diodos de protección, fugas, cortocircuito interno) y la red se resuelve otra vez en el paso siguiente: las consecuencias en otros
//! componentes (caída de VDD, reset por brown-out, un módulo que se queda sin tensión) salen de la red, no de reglas aparte. El estado persiste a reset, SLEEP y cortes de alimentación;
//! solo [`crate::circuit::CircuitSim::replace_chip`] lo borra.
use crate::stress::StressKind;
use crate::time::SimTime;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SimMode {
    /// Registra riesgos y exposiciones; no altera el circuito.
    Preventive,
    /// Además aplica las reglas con fuente documentada o medida.
    Physical,
    /// Además permite provocar averías concretas.
    FaultInjection,
}

/// Estado de un componente. Ordenado de menor a mayor gravedad.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Health {
    Normal,
    /// Estrés eléctrico o térmico activo (sin cambio persistente).
    Overloaded,
    /// Alteración persistente de parámetros.
    Degraded,
    /// Fugas, resistencia elevada o pérdida de funcionalidad.
    DamagedPartial,
    /// Pérdida de conducción.
    DamagedOpen,
    /// Conducción permanente de baja impedancia.
    DamagedShort,
}

/// Averías de un pin del chip.
#[derive(Clone, Debug, PartialEq)]
pub enum PinFault {
    /// El transistor de salida no conduce: el firmware escribe y el pin no responde.
    DriverOpen,
    /// La resistencia del driver se multiplica por `factor` (alteración de parámetros).
    DriverDegraded { factor: f64 },
    /// Pérdida de capacidad de conducción: la resistencia del driver se multiplica por `factor`.
    DriverHighResistance { factor: f64 },
    /// El pin queda conectado a VDD (`to_vdd`) o a masa con `ohms`, haga el firmware lo que haga.
    DriverShort { to_vdd: bool, ohms: f64 },
    /// El diodo de protección hacia VDD (`high`) o desde masa no conduce.
    ClampOpen { high: bool },
    /// El diodo de protección conduce en los dos sentidos con `ohms`.
    ClampShort { high: bool, ohms: f64 },
    /// Una fuga del pin a VDD o a masa.
    Leak { to_vdd: bool, ohms: f64 },
}

impl PinFault {
    pub fn health(&self) -> Health {
        match self {
            PinFault::DriverOpen | PinFault::ClampOpen { .. } => Health::DamagedOpen,
            PinFault::DriverDegraded { .. } => Health::Degraded,
            PinFault::DriverHighResistance { .. } | PinFault::Leak { .. } => Health::DamagedPartial,
            PinFault::DriverShort { .. } | PinFault::ClampShort { .. } => Health::DamagedShort,
        }
    }

    pub fn label(&self) -> String {
        match self {
            PinFault::DriverOpen => "driver de salida abierto".into(),
            PinFault::DriverDegraded { factor } => format!("driver degradado (resistencia ×{factor})"),
            PinFault::DriverHighResistance { factor } => format!("driver con la resistencia elevada (×{factor})"),
            PinFault::DriverShort { to_vdd, ohms } => format!("driver en cortocircuito a {} ({ohms} Ω)", if *to_vdd { "VDD" } else { "masa" }),
            PinFault::ClampOpen { high } => format!("diodo de protección {} abierto", if *high { "a VDD" } else { "a masa" }),
            PinFault::ClampShort { high, ohms } => format!("diodo de protección {} en cortocircuito ({ohms} Ω)", if *high { "a VDD" } else { "a masa" }),
            PinFault::Leak { to_vdd, ohms } => format!("fuga a {} de {ohms} Ω", if *to_vdd { "VDD" } else { "masa" }),
        }
    }

    pub(crate) fn valid(&self) -> Result<(), String> {
        let ok = |x: f64| x.is_finite() && x > 0.0;
        match self {
            PinFault::DriverDegraded { factor } | PinFault::DriverHighResistance { factor } if !ok(*factor) => Err("el factor de resistencia debe ser positivo".into()),
            PinFault::DriverShort { ohms, .. } | PinFault::ClampShort { ohms, .. } | PinFault::Leak { ohms, .. } if !ok(*ohms) => Err("la resistencia de la avería debe ser positiva".into()),
            _ => Ok(()),
        }
    }
}

/// Averías del núcleo: entre VDD y VSS dentro del chip.
#[derive(Clone, Debug, PartialEq)]
pub enum CoreFault {
    /// Cortocircuito interno de alimentación a masa con `ohms`.
    Short { ohms: f64 },
    /// Una fuga interna (consumo residual adicional) de `ohms` entre VDD y masa.
    Leak { ohms: f64 },
}

impl CoreFault {
    pub fn health(&self) -> Health {
        match self {
            CoreFault::Short { .. } => Health::DamagedShort,
            CoreFault::Leak { .. } => Health::DamagedPartial,
        }
    }

    pub fn ohms(&self) -> f64 {
        match self {
            CoreFault::Short { ohms } | CoreFault::Leak { ohms } => *ohms,
        }
    }

    pub fn label(&self) -> String {
        match self {
            CoreFault::Short { ohms } => format!("cortocircuito interno VDD-VSS ({ohms} Ω)"),
            CoreFault::Leak { ohms } => format!("fuga interna VDD-VSS ({ohms} Ω)"),
        }
    }

    pub(crate) fn valid(&self) -> Result<(), String> {
        if self.ohms().is_finite() && self.ohms() > 0.0 {
            Ok(())
        } else {
            Err("la resistencia de la avería debe ser positiva".into())
        }
    }
}

/// De dónde sale un modelo de daño que el simulador no inventa.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Datasheet { doc: String, page: u32, note: String },
    Measurement { description: String },
}

impl Source {
    fn valid(&self) -> bool {
        match self {
            Source::Datasheet { doc, page, note } => !doc.trim().is_empty() && *page > 0 && !note.trim().is_empty(),
            Source::Measurement { description } => !description.trim().is_empty(),
        }
    }
}

/// Qué respalda una consecuencia.
#[derive(Clone, Debug, PartialEq)]
pub enum Validation {
    /// Se superó un límite del datasheet y el fabricante advierte de daño posible; no hay modelo ni umbral que lo prediga.
    PossibleConsequence,
    /// La avería la provocó el usuario.
    Injected,
    /// Una regla con fuente documentada o medida.
    Backed(Source),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ExposureKind {
    Stress(StressKind),
    JunctionOverTemp,
    PowerDissipation,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Una avería del pin expuesto.
    Pin(PinFault),
    /// Una avería del núcleo.
    Core(CoreFault),
}

/// Un modelo de daño aportado por el usuario con su fuente: cuando la exposición acumulada del componente a `exposure` llega a `min_seconds`, ocurre `effect`.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub name: String,
    pub exposure: ExposureKind,
    /// Restringe la regla a un componente (`PIC RB0`); `None` = cualquiera.
    pub component: Option<String>,
    pub min_seconds: f64,
    pub effect: Effect,
    pub source: Source,
}

impl Rule {
    pub(crate) fn valid(&self) -> Result<(), String> {
        if !self.source.valid() {
            return Err(format!("la regla «{}» no tiene una fuente (página del datasheet o medición): el simulador no inventa modelos de daño", self.name));
        }
        if !(self.min_seconds.is_finite() && self.min_seconds >= 0.0) {
            return Err(format!("la regla «{}» tiene un tiempo no válido", self.name));
        }
        let pin_subject = matches!(self.exposure, ExposureKind::Stress(StressKind::PinSource | StressKind::PinSink | StressKind::Clamp | StressKind::OverVdd | StressKind::UnderVss));
        match &self.effect {
            Effect::Pin(f) => {
                if !pin_subject {
                    return Err(format!("la regla «{}»: una exposición que no es de un pin no tiene un pin al que aplicar la avería", self.name));
                }
                f.valid()
            }
            Effect::Core(f) => f.valid(),
        }
    }
}

/// Un punto del historial de una exposición.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub at: SimTime,
    pub volts: f64,
    pub amps: f64,
    pub watts: f64,
    pub junction_c: Option<f64>,
}

/// Una condición fuera de límites en este instante.
#[derive(Clone, Debug)]
pub(crate) struct Active {
    pub kind: ExposureKind,
    pub component: String,
    pub net: Option<String>,
    pub cause: String,
    pub limit: f64,
    pub value: f64,
    pub volts: f64,
    pub amps: f64,
    /// Los segundos de este paso que cuentan como exposición (el paso entero, o la parte que el modelo térmico calcula por encima de TJ).
    pub dt: f64,
}

/// Un episodio de exposición de un componente: mientras la condición se mantiene, y con todo lo que pasó.
#[derive(Clone, Debug, PartialEq)]
pub struct Exposure {
    pub component: String,
    pub kind: ExposureKind,
    pub net: Option<String>,
    /// La causa original (la del aviso que lo abrió).
    pub cause: String,
    pub limit: f64,
    pub started: SimTime,
    pub last: SimTime,
    pub open: bool,
    pub duration_s: f64,
    pub peak_value: f64,
    pub peak_volts: f64,
    pub peak_amps: f64,
    pub peak_watts: f64,
    pub peak_junction_c: Option<f64>,
    /// El historial, a una resolución que baja si el episodio es largo (como mucho `HISTORY_MAX` puntos).
    pub history: Vec<Sample>,
    pub generation: u32,
    pub validation: Validation,
    stride: u32,
    count: u32,
}

pub const HISTORY_MAX: usize = 256;

impl Exposure {
    fn push(&mut self, s: Sample) {
        if self.count % self.stride == 0 {
            if self.history.len() >= HISTORY_MAX {
                let mut i = 0;
                self.history.retain(|_| {
                    i += 1;
                    i % 2 == 1
                });
                self.stride *= 2;
            }
            if self.count % self.stride == 0 {
                self.history.push(s);
            }
        }
        self.count += 1;
    }
}

/// Lo que cambió de estado un componente y por qué.
#[derive(Clone, Debug, PartialEq)]
pub struct DamageEvent {
    pub at: SimTime,
    pub component: String,
    pub from: Health,
    pub to: Health,
    pub what: String,
    pub validation: Validation,
    /// La exposición que lo causó, con su historial, si la hubo.
    pub exposure: Option<Exposure>,
    pub cause: String,
}

#[derive(Default)]
pub(crate) struct Tracker {
    pub exposures: Vec<Exposure>,
    open: Vec<((ExposureKind, String), usize)>,
}

impl Tracker {
    /// Un paso en `now` con estas condiciones activas (cada una con sus segundos de exposición), la potencia disipada y la temperatura de unión.
    pub fn update(&mut self, now: SimTime, active: Vec<Active>, watts: f64, tj: Option<f64>, generation: u32) {
        let keys: Vec<(ExposureKind, String)> = active.iter().map(|a| (a.kind, a.component.clone())).collect();
        // cierra lo que ya no está activo
        let mut closed = Vec::new();
        self.open.retain(|(k, i)| {
            let keep = keys.contains(k);
            if !keep {
                closed.push(*i);
            }
            keep
        });
        for i in closed {
            self.exposures[i].open = false;
        }
        for a in active {
            let key = (a.kind, a.component.clone());
            let idx = match self.open.iter().find(|(k, _)| *k == key) {
                Some((_, i)) => *i,
                None => {
                    self.exposures.push(Exposure {
                        component: a.component.clone(),
                        kind: a.kind,
                        net: a.net.clone(),
                        cause: a.cause.clone(),
                        limit: a.limit,
                        started: now,
                        last: now,
                        open: true,
                        duration_s: 0.0,
                        peak_value: 0.0,
                        peak_volts: 0.0,
                        peak_amps: 0.0,
                        peak_watts: 0.0,
                        peak_junction_c: None,
                        history: Vec::new(),
                        generation,
                        validation: Validation::PossibleConsequence,
                        stride: 1,
                        count: 0,
                    });
                    self.open.push((key, self.exposures.len() - 1));
                    self.exposures.len() - 1
                }
            };
            let e = &mut self.exposures[idx];
            e.duration_s += a.dt;
            e.last = now;
            e.peak_value = e.peak_value.max(a.value);
            e.peak_volts = if a.volts.abs() > e.peak_volts.abs() { a.volts } else { e.peak_volts };
            e.peak_amps = e.peak_amps.max(a.amps.abs());
            e.peak_watts = e.peak_watts.max(watts);
            e.peak_junction_c = match (e.peak_junction_c, tj) {
                (Some(p), Some(t)) => Some(p.max(t)),
                (None, t) => t,
                (p, None) => p,
            };
            e.push(Sample { at: now, volts: a.volts, amps: a.amps, watts, junction_c: tj });
        }
    }

    /// Segundos acumulados de la generación actual del chip en esta condición de este componente.
    pub fn seconds(&self, component: &str, kind: ExposureKind, generation: u32) -> f64 {
        self.exposures.iter().filter(|e| e.component == component && e.kind == kind && e.generation == generation).map(|e| e.duration_s).sum()
    }

    pub fn close_all(&mut self) {
        for (_, i) in self.open.drain(..) {
            self.exposures[i].open = false;
        }
    }
}
