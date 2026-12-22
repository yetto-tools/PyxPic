//! El constructor de circuitos (M3h): une el chip con lo que hay a su alrededor y deja que las fallas del **montaje** afecten al firmware.
//!
//! Principio: nada de lo que un circuito real necesita se da por supuesto. VDD solo existe si el montaje trae una [`Part::Supply`] conectada; un pin solo sube con una resistencia
//! física o con su pull-up interno habilitado; el bus I2C solo sube con las resistencias que el montaje pone; un pin sin nada conectado flota y lee ruido reproducible.
//!
//! En cada paso se resuelve una red de continua ([`crate::net`]) con las partes, el consumo del chip y cada pin como lo que es en ese instante:
//! - **chip ejecutando**: un pin de salida es una resistencia a VDD (nivel alto) o a masa (bajo) de `PinSpec`, con la variación del chip; una entrada no carga la red, salvo su
//!   pull-up débil si está habilitado; el chip consume `idd_run` de la red de VDD;
//! - **chip en reset (sin alimentación, brown-out, PWRT)**: los pines están en alta impedancia y solo quedan los diodos de protección a VDD y VSS, que pueden **alimentar el chip
//!   por el pin** desde un módulo que sigue vivo; el chip consume `off_ohms` en VDD;
//! y la tensión de VDD que sale de la red es la que ve el supervisor de alimentación ([`crate::power`]) y el ADC. Cada aviso del monitor de esfuerzo ([`crate::stress`]) y
//! cada brown-out sale como [`Diagnostic`] con el componente, la red y la causa.
//!
//! Lo que **no** sabe (laguna L46): los condensadores no entran en la continua (el desacoplo no filtra todavía; sí cuentan como capacidad del bus I2C); el consumo del chip
//! no está en `electrical.json` y lo da el que arma el circuito; los diodos de protección usan una curva supuesta; sin tiempos de subida en los pines de E/S.

use std::collections::HashSet;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};

use crate::bus::Fill;
pub use crate::lines::{Confidence, DevElec, Param};
use crate::lines::{pin_index, port_letter, I2cDevice, I2cPullups, LineElec};
use crate::net::{Element, Net};
use crate::pin::{Buffer, PinSpec};
use crate::power::PowerEvent;
use crate::rng::Rng;
use crate::stress::{PinSample, Snapshot, StressKind, StressMonitor};
use crate::system::StepPhase;
use crate::time::SimTime;
use crate::variation::{tolerance_factor, ChipVariation};
use crate::System;

/// La resistencia de fuga que se supone entre cada pin y masa (el datasheet da solo una corriente de fuga de ±1 µA sin signo; 100 MΩ = 50 nA a 5 V).
const PIN_LEAK_OHMS: f64 = 100e6;

/// Cuánto tiempo seguido ha de estar una entrada en la zona indeterminada para avisar (un flanco normal la cruza en menos).
const INDETERMINATE_REPORT_PS: u64 = 100_000_000;
/// Lo que puede cambiar una tensión de condensador en un subpaso de la red (V): fija el paso de integración (Euler implícito, error global de un 0,2 % en un RC).
const DV_TARGET: f64 = 0.01;
/// El subpaso más corto (s): por debajo la red se trata como estática (las constantes de tiempo de unos pocos ns no importan al chip).
const H_MIN_S: f64 = 1e-9;
/// Tope de subpasos por tramo, para que una red patológica no pare el simulador.
const MAX_SUBSTEPS: u32 = 2000;

/// La hora a la que una tensión que pasa de `v0` a `v1` entre `a` y `b` cruza `thr` (interpolación lineal), siempre dentro de (a, b].
fn cross_time(a: SimTime, b: SimTime, v0: f64, v1: f64, thr: f64) -> SimTime {
    let f = if (v1 - v0).abs() < 1e-12 { 1.0 } else { ((thr - v0) / (v1 - v0)).clamp(0.0, 1.0) };
    let t = SimTime(a.0 + ((b.0 - a.0) as f64 * f).round() as u64);
    t.max(a.plus_ps(1)).min(b)
}

/// La resistencia de los transistores de salida de los dispositivos I²C en nivel bajo (supuesto, L48: ≈ 0,4 V a 6 mA).
const DEVICE_ROL_OHMS: f64 = 60.0;

/// La especificación del bus I²C modo estándar (UM10204): VOL máximo con 3 mA.
const I2C_VOL_MAX: f64 = 0.4;
const I2C_IOL_MAX: f64 = 3e-3;
const I2C_TR_MAX: f64 = 1e-6;

/// Cuánto tiene que flotar un pin para avisar (20 µs): el programa tarda unas instrucciones en configurarlo.
const FLOATING_REPORT_PS: u64 = 20_000_000;

/// Una red del montaje (el índice 0 es masa).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct NetId(usize);

pub const GND: NetId = NetId(0);

#[derive(Clone, Debug)]
pub enum Part {
    /// Una fuente de tensión con su resistencia de salida (una pila, un regulador, la salida de otro módulo). Con `ramp`, su tensión sigue los puntos `(hora, voltios)`.
    Supply { name: String, net: NetId, volts: f64, ohms: f64, ramp: Option<Vec<(SimTime, f64)>> },
    Resistor { name: String, a: NetId, b: NetId, ohms: f64, tol: f64 },
    /// Un condensador entre dos redes (`b` = GND para un desacoplo o una capacidad a masa) con su resistencia serie (ESR). Entra en la red como un modelo transitorio (Euler
    /// implícito): se carga y se descarga con la resistencia que lo rodea, y a VDD hace de desacoplo.
    Capacitor { name: String, a: NetId, b: NetId, farads: f64, esr: f64 },
    /// Una carga de corriente constante que se conecta y se desconecta (un motor, un relé, un regulador conmutado): `steps` son `(hora, amperios)` desde la red a masa; antes del primero,
    /// no consume. Por debajo de 1 V se comporta como una resistencia (`1 V / amperios`): una carga real no lleva su red por debajo de masa.
    Load { name: String, net: NetId, steps: Vec<(SimTime, f64)> },
    /// El máximo absoluto de un dispositivo: la red no debe superar su alimentación `rail` más `margin` (típicamente VDD + 0,3 V).
    RailLimit { name: String, net: NetId, rail: NetId, margin: f64 },
    /// Un LED (o un diodo) con su caída a una corriente; `max_a` es la corriente máxima continua que aguanta.
    Led { name: String, anode: NetId, cathode: NetId, vf: f64, if_a: f64, max_a: f64 },
    /// Un pulsador: cerrado conduce `on_ohms`, abierto no hay nada.
    Button { name: String, a: NetId, b: NetId, on_ohms: f64 },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DiagKind {
    /// Algún máximo absoluto del datasheet (corriente de pin, diodos de protección, tensión fuera de rail).
    Stress(StressKind),
    BrownOut,
    PowerLost,
    LedOverCurrent,
    /// Un pin de entrada sin nada conectado.
    FloatingInput,
    /// El chip no trae el tipo de buffer de un pin: sus umbrales son una suposición (confianza desconocida).
    BufferUnknown,
    /// Una línea I2C no llega a los umbrales de entrada de un dispositivo concreto (VIH o VIL propios, p. ej. un dispositivo de 3,3 V con el bus a 5 V).
    I2cDeviceLevel,
    /// Una entrada digital se queda de forma sostenida entre VIL y VIH (p. ej. una salida de 3,3 V en un pin de 5 V): su lectura no está definida.
    IndeterminateInput,
    /// El driver trabaja por encima de la mayor corriente medida de su curva: la tensión es una extrapolación lineal, un resultado estimado.
    CurveExtrapolated,
    /// El chip corre a una frecuencia que su VDD no permite según el gráfico tensión-frecuencia del datasheet (fuera de las condiciones de funcionamiento).
    OutOfRangeClock,
    /// La retención de datos de SDA del maestro es menor que la que exige un dispositivo.
    I2cHoldTime,
    /// El bus I2C no tiene resistencia de subida en una de sus líneas.
    MissingPullup,
    /// El chip se alimenta por un pin (diodo de protección) y no por VDD.
    ParasiticPower,
    /// Una línea I2C que un transistor baja no llega a nivel bajo (VIL del chip): una resistencia de subida demasiado fuerte o un cortocircuito a una tensión alta.
    I2cStuckHigh,
    /// Una línea I2C en bajo supera el VOL de la especificación del bus (0,4 V).
    I2cVol,
    /// Una línea I2C en bajo hunde más de los 3 mA de la especificación del bus.
    I2cSink,
    /// Una línea I2C suelta no llega a nivel alto (VIH del chip): pull-up demasiado débil, a una tensión menor o cortocircuitada a masa.
    I2cNoHigh,
    /// El flanco de subida de una línea I2C tarda más de 1 µs (30 % a 70 %, modo estándar de UM10204): resistencia de subida demasiado grande o demasiada capacidad.
    I2cSlowEdge,
    /// Una red de un módulo apagado recibe tensión por un diodo de protección de otro pin.
    ReversePower,
    /// Una red supera el máximo absoluto de un dispositivo respecto a su alimentación.
    AbsMax,
    /// Un pulso o un periodo en T0CKI/T1CKI por debajo del mínimo del datasheet para la configuración del temporizador: el conteo no está garantizado.
    ClockPulse,
    /// El consumo del chip en este estado es una estimación del simulador y no un dato del fabricante (reset, un módulo con un solo comparador, una temperatura sin dato...).
    EstimatedConsumption,
    /// El ADC convierte sin garantías: adquisición que no llega a ½ LSb o referencia externa sin conectar.
    AdcValidity,
    /// La unión supera TJ (150 °C, el dato del datasheet para el cálculo de la potencia derrateada). El PIC no se apaga por temperatura y el datasheet no da un tiempo de vida: es un aviso.
    JunctionOverTemp,
    /// Un componente del chip cambió de estado de forma persistente (avería provocada, regla con fuente o sustitución).
    ComponentDamaged,
    /// El chip disipa de forma sostenida más que la potencia máxima admisible (la menor entre la máxima absoluta y la derrateada, nota 3 de 17.6).
    PowerDissipation,
    /// Tiempo acumulado con la unión por encima de TJ (por décadas): información de exposición, no un criterio de daño.
    ThermalExposure,
    /// Parámetros térmicos sin respaldo del fabricante (capacidades térmicas) o con condiciones desconocidas (θJA típico sin placa ni aire).
    EstimatedThermal,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub at: SimTime,
    pub kind: DiagKind,
    /// El componente (`D1`, `V1`, `PIC RB0`...).
    pub component: String,
    /// La red o conexión implicada, si hay.
    pub net: Option<String>,
    /// Qué pasó, con las cifras y la cita del límite.
    pub cause: String,
}

#[derive(Clone)]
struct PicPin {
    port: char,
    bit: u8,
    net: NetId,
    name: String,
    /// El buffer del pin como E/S de puerto según la tabla de pines del fabricante; `None` = el dato **no existe** para este chip (se lee como TTL y se avisa).
    buffer: Option<Buffer>,
    /// El buffer de sus funciones de entrada de periférico (INT, T0CKI, T1CKI, T1G, SS...) cuando difiere del de puerto: RB0 es TTL como puerto y Schmitt como INT.
    periph: Option<Buffer>,
    /// El canal analógico del pin (`ANn`), si lo tiene.
    an: Option<usize>,
    /// La corriente de fuga del pin hacia masa (A; negativa = sale de masa hacia el pin) si quien arma el circuito la fija; sin ella se supone una resistencia de 100 MΩ (L46).
    leak_a: Option<f64>,
}

/// Los buffers digitales de la tabla del fabricante (`AN`, `XTAL` y `HV` no son entradas digitales).
fn buffer_of(name: &str) -> Option<Buffer> {
    match name {
        "TTL" => Some(Buffer::Ttl),
        "ST" => Some(Buffer::Schmitt),
        _ => None,
    }
}

pub struct CircuitBuilder<'a> {
    pack: &'a DevicePack,
    sim: &'a SimRegisters,
    electrical: &'a ElectricalSpec,
    seed: u64,
    nets: Vec<String>,
    parts: Vec<Part>,
    pins: Vec<PicPin>,
    power: Option<(NetId, f64, f64)>,
    /// El consumo del chip sale de las curvas del fabricante (`pic_power_datasheet`) y no de un valor fijo.
    consumption: Option<crate::consumption::Case>,
    ramp_s: f64,
    i2c: Option<(NetId, NetId)>,
    devices: Vec<Box<dyn FnOnce(&mut System)>>,
    program: Vec<(u32, u16)>,
    /// La carga inicial de cada condensador con nombre (V); sin ella arranca descargado.
    precharge: Vec<(String, f64)>,
    /// (paquete, capacidades térmicas J/K si se fijan, temperatura de arranque de la unión si ya venía caliente).
    thermal: Option<(String, Option<(f64, f64)>, Option<f64>)>,
    mode: crate::damage::SimMode,
    rules: Vec<crate::damage::Rule>,
}

impl<'a> CircuitBuilder<'a> {
    pub fn new(pack: &'a DevicePack, sim: &'a SimRegisters, electrical: &'a ElectricalSpec, seed: u64) -> Self {
        CircuitBuilder { pack, sim, electrical, seed, nets: vec!["GND".into()], parts: Vec::new(), pins: Vec::new(), power: None, consumption: None, ramp_s: 0.0, i2c: None, devices: Vec::new(), program: Vec::new(), precharge: Vec::new(), thermal: None, mode: crate::damage::SimMode::Preventive, rules: Vec::new() }
    }

    /// El modo de simulación del daño (M3r): `Preventive` (por omisión) solo registra exposiciones; `Physical` aplica las reglas con fuente; `FaultInjection` permite provocar averías.
    pub fn sim_mode(&mut self, mode: crate::damage::SimMode) -> &mut Self {
        self.mode = mode;
        self
    }

    /// Un modelo de daño con su fuente (página del datasheet o medición): se aplica en el modo físico. Sin fuente se rechaza.
    pub fn damage_rule(&mut self, rule: crate::damage::Rule) -> Result<&mut Self, String> {
        rule.valid()?;
        self.rules.push(rule);
        Ok(self)
    }

    /// Activa el modelo térmico (M3q) con el paquete dado (`PDIP40`, `QFN44`, `TQFP44`): θJA y θJC del datasheet, capacidades térmicas estimadas (ver `thermal::default_capacities`). El
    /// ambiente es `sys.analog.temp_c`; la unión y la cápsula arrancan a esa temperatura.
    pub fn pic_thermal(&mut self, package: &str) -> &mut Self {
        self.thermal = Some((package.to_string(), None, None));
        self
    }

    /// Sustituye las capacidades térmicas estimadas (J/K de la unión y de la cápsula) por las del montaje.
    pub fn thermal_capacities(&mut self, die_j_per_k: f64, case_j_per_k: f64) -> &mut Self {
        if let Some(t) = &mut self.thermal {
            t.1 = Some((die_j_per_k, case_j_per_k));
        }
        self
    }

    /// El chip arranca con la unión y la cápsula a esta temperatura (ya estaba caliente).
    pub fn thermal_soak(&mut self, tj_c: f64) -> &mut Self {
        if let Some(t) = &mut self.thermal {
            t.2 = Some(tj_c);
        }
        self
    }

    /// El condensador `name` parte con `volts` entre sus bornes (un condensador externo que ya estaba cargado cuando el chip arranca).
    pub fn precharge(&mut self, name: &str, volts: f64) -> &mut Self {
        self.precharge.push((name.to_string(), volts));
        self
    }

    /// Una red con nombre (la misma llamada con el mismo nombre da la misma red).
    pub fn net(&mut self, name: &str) -> NetId {
        if name.eq_ignore_ascii_case("GND") {
            return GND;
        }
        match self.nets.iter().position(|n| n == name) {
            Some(i) => NetId(i),
            None => {
                self.nets.push(name.to_string());
                NetId(self.nets.len() - 1)
            }
        }
    }

    pub fn add(&mut self, p: Part) -> &mut Self {
        self.parts.push(p);
        self
    }

    /// Conecta un pin del chip (`"RB0"`, `"RC3"`, `"GP2"`) a una red.
    /// Fija la fuga del pin `name` (A, positiva hacia masa): el datasheet da solo un límite sin signo (DS40001291H, D060: ±1 µA en alta impedancia; Figura 9-4: ±500 nA en una
    /// entrada analógica), de modo que el signo y el valor para un chip concreto los pone quien lo prueba (el peor caso es el máximo con el signo que más desvía). Falla si el pin no está.
    pub fn pin_leak(&mut self, name: &str, amps: f64) -> Result<&mut Self, String> {
        let up = name.to_ascii_uppercase();
        let p = self.pins.iter_mut().find(|p| p.name == up).ok_or_else(|| format!("pin '{name}' sin declarar: pic_pin primero"))?;
        p.leak_a = Some(amps);
        Ok(self)
    }

    pub fn pic_pin(&mut self, name: &str, net: NetId) -> Result<&mut Self, String> {
        let up = name.to_ascii_uppercase();
        let (port, bit) = if let Some(rest) = up.strip_prefix("GP") {
            (port_letter("GP").unwrap(), rest.parse::<u8>().map_err(|_| format!("pin '{name}' no válido"))?)
        } else if let Some(rest) = up.strip_prefix('R') {
            let mut c = rest.chars();
            let (Some(l), r) = (c.next(), c.as_str()) else { return Err(format!("pin '{name}' no válido")) };
            (l, r.parse::<u8>().map_err(|_| format!("pin '{name}' no válido"))?)
        } else {
            return Err(format!("pin '{name}' no válido (se espera RB0, GP2...)"));
        };
        let def = self.pack.pins.packages.first().and_then(|pk| pk.pins.iter().find(|p| p.name == up));
        let functions: &[String] = def.map_or(&[], |p| &p.functions);
        // el buffer sale de la tabla de pines del fabricante del chip (pin y función), no de los nombres: sin ella el dato se desconoce
        let table = def.and_then(|p| p.buffers.as_ref());
        let buffer = table.and_then(|t| buffer_of(&t.gpio));
        let periph = table.and_then(|t| t.functions.iter().filter_map(|(_, b)| buffer_of(b)).find(|b| Some(*b) != buffer));
        let an = functions.iter().find_map(|f| f.strip_prefix("AN").and_then(|n| n.parse::<usize>().ok()));
        self.pins.push(PicPin { port, bit, net, name: up, buffer, periph, an, leak_a: None });
        Ok(self)
    }

    /// El pin VDD del chip va a `vdd` (VSS a masa). `idd_run_a` es lo que consume ejecutando y `off_ohms` la resistencia que presenta en reset: **el datasheet no los da** (L46),
    /// los pone quien arma el circuito.
    pub fn pic_power(&mut self, vdd: NetId, idd_run_a: f64, off_ohms: f64) -> &mut Self {
        self.power = Some((vdd, idd_run_a, off_ohms));
        self.consumption = None;
        self
    }

    /// El tiempo que tarda la corriente del chip en llegar a su valor nuevo tras despertar, activar un módulo o cambiar de reloj (rampa lineal). **El datasheet no lo da** (L54):
    /// por omisión 0 (escalón); quien conozca el chip lo fija.
    pub fn current_ramp(&mut self, seconds: f64) -> &mut Self {
        self.ramp_s = seconds.max(0.0);
        self
    }

    /// Como `pic_power`, pero el consumo sale de las curvas del fabricante (`electrical.json`, M3p): IDD según el origen y la frecuencia del reloj y la VDD, IPD en SLEEP y lo que suma cada
    /// módulo activo, típico o máximo según `case`. `off_ohms` sigue siendo lo que presenta sin alimentación (por debajo de ~1 V). Falla en `build` si el chip no trae las curvas.
    pub fn pic_power_datasheet(&mut self, vdd: NetId, off_ohms: f64, case: crate::consumption::Case) -> &mut Self {
        self.power = Some((vdd, 0.0, off_ohms));
        self.consumption = Some(case);
        self
    }

    /// Declara que `sda` y `scl` forman el bus I2C del chip: sus resistencias de subida son las resistencias físicas de esas redes a VDD y su capacidad la de los condensadores
    /// y el pin.
    pub fn i2c_bus(&mut self, sda: NetId, scl: NetId) -> &mut Self {
        self.i2c = Some((sda, scl));
        self
    }

    pub fn i2c_device(&mut self, d: impl I2cDevice + Send + 'static) -> &mut Self {
        self.devices.push(Box::new(move |sys: &mut System| sys.lines.i2c.add_device(d)));
        self
    }

    /// Un dispositivo I2C con nombre y sus propios parámetros eléctricos (resistencia de salida, umbrales VIH/VIL, retención mínima), cada uno con su procedencia: ve la línea cuando
    /// cruza **sus** umbrales y la baja con **su** resistencia.
    pub fn i2c_device_with(&mut self, name: &str, d: impl I2cDevice + Send + 'static, elec: DevElec) -> &mut Self {
        let name = name.to_string();
        self.devices.push(Box::new(move |sys: &mut System| sys.lines.i2c.add_device_with(&name, d, Some(elec))));
        self
    }

    /// La retención de datos de SDA tras la bajada de SCL del maestro (por omisión 100 ns, **estimada**: no está medida en el MSSP real, L48).
    pub fn i2c_data_hold(&mut self, ps: u64, confidence: Confidence) -> &mut Self {
        self.devices.push(Box::new(move |sys: &mut System| sys.lines.i2c.set_data_hold(ps, confidence)));
        self
    }

    /// El programa (palabras de flash y de configuración) con que arranca el chip.
    pub fn program(&mut self, words: impl IntoIterator<Item = (u32, u16)>) -> &mut Self {
        self.program.extend(words);
        self
    }

    pub fn build(self) -> Result<CircuitSim, String> {
        let consumption = match self.consumption {
            Some(case) => Some((crate::consumption::Consumption::from_spec(self.electrical).ok_or("el chip no trae las curvas de consumo (idd.*, ipd.*) en electrical.json")?, case)),
            None => None,
        };
        let thermal = match &self.thermal {
            Some((pkg, caps, soak)) => {
                let mut t = crate::thermal::Thermal::from_spec(self.electrical, pkg, *caps, 25.0)?;
                if let Some(tj) = soak {
                    t.soak(*tj);
                }
                Some(t)
            }
            None => None,
        };
        let n_pins = self.pins.len();
        let (vdd, idd_run, off_ohms) = self.power.ok_or("el montaje no conecta el pin VDD del chip: use pic_power")?;
        let mut sys = System::new_with(self.pack, self.sim, Some(self.electrical), Fill::Zero)?;
        sys.realistic_startup = false;
        sys.lines.live_inputs = true;
        sys.load_words(self.program.iter().copied());
        sys.set_supply_external()?;
        let base = PinSpec::from_spec(self.electrical)?;
        let var = ChipVariation::draw(self.electrical, self.seed);
        let pin = var.pin_spec(&base, self.electrical);
        let monitor = StressMonitor::from_spec(self.electrical)?;
        let mut diags = Vec::new();
        let name_of = |n: NetId| self.nets[n.0].clone();
        // el bus I2C: las resistencias de subida son las físicas entre la red de la línea y VDD
        let mut i2c_pullups = None;
        if let Some((sda, scl)) = self.i2c {
            let mut ohms = [None, None];
            let mut farads = [pin.cap_f(); 2];
            for (i, line) in [sda, scl].into_iter().enumerate() {
                let mut g = 0.0;
                for p in &self.parts {
                    match p {
                        // una resistencia hacia cualquier red que no sea masa es una resistencia de subida (a VDD o a otra tensión)
                        Part::Resistor { name, a, b, ohms: r, tol } if (*a == line && *b != GND && *b != sda && *b != scl) || (*b == line && *a != GND && *a != sda && *a != scl) => g += 1.0 / (r * tolerance_factor(self.seed, name, *tol)),
                        Part::Capacitor { a, b, farads: c, .. } if *a == line || *b == line => farads[i] += c,
                        _ => {}
                    }
                }
                if g > 0.0 {
                    ohms[i] = Some(1.0 / g);
                } else {
                    diags.push(Diagnostic {
                        at: SimTime::ZERO,
                        kind: DiagKind::MissingPullup,
                        component: format!("bus I2C ({})", if i == 0 { "SDA" } else { "SCL" }),
                        net: Some(name_of(line)),
                        cause: format!("ninguna resistencia de la red {} a una tensión: la línea no sube", name_of(line)),
                    });
                }
            }
            let pu = I2cPullups { ohms, farads, vih_frac: 0.7 };
            i2c_pullups = Some(pu);
            sys.lines.i2c.set_pullups(pu);
            for d in self.devices {
                d(&mut sys);
            }
        }
        for p in &self.pins {
            if p.port == 'A' && p.bit > 7 || p.net.0 >= self.nets.len() {
                return Err(format!("pin {} mal conectado", p.name));
            }
        }
        // al encender, la capacidad de cada pin está descargada: una red de resistencia alta tarda en subir de verdad
        let pin_cap_v = vec![0.0; self.pins.len()];
        // la carga inicial de cada condensador, en el orden en que la red los integra (los de las líneas I2C los lleva el bus)
        let i2c_nets = self.i2c;
        let cap_v: Vec<f64> = self
            .parts
            .iter()
            .filter_map(|p| match p {
                Part::Capacitor { name, a, b, .. } if !i2c_nets.is_some_and(|(x, y)| *a == x || *a == y || *b == x || *b == y) => Some(self.precharge.iter().rev().find(|c| &c.0 == name).map_or(0.0, |c| c.1)),
                _ => None,
            })
            .collect();
        // el condensador de muestreo del ADC lo integra la red cuando el interruptor está cerrado sobre un pin del montaje
        let adc_switch = crate::adc::SamplingSwitch::from_spec(self.electrical);
        if adc_switch.is_some() {
            sys.analog.adc_net = true;
            for p in &self.pins {
                if let Some(ch) = p.an {
                    if sys.analog.adc_channels.len() <= ch {
                        sys.analog.adc_channels.resize(ch + 1, false);
                    }
                    sys.analog.adc_channels[ch] = true;
                }
            }
        }
        Ok(CircuitSim {
            adc_plan: Vec::new(),
            adc_switch,
            sys,
            nets: self.nets,
            parts: self.parts,
            pins: self.pins,
            vdd,
            idd_run,
            consumption,
            load: None,
            ramp_s: self.ramp_s,
            ramp: None,
            last_idd: idd_run,
            thermal,
            heat_w: 0.0,
            mode: self.mode,
            rules: self.rules.clone(),
            rules_done: Vec::new(),
            pin_faults: vec![Vec::new(); n_pins],
            core_fault: None,
            tracker: Default::default(),
            damage_log: Vec::new(),
            generation: 0,
            damage_seq: 0,
            last_supply_amps: (0.0, 0.0),
            exposure_decade: i32::MIN,
            last_over_s: 0.0,
            off_ohms,
            fosc_limits: [(4.0e6, "op.vdd_min_fosc_4mhz_v"), (10.0e6, "op.vdd_min_fosc_10mhz_v"), (20.0e6, "op.vdd_min_fosc_20mhz_v")].into_iter().filter_map(|(hz, k)| self.electrical.param(k).and_then(|p| p.min).map(|v| (hz, v))).collect(),
            fosc_8mhz: self.electrical.param("op.vdd_min_fosc_8mhz_hfintosc_ec_v").and_then(|p| p.min),
            i2c: self.i2c,
            pin,
            monitor,
            seed: self.seed,
            diagnostics: diags,
            seen: HashSet::new(),
            last_level: Vec::new(),
            extrap_since: Vec::new(),
            last_periph: Vec::new(),
            indet_since: Vec::new(),
            driven_ext: Vec::new(),
            floating_since: Vec::new(),
            events_seen: 0,
            vdd_volts: 0.0,
            pressed: HashSet::new(),
            bounces: Vec::new(),
            last_t: None,
            step_h: H_MIN_S,
            h_event: H_MIN_S,
            substeps: 0,
            warn_seen: 0,
            cap_v,
            pin_cap_v,
            volts: Vec::new(),
            i2c_pullups,
            i2c_farads: i2c_pullups.map_or([0.0; 2], |p| p.farads),
            i2c_elec: None,
        })
    }
}

pub struct CircuitSim {
    pub sys: System,
    nets: Vec<String>,
    parts: Vec<Part>,
    pins: Vec<PicPin>,
    vdd: NetId,
    idd_run: f64,
    consumption: Option<(crate::consumption::Consumption, crate::consumption::Case)>,
    /// Lo que hace el chip a efectos de consumo, fijado al empezar cada tramo de la red.
    load: Option<(crate::consumption::Activity, crate::consumption::Modules)>,
    ramp_s: f64,
    /// El cambio de estado en curso: la hora en que empezó y la corriente de la que parte.
    ramp: Option<(SimTime, f64)>,
    /// La última corriente de núcleo (A) que se puso en la red.
    last_idd: f64,
    /// El modelo térmico (M3q), si el montaje lo pide, y la potencia que se disipó dentro del chip en el último paso.
    thermal: Option<crate::thermal::Thermal>,
    heat_w: f64,
    mode: crate::damage::SimMode,
    rules: Vec<crate::damage::Rule>,
    /// Qué regla ya se aplicó a qué componente.
    rules_done: Vec<(usize, String)>,
    /// Las averías de cada pin (en el orden de `pins`) y la del núcleo.
    pin_faults: Vec<Vec<crate::damage::PinFault>>,
    core_fault: Option<crate::damage::CoreFault>,
    tracker: crate::damage::Tracker,
    damage_log: Vec<crate::damage::DamageEvent>,
    /// Cuántas veces se sustituyó el chip: la exposición solo cuenta dentro de una generación.
    generation: u32,
    damage_seq: u32,
    /// Las corrientes que entraron por VDD y salieron por VSS en el último paso (A), con las de los pines y las del bus I2C.
    last_supply_amps: (f64, f64),
    /// Década de exposición a TJ ya avisada.
    exposure_decade: i32,
    /// `seconds_over_tj` del modelo térmico en el paso anterior.
    last_over_s: f64,
    /// (frecuencia máxima, VDD mínima) del datasheet; vacío si el chip no trae la tabla.
    fosc_limits: Vec<(f64, f64)>,
    /// VDD mínima con FOSC ≤ 8 MHz si el reloj es el HFINTOSC o EC (D001): con otro origen a esa frecuencia manda la de ≤ 10 MHz.
    fosc_8mhz: Option<f64>,
    off_ohms: f64,
    i2c: Option<(NetId, NetId)>,
    pin: PinSpec,
    monitor: StressMonitor,
    seed: u64,
    /// Todo lo que el montaje ha hecho mal hasta ahora, en orden.
    pub diagnostics: Vec<Diagnostic>,
    seen: HashSet<(DiagKind, String)>,
    last_level: Vec<bool>,
    /// Desde cuándo trabaja el driver de cada pin por encima de la corriente medida de su curva.
    extrap_since: Vec<Option<SimTime>>,
    last_periph: Vec<Option<bool>>,
    /// Desde cuándo está cada pin de entrada con una tensión entre VIL y VIH (zona indeterminada).
    indet_since: Vec<Option<SimTime>>,
    driven_ext: Vec<bool>,
    floating_since: Vec<Option<SimTime>>,
    events_seen: usize,
    /// La tensión de VDD que salió de la red en el último paso.
    pub vdd_volts: f64,
    pressed: HashSet<String>,
    bounces: Vec<(String, bool, Vec<SimTime>)>,
    /// Las conexiones de CHOLD que el programa ya ordenó (hora, canal) y que la red aún no integró.
    adc_plan: Vec<(SimTime, Option<usize>)>,
    /// CHOLD, RIC y RSS del ADC, si el chip los declara.
    adc_switch: Option<crate::adc::SamplingSwitch>,
    /// Hasta qué hora está resuelta la red.
    last_t: Option<SimTime>,
    /// El subpaso (s) con el que se sigue integrando: crece mientras la red está tranquila y vuelve al mínimo en cada cambio de estímulo.
    step_h: f64,
    /// El subpaso con que arrancó la última vez la respuesta a un cambio de estímulo (lo que la red pedía): las siguientes respuestas parten de él.
    h_event: f64,
    /// Cuántas veces se resolvió la red (un subpaso de integración cada una): mide el coste.
    pub substeps: u64,
    warn_seen: usize,
    cap_v: Vec<f64>,
    pin_cap_v: Vec<f64>,
    volts: Vec<f64>,
    /// Las resistencias de subida y la capacidad que el montaje le dio al bus I2C (de sus resistencias y condensadores físicos).
    pub i2c_pullups: Option<I2cPullups>,
    i2c_farads: [f64; 2],
    /// Lo que la red física dice de SDA y SCL en el último paso.
    pub i2c_elec: Option<[LineElec; 2]>,
}

fn elem_ohms(seed: u64, name: &str, ohms: f64, tol: f64) -> f64 {
    ohms * tolerance_factor(seed, name, tol)
}

impl CircuitSim {
    fn net_name(&self, n: NetId) -> String {
        self.nets[n.0].clone()
    }

    fn report(&mut self, at: SimTime, kind: DiagKind, component: String, net: Option<NetId>, cause: String) {
        if self.seen.insert((kind, component.clone())) {
            let net = net.map(|n| self.net_name(n));
            self.diagnostics.push(Diagnostic { at, kind, component, net, cause });
        }
    }

    fn is_i2c_net(&self, n: NetId) -> bool {
        self.i2c.is_some_and(|(a, b)| n == a || n == b)
    }

    /// El nivel que el chip dice que saca en ese pin ahora (`None` = lo suelta).
    fn driven(&self, port: char, bit: u8, t: SimTime) -> Option<bool> {
        // los periféricos publican por adelantado los flancos de un carácter entero: vale el último con hora ≤ t
        let v = self.sys.lines.pin_out.get(pin_index(port, bit))?;
        v[..v.partition_point(|e| e.0 <= t)].last().and_then(|e| e.1)
    }

    /// Las horas, dentro de `(a, b)`, en las que cambia un estímulo de la red: un driver del chip (puerto, EUSART, PWM...), un escalón de carga o un contacto que rebota.
    fn stimulus_times(&self, a: SimTime, b: SimTime) -> Vec<SimTime> {
        let mut v: Vec<SimTime> = Vec::new();
        for p in &self.pins {
            if let Some(w) = self.sys.lines.pin_out.get(pin_index(p.port, p.bit)) {
                v.extend(w.iter().map(|e| e.0).filter(|t| *t >= a && *t < b));
            }
        }
        for p in &self.parts {
            match p {
                Part::Load { steps, .. } => v.extend(steps.iter().map(|s| s.0).filter(|t| *t >= a && *t < b)),
                // una rampa a trozos cambia de pendiente en cada punto: un pulso de unos ns entre dos puntos no puede quedar dentro de un paso
                Part::Supply { ramp: Some(r), .. } => v.extend(r.iter().map(|s| s.0).filter(|t| *t >= a && *t < b)),
                _ => {}
            }
        }
        for (_, _, times) in &self.bounces {
            v.extend(times.iter().copied().filter(|t| *t >= a && *t < b));
        }
        v.extend(self.adc_plan.iter().map(|e| e.0).filter(|t| *t >= a && *t < b));
        v.sort();
        v.dedup();
        v
    }

    /// El canal de la red que tiene CHOLD conectado en `t`: lo que el ADC publicó al terminar su último ciclo, con las conexiones ya ordenadas aplicadas hasta `t`.
    fn sampling_at(&self, t: SimTime) -> Option<usize> {
        let mut ch = self.sys.analog.adc_sampling;
        for (when, c) in &self.adc_plan {
            if *when <= t {
                ch = c.filter(|c| self.sys.analog.net_channel(*c));
            }
        }
        ch
    }

    /// Lo que el chip consume ahora de VDD (A, sin las corrientes de los pines, que la red ya resuelve) con la VDD de la red; `None` si el consumo no sale del modelo del fabricante.
    fn core_amps(&mut self, running: bool, ts: SimTime) -> Option<f64> {
        let (model, case) = self.consumption.as_ref()?;
        let vdd = self.vdd_volts.max(0.0);
        if !running && vdd < 1.0 {
            return None;
        }
        let (act, mods) = self.load.unwrap_or((crate::consumption::Activity::Reset, Default::default()));
        let d = model.draw(act, &mods, vdd, self.sys.analog.chip_temp_c(), *case)?;
        if d.confidence != Confidence::Documented {
            let what = match act {
                crate::consumption::Activity::Run { .. } => "ejecutando",
                crate::consumption::Activity::Sleep => "en SLEEP",
                crate::consumption::Activity::Reset => "en reset",
            };
            let at = self.sys.cpu.time;
            // con el típico se da también el máximo a esta temperatura: es la cota superior que el datasheet sí documenta
            let bound = (*case == crate::consumption::Case::Typical).then(|| model.draw(act, &mods, vdd, self.sys.analog.chip_temp_c(), crate::consumption::Case::Maximum)).flatten().map(|m| format!("; el máximo a {:.0} °C es {:.3} mA", self.sys.analog.chip_temp_c(), m.amps * 1e3)).unwrap_or_default();
            self.report(at, DiagKind::EstimatedConsumption, format!("PIC consumo {what} ({:?})", d.confidence), None, format!("el consumo del chip {what} ({:.3} mA a {vdd:.2} V) no es un dato del fabricante a esta temperatura: es una referencia aproximada ({:?}) que no garantiza ser una cota inferior ni superior{bound}: ver la laguna L54", d.amps * 1e3, d.confidence));
        }
        let amps = match self.ramp {
            Some((t0, from)) if self.ramp_s > 0.0 => {
                let f = ((ts.ps().saturating_sub(t0.ps())) as f64 * 1e-12 / self.ramp_s).clamp(0.0, 1.0);
                from + (d.amps - from) * f
            }
            _ => d.amps,
        };
        Some(amps)
    }

    /// Fija lo que el chip hace a efectos de consumo al empezar un tramo en `at`; si cambió, empieza la rampa de la corriente desde la que había.
    fn refresh_load(&mut self, at: SimTime) {
        if self.consumption.is_some() {
            let now = (self.sys.activity(), self.sys.active_modules());
            if self.load.is_some_and(|l| l != now) {
                self.ramp = Some((at, self.last_idd));
            }
            self.load = Some(now);
        }
    }

    /// Integra el calor de un tramo en el modelo térmico, si lo hay, y avisa de lo que el datasheet limita.
    fn advance_thermal(&mut self, at: SimTime, dt: f64, watts: f64) {
        let ta = self.sys.analog.temp_c;
        let Some(th) = self.thermal.as_mut() else { return };
        th.start_at(ta);
        let first = th.elapsed_s == 0.0;
        th.advance(ta, watts, dt);
        let tj = th.junction_c();
        self.sys.analog.die_temp_c = Some(tj);
        let (tj_max, over_s, p_avg, limit, pkg, theta) = (th.tj_max_c, th.seconds_over_tj, th.sustained_power_w(), th.power_limit_w(ta), th.package.clone(), th.theta_ja);
        let (cd, cc, tau) = (th.c_die, th.c_case, th.die_tau_s());
        if first {
            self.report(at, DiagKind::EstimatedThermal, "PIC térmico".into(), None, format!("las capacidades térmicas ({:.1} mJ/K la unión y {:.2} J/K la cápsula {pkg}, constante de tiempo de la unión {:.0} ms) no son datos del fabricante sino estimaciones de orden de magnitud, y θJA = {theta} °C/W es un valor típico sin condiciones de placa ni de flujo de aire: la velocidad del calentamiento y el valor final son aproximados (laguna L55)", cd * 1e3, cc, tau * 1e3));
        }
        if tj > tj_max {
            self.report(at, DiagKind::JunctionOverTemp, "PIC".into(), None, format!("la unión llega a {tj:.1} °C, por encima de TJ = {tj_max:.0} °C (TH03), con {watts:.2} W disipados y el ambiente a {ta:.0} °C; el PIC16F887 no tiene apagado térmico y el datasheet no da un tiempo máximo de exposición"));
        }
        if p_avg > limit {
            self.report(at, DiagKind::PowerDissipation, "PIC".into(), None, format!("el chip disipa de forma sostenida {p_avg:.2} W, por encima de la potencia máxima admisible de {limit:.2} W a {ta:.0} °C (la menor entre la máxima absoluta y PDER = (TJ - TA)/θJA, nota 3 de 17.6)"));
        }
        if over_s >= 1e-3 {
            let decade = (over_s / 1e-3).log10().floor() as i32;
            if decade > self.exposure_decade {
                self.exposure_decade = decade;
                self.report(at, DiagKind::ThermalExposure, format!("PIC TJ {decade}"), None, format!("lleva {over_s:.3} s acumulados con la unión por encima de TJ = {tj_max:.0} °C (ahora {tj:.1} °C): el datasheet no da una vida en función de la exposición, es información y no un criterio de daño"));
            }
        }
    }

    /// Registra las exposiciones de este paso (cada límite del datasheet superado, con su historial) y aplica las reglas con fuente si el modo es el físico.
    fn track_exposure(&mut self, at: SimTime, dt: f64, snap: &Snapshot, heat: f64) {
        use crate::damage::{Active, ExposureKind};
        let mut active: Vec<Active> = Vec::new();
        for (kind, subject, value, limit, cite) in self.monitor.now.clone() {
            if kind == StressKind::Contention {
                continue;
            }
            let (component, net, volts, amps) = match &subject {
                Some(s) => {
                    let pin = snap.pins.iter().find(|p| &p.name == s);
                    (format!("PIC {s}"), self.pins.iter().find(|p| &p.name == s).map(|p| self.net_name(p.net)), pin.map_or(0.0, |p| p.volts), pin.map_or(0.0, |p| p.amps))
                }
                None => ("PIC alimentación".to_string(), Some(self.net_name(self.vdd)), snap.vdd, if kind == StressKind::VssCurrent { snap.i_vss } else { snap.i_vdd }),
            };
            active.push(Active { kind: ExposureKind::Stress(kind), component, net, cause: format!("{kind:?}: {value:.4} contra el límite {limit:.4} ({cite})"), limit, value, volts, amps, dt });
        }
        let tj = self.thermal.as_ref().map(|t| t.junction_c());
        if let Some(th) = &self.thermal {
            let ta = self.sys.analog.temp_c;
            // el tiempo por encima de TJ es el que calcula el modelo térmico (con la hora del cruce dentro del paso), el mismo que `Thermal::seconds_over_tj`
            let over_dt = (th.seconds_over_tj - self.last_over_s).max(0.0);
            self.last_over_s = th.seconds_over_tj;
            if th.junction_c() > th.tj_max_c || over_dt > 0.0 {
                active.push(Active { kind: ExposureKind::JunctionOverTemp, component: "PIC unión".into(), net: None, cause: format!("la unión está a {:.1} °C, por encima de TJ = {:.0} °C (TH03)", th.junction_c(), th.tj_max_c), limit: th.tj_max_c, value: th.junction_c(), volts: snap.vdd, amps: snap.i_vdd, dt: over_dt });
            }
            if th.sustained_power_w() > th.power_limit_w(ta) {
                active.push(Active { kind: ExposureKind::PowerDissipation, component: "PIC unión".into(), net: None, cause: format!("{:.2} W sostenidos contra {:.2} W admisibles a {ta:.0} °C", th.sustained_power_w(), th.power_limit_w(ta)), limit: th.power_limit_w(ta), value: th.sustained_power_w(), volts: snap.vdd, amps: snap.i_vdd, dt });
            }
        }
        self.tracker.update(at, active, heat, tj, self.generation);
        if self.mode == crate::damage::SimMode::Physical && !self.rules.is_empty() {
            self.apply_rules(at);
        }
    }

    /// Aplica las reglas (con su fuente) cuya exposición acumulada ya llegó a su tiempo.
    fn apply_rules(&mut self, at: SimTime) {
        use crate::damage::{Effect, Validation};
        let rules = self.rules.clone();
        for (i, r) in rules.iter().enumerate() {
            let mut comps: Vec<String> = self.tracker.exposures.iter().filter(|e| e.kind == r.exposure && e.generation == self.generation).map(|e| e.component.clone()).collect();
            comps.sort();
            comps.dedup();
            for comp in comps {
                if r.component.as_ref().is_some_and(|c| *c != comp) || self.rules_done.contains(&(i, comp.clone())) {
                    continue;
                }
                if self.tracker.seconds(&comp, r.exposure, self.generation) < r.min_seconds {
                    continue;
                }
                self.rules_done.push((i, comp.clone()));
                let exposure = self.tracker.exposures.iter().rev().find(|e| e.component == comp && e.kind == r.exposure && e.generation == self.generation).cloned();
                let cause = exposure.as_ref().map_or(String::new(), |e| e.cause.clone());
                let validation = Validation::Backed(r.source.clone());
                let what = format!("regla «{}»: {:.3} s de exposición acumulada", r.name, self.tracker.seconds(&comp, r.exposure, self.generation));
                match &r.effect {
                    Effect::Pin(f) => {
                        if let Some(pin) = comp.strip_prefix("PIC ") {
                            let _ = self.set_pin_fault(at, pin, f.clone(), validation, what, cause, exposure);
                        }
                    }
                    Effect::Core(f) => self.set_core_fault(at, f.clone(), validation, what, cause, exposure),
                }
            }
        }
    }

    fn log_change(&mut self, at: SimTime, component: String, from: crate::damage::Health, to: crate::damage::Health, what: String, validation: crate::damage::Validation, exposure: Option<crate::damage::Exposure>, cause: String) {
        self.damage_seq += 1;
        let net = self.pins.iter().find(|p| format!("PIC {}", p.name) == component).map(|p| p.net);
        self.report(at, DiagKind::ComponentDamaged, format!("{component} #{}", self.damage_seq), net, format!("{component}: {what} ({from:?} → {to:?}); causa original: {}", if cause.is_empty() { "sin exposición previa" } else { &cause }));
        self.damage_log.push(crate::damage::DamageEvent { at, component, from, to, what, validation, exposure, cause });
    }

    fn set_pin_fault(&mut self, at: SimTime, pin: &str, fault: crate::damage::PinFault, validation: crate::damage::Validation, why: String, cause: String, exposure: Option<crate::damage::Exposure>) -> Result<(), String> {
        fault.valid()?;
        let k = self.pins.iter().position(|p| p.name.eq_ignore_ascii_case(pin)).ok_or_else(|| format!("el montaje no usa el pin {pin}"))?;
        let comp = format!("PIC {}", self.pins[k].name);
        let from = self.health(&comp);
        self.pin_faults[k].push(fault.clone());
        let to = self.health(&comp);
        self.log_change(at, comp, from, to, format!("{} ({why})", fault.label()), validation, exposure, cause);
        Ok(())
    }

    fn set_core_fault(&mut self, at: SimTime, fault: crate::damage::CoreFault, validation: crate::damage::Validation, why: String, cause: String, exposure: Option<crate::damage::Exposure>) {
        let comp = "PIC núcleo".to_string();
        let from = self.health(&comp);
        let label = fault.label();
        self.core_fault = Some(fault);
        let to = self.health(&comp);
        self.log_change(at, comp, from, to, format!("{label} ({why})"), validation, exposure, cause);
    }

    /// Provoca una avería de un pin (`RB0`): solo en los modos de inyección de fallas y físico. La red cambia en el paso siguiente.
    pub fn inject_pin_fault(&mut self, pin: &str, fault: crate::damage::PinFault) -> Result<(), String> {
        if self.mode == crate::damage::SimMode::Preventive {
            return Err("el modo preventivo no altera el circuito: use FaultInjection o Physical".into());
        }
        let at = self.sys.cpu.time;
        self.set_pin_fault(at, pin, fault, crate::damage::Validation::Injected, "avería provocada por el usuario".into(), String::new(), None)
    }

    /// Provoca una avería del núcleo (cortocircuito o fuga interna entre VDD y VSS).
    pub fn inject_core_fault(&mut self, fault: crate::damage::CoreFault) -> Result<(), String> {
        if self.mode == crate::damage::SimMode::Preventive {
            return Err("el modo preventivo no altera el circuito: use FaultInjection o Physical".into());
        }
        fault.valid()?;
        let at = self.sys.cpu.time;
        self.set_core_fault(at, fault, crate::damage::Validation::Injected, "avería provocada por el usuario".into(), String::new(), None);
        Ok(())
    }

    /// Cambia el chip por uno nuevo: sin averías, sin exposición acumulada, a la temperatura del ambiente. El historial (exposiciones y cambios de estado) se conserva.
    pub fn replace_chip(&mut self) {
        let at = self.sys.cpu.time;
        let mut names: Vec<String> = self.pins.iter().map(|p| format!("PIC {}", p.name)).collect();
        names.push("PIC núcleo".into());
        for comp in names {
            let from = self.health(&comp);
            if from >= crate::damage::Health::Degraded {
                self.damage_log.push(crate::damage::DamageEvent { at, component: comp, from, to: crate::damage::Health::Normal, what: "sustitución del chip".into(), validation: crate::damage::Validation::Injected, exposure: None, cause: String::new() });
            }
        }
        for f in &mut self.pin_faults {
            f.clear();
        }
        self.core_fault = None;
        self.rules_done.clear();
        self.tracker.close_all();
        self.generation += 1;
        // un ejemplar nuevo: su estado físico no hereda nada del anterior (la historia queda en el registro del montaje) y sus avisos son suyos
        let ta = self.sys.analog.temp_c;
        if let Some(t) = &mut self.thermal {
            t.replace(ta);
        }
        self.sys.analog.die_temp_c = self.thermal.as_ref().map(|t| t.junction_c());
        self.last_over_s = 0.0;
        self.exposure_decade = i32::MIN;
        self.seen.retain(|(k, _)| !matches!(k, DiagKind::JunctionOverTemp | DiagKind::PowerDissipation | DiagKind::ThermalExposure | DiagKind::Stress(_)));
    }

    /// El estado de un componente (`PIC RB0`, `PIC núcleo`): la peor de sus averías, o `Overloaded` si ahora mismo está fuera de límites.
    pub fn health(&self, component: &str) -> crate::damage::Health {
        use crate::damage::Health;
        let persistent = if component == "PIC núcleo" {
            self.core_fault.as_ref().map_or(Health::Normal, |f| f.health())
        } else {
            self.pins.iter().position(|p| format!("PIC {}", p.name) == component).map_or(Health::Normal, |k| self.pin_faults[k].iter().map(|f| f.health()).max().unwrap_or(Health::Normal))
        };
        let stressed = self.tracker.exposures.iter().any(|e| e.open && e.component == component && e.generation == self.generation);
        if stressed {
            persistent.max(Health::Overloaded)
        } else {
            persistent
        }
    }

    /// Todos los episodios de exposición (cerrados y abiertos), con su historial.
    pub fn exposures(&self) -> &[crate::damage::Exposure] {
        &self.tracker.exposures
    }

    /// Segundos acumulados por un componente en una condición, con el chip actual.
    pub fn exposure_seconds(&self, component: &str, kind: crate::damage::ExposureKind) -> f64 {
        self.tracker.seconds(component, kind, self.generation)
    }

    /// Los cambios de estado persistentes: qué, cuándo, de quién y por qué.
    pub fn damage_log(&self) -> &[crate::damage::DamageEvent] {
        &self.damage_log
    }

    /// Lo que podría dañarse según lo que ya pasó (modo preventivo): cada componente con su exposición acumulada y la aclaración de que es una consecuencia posible.
    pub fn risk_report(&self) -> Vec<String> {
        let mut by: Vec<(String, f64, f64, f64, usize)> = Vec::new();
        for e in self.tracker.exposures.iter().filter(|e| e.generation == self.generation) {
            match by.iter_mut().find(|b| b.0 == e.component) {
                Some(b) => {
                    b.1 += e.duration_s;
                    b.2 = b.2.max(e.peak_amps);
                    b.3 = b.3.max(e.peak_watts);
                    b.4 += 1;
                }
                None => by.push((e.component.clone(), e.duration_s, e.peak_amps, e.peak_watts, 1)),
            }
        }
        by.into_iter()
            .map(|(c, s, a, w, n)| format!("{c}: {n} episodio(s) fuera de los límites del datasheet, {s:.6} s acumulados, pico de {:.1} mA y {w:.2} W; el fabricante advierte de daño permanente posible (DS40001291H p. 239) pero no da un umbral ni un tiempo: consecuencia posible, no una predicción validada", a * 1e3))
            .collect()
    }

    /// El modelo térmico del chip, si el montaje lo activó (`pic_thermal`).
    pub fn thermal(&self) -> Option<&crate::thermal::Thermal> {
        self.thermal.as_ref()
    }

    /// La temperatura de la unión (°C), si hay modelo térmico.
    pub fn junction_temp_c(&self) -> Option<f64> {
        self.thermal.as_ref().map(|t| t.junction_c())
    }

    /// La corriente que entró por VDD y la que salió por VSS en el último paso (A): el núcleo, los drivers, los diodos y lo que el chip hunde en las líneas I2C.
    pub fn supply_amps(&self) -> (f64, f64) {
        self.last_supply_amps
    }

    /// La potencia que se disipó dentro del chip en el último paso (W): núcleo, drivers y diodos de protección, no lo que entrega a componentes externos.
    pub fn chip_heat_w(&self) -> f64 {
        self.heat_w
    }

    /// Lo que el chip consume ahora de VDD (A) y con qué fiabilidad, según el modelo del fabricante; `None` si el montaje usa un consumo fijo (`pic_power`).
    pub fn chip_current(&mut self) -> Option<(f64, Confidence)> {
        let at = self.sys.cpu.time;
        self.refresh_load(at);
        let (model, case) = self.consumption.as_ref()?;
        let (act, mods) = self.load?;
        let d = model.draw(act, &mods, self.vdd_volts.max(0.0), self.sys.analog.chip_temp_c(), *case)?;
        Some((d.amps, d.confidence))
    }

    /// El paso con que arranca la respuesta a un estímulo en `t`: el que pidió la última respuesta, salvo que el estímulo sea la conexión del condensador de muestreo (una constante de
    /// tiempo de decenas de ns de la que nada se sabe aún): ahí se parte del mínimo y se crece.
    fn restart_h(&self, t: SimTime) -> f64 {
        if self.adc_plan.iter().any(|e| e.0 == t) {
            H_MIN_S
        } else {
            self.h_event
        }
    }

    /// Integra la red de `a` a `b`: los estímulos que cambian dentro parten el tramo, y cada trozo se avanza con un paso que deja el cambio de las tensiones de condensador en
    /// `DV_TARGET` (corto mientras algo cambia deprisa, el trozo entero cuando la red está tranquila). El tiempo eléctrico sale del reloj de la red, no del ciclo del procesador.
    fn slice(&mut self, a: SimTime, b: SimTime) {
        if b <= a {
            return;
        }
        let running = !self.sys.in_reset();
        self.refresh_load(a);
        let mut cuts = self.stimulus_times(a, b);
        // un estímulo que cambia justo al empezar el tramo también arranca una respuesta nueva
        let event_at_start = cuts.first() == Some(&a);
        cuts.retain(|t| *t > a);
        cuts.push(b);
        let mut s = a;
        let mut count = 0u32;
        let mut fresh = event_at_start;
        if fresh {
            self.step_h = self.restart_h(a);
        }
        for (i, e) in cuts.into_iter().enumerate() {
            if i > 0 {
                // un estímulo cambió en `s`: lo que pase después es nuevo; se parte del paso que pidió la última respuesta
                self.step_h = self.restart_h(s);
                fresh = true;
            }
            while s < e {
                let left = (e.ps() - s.ps()) as f64 * 1e-12;
                count += 1;
                let h = if count > MAX_SUBSTEPS { left } else { self.step_h.min(left).max(H_MIN_S.min(left)) };
                let next = if h >= left { e } else { s.plus_ps((h * 1e12).round().max(1.0) as u64) };
                let hs = (next.ps() - s.ps()) as f64 * 1e-12;
                let dv = self.solve_at(s, next, running);
                // el cambio por segundo de lo más rápido que hay en la red decide el paso siguiente (a lo sumo el doble del actual)
                let rate = dv / hs.max(1e-12);
                let want = if rate > 0.0 { DV_TARGET / rate } else { f64::INFINITY };
                if fresh {
                    // lo que pidió la red al responder al cambio: la próxima respuesta empieza ahí en vez de volver a bajar desde el mínimo
                    self.h_event = want.clamp(H_MIN_S, 1e-6);
                    fresh = false;
                }
                self.step_h = want.min(4.0 * hs).max(H_MIN_S);
                s = next;
            }
        }
        self.last_t = Some(b);
        self.report_supply_events();
    }

    /// Resuelve la red hasta la hora actual del chip, si queda algo por resolver.
    fn catch_up(&mut self) {
        if let Some(last) = self.last_t {
            let now = self.sys.cpu.time;
            self.slice(last, now);
        }
    }

    /// Avanza el chip un paso. La red se resuelve ciclo a ciclo **antes** de que los periféricos vivan ese ciclo, con los flancos de cada pin a su hora real dentro de él.
    /// Devuelve los ciclos que pasaron.
    pub fn step(&mut self) -> u32 {
        if self.last_t.is_none() {
            // el primer cálculo: un instante, para que el chip vea una red cargada solo desde cero
            let a = self.sys.cpu.time;
            let running = !self.sys.in_reset();
            self.step_h = H_MIN_S;
            self.refresh_load(a);
            self.solve_at(a, a.plus_ps(1_000), running);
            self.last_t = Some(a.plus_ps(1_000));
            self.report_supply_events();
        }
        let cyc = match self.sys.step_pre() {
            StepPhase::Done(c) => c,
            StepPhase::Exec(mut plan) => {
                self.adc_plan = self.sys.adc_plan();
                for i in 1..=plan.cyc {
                    let end = self.sys.next_cycle_end(&plan);
                    let from = self.last_t.unwrap_or(end);
                    self.slice(from, end);
                    self.sys.step_cycle(&mut plan, i);
                    let t = end;
                    self.adc_plan.retain(|e| e.0 > t);
                }
                self.adc_plan.clear();
                self.sys.step_post(plan)
            }
        };
        self.catch_up();
        self.forward_clock_warnings();
        cyc
    }

    /// Los avisos del chip sobre sus entradas de reloj (pulsos y periodos por debajo del mínimo en T0CKI/T1CKI) pasan a ser diagnósticos del montaje.
    fn forward_clock_warnings(&mut self) {
        while self.warn_seen < self.sys.warnings.len() {
            let w = self.sys.warnings[self.warn_seen].clone();
            self.warn_seen += 1;
            if let Some(tag) = ["ADC[acq]", "ADC[ref]"].into_iter().find(|n| w.starts_with(n)) {
                self.report(self.sys.cpu.time, DiagKind::AdcValidity, format!("PIC {tag}"), None, w);
            } else if let Some(name) = ["T0CKI", "T1CKI"].into_iter().find(|n| w.starts_with(n)) {
                let net = self.pins.iter().find(|p| p.name.contains(if name == "T0CKI" { "RA4" } else { "RC0" })).map(|p| p.net);
                let what = if w.contains("periodo") { "periodo" } else { "ancho" };
                self.report(self.sys.cpu.time, DiagKind::ClockPulse, format!("PIC {name} {what}"), net, w);
            }
        }
    }

    /// Resuelve la red en el tramo `(a, b]` con los estímulos (drivers del chip, cargas, pulsadores) que valen en `a`, y la integra con Euler implícito de paso `b - a`. Publica
    /// los cruces de umbral de cada pin con su hora interpolada dentro del tramo. Devuelve lo que más cambió una tensión de condensador (V): con eso `slice` elige el paso.
    fn solve_at(&mut self, a: SimTime, b: SimTime, running: bool) -> f64 {
        self.substeps += 1;
        let t = b;
        let ts = a;
        let vdd_node = self.vdd.0;
        let dt = (b.ps().saturating_sub(a.ps()) as f64 * 1e-12).max(1e-9);
        let n_esr = self.parts.iter().filter(|p| matches!(p, Part::Capacitor { esr, .. } if *esr > 0.0)).count();
        let hold_pin = self.sampling_at(a).and_then(|ch| self.pins.iter().position(|p| p.an == Some(ch) && !self.is_i2c_net(p.net))).filter(|_| self.adc_switch.is_some());
        let mut net = Net::new(self.nets.len() - 1 + n_esr + usize::from(hold_pin.is_some()));
        // los condensadores: Euler implícito (conductancia C/dt en paralelo con una fuente de corriente que recuerda la tensión anterior)
        let mut caps: Vec<(usize, usize)> = Vec::new();
        let mut loads: Vec<(usize, usize, f64)> = Vec::new();
        let mut open_caps: Vec<(usize, Element)> = Vec::new();
        let mut next_internal = self.nets.len();
        let mut hold_node: Option<usize> = None;
        let mut idx_supply: Vec<(usize, String, NetId)> = Vec::new();
        let mut idx_led: Vec<(usize, String, f64)> = Vec::new();
        for p in &self.parts {
            match p {
                Part::Supply { name, net: n, volts, ohms, ramp } => {
                    let v = ramp.as_ref().map_or(*volts, |r| crate::power::Ramp::new(r.clone()).at(t));
                    let i = net.add(Element::Source { node: n.0, volts: v, ohms: *ohms });
                    idx_supply.push((i, name.clone(), *n));
                }
                Part::Resistor { name, a, b, ohms, tol } => {
                    net.add(Element::Resistor { a: a.0, b: b.0, ohms: elem_ohms(self.seed, name, *ohms, *tol) });
                }
                Part::Led { name, anode, cathode, vf, if_a, max_a } => {
                    let i = net.add(Element::led(anode.0, cathode.0, *vf, *if_a));
                    idx_led.push((i, name.clone(), *max_a));
                }
                Part::Button { a, b, on_ohms, name } => {
                    if self.button_closed(name, ts) {
                        net.add(Element::Resistor { a: a.0, b: b.0, ohms: *on_ohms });
                    }
                }
                // la capacidad de una línea I2C la lleva el bus (su RC), no la red
                Part::Capacitor { a, b, .. } if self.is_i2c_net(*a) || self.is_i2c_net(*b) => {}
                Part::Capacitor { a, b, farads, esr, .. } => {
                    let x = if *esr > 0.0 {
                        let x = next_internal;
                        next_internal += 1;
                        net.add(Element::Resistor { a: a.0, b: x, ohms: *esr });
                        x
                    } else {
                        a.0
                    };
                    let g = farads / dt;
                    let k = caps.len();
                    let vc = self.cap_v.get(k).copied().unwrap_or(0.0);
                    let ir = net.add(Element::Resistor { a: x, b: b.0, ohms: 1.0 / g });
                    let i1 = net.add(Element::Current { node: x, amps: g * vc });
                    let i2 = net.add(Element::Current { node: b.0, amps: -g * vc });
                    open_caps.extend([(ir, Element::Resistor { a: x, b: b.0, ohms: 1e15 }), (i1, Element::Current { node: x, amps: 0.0 }), (i2, Element::Current { node: b.0, amps: 0.0 })]);
                    caps.push((x, b.0));
                }
                Part::RailLimit { .. } => {}
                Part::Load { net: n, steps, .. } => {
                    let amps = steps.iter().take_while(|s| s.0 <= ts).last().map_or(0.0, |s| s.1);
                    if amps > 0.0 {
                        loads.push((net.add(Element::Current { node: n.0, amps: -amps }), n.0, amps));
                    }
                }
            }
        }
        // el chip: consumo en VDD y, según esté, drivers o alta impedancia
        if running {
            // el consumo cae linealmente por debajo de 2 V (supuesto, L46): sin VDD no hay corriente
            let amps = self.core_amps(true, ts).unwrap_or_else(|| self.idd_run * (self.vdd_volts / 2.0).clamp(0.0, 1.0));
            self.last_idd = amps;
            net.add(Element::Current { node: vdd_node, amps: -amps });
        } else if let Some(amps) = self.core_amps(false, ts) {
            // retenido en reset con VDD por encima de ~1 V: consume lo que el modelo dice (IPD base y los módulos vivos), no una resistencia
            self.last_idd = amps;
            net.add(Element::Current { node: vdd_node, amps: -amps });
        } else {
            self.last_idd = 0.0;
            net.add(Element::Resistor { a: vdd_node, b: 0, ohms: self.off_ohms });
        }
        let vdd_guess = self.vdd_volts.max(0.0);
        let pin_faults = self.pin_faults.clone();
        let core_fault = self.core_fault.clone();
        let core_idx = core_fault.as_ref().map(|f| net.add(Element::Resistor { a: vdd_node, b: 0, ohms: f.ohms() }));
        let clamp = |anode: usize, cathode: usize| Element::diode_through(anode, cathode, 0.7, 1e-3, 1.0);
        struct PinElems {
            driver: Option<(usize, bool)>,
            clamp_hi: usize,
            clamp_lo: usize,
            /// Elementos de las averías del pin: (índice, hacia VDD o hacia masa).
            extra: Vec<(usize, bool)>,
            /// La resistencia con que el driver participa en la red (con la avería aplicada).
            r_driver: f64,
            /// Los nodos entre los que está el driver y el factor de avería de su resistencia (para recalcularla con una curva medida).
            ends: (usize, usize),
            r_factor: f64,
        }
        let mut elems: Vec<PinElems> = Vec::new();
        for p in &self.pins {
            let n = p.net.0;
            // la capacidad del pin a masa (Euler implícito, como los condensadores)
            if let (Some(&vc), false) = (self.pin_cap_v.get(elems.len()), self.is_i2c_net(p.net)) {
                let g = self.pin.cap_f() / dt;
                let ir = net.add(Element::Resistor { a: n, b: 0, ohms: 1.0 / g });
                let ic = net.add(Element::Current { node: n, amps: g * vc });
                open_caps.extend([(ir, Element::Resistor { a: n, b: 0, ohms: 1e15 }), (ic, Element::Current { node: n, amps: 0.0 })]);
            }
            if let (Some(sw), true) = (&self.adc_switch, hold_pin == Some(elems.len())) {
                // CHOLD detrás de RIC + RSS: Euler implícito con la tensión que traía (la del canal anterior si acaba de conmutar)
                let x = next_internal;
                next_internal += 1;
                net.add(Element::Resistor { a: n, b: x, ohms: sw.ohms(vdd_guess.max(1.8)) });
                let g = sw.chold_f() / dt;
                let vc = self.sys.analog.v_hold;
                let ir = net.add(Element::Resistor { a: x, b: 0, ohms: 1.0 / g });
                let ic = net.add(Element::Current { node: x, amps: g * vc });
                open_caps.extend([(ir, Element::Resistor { a: x, b: 0, ohms: 1e15 }), (ic, Element::Current { node: x, amps: 0.0 })]);
                hold_node = Some(x);
            }
            let skip_driver = self.is_i2c_net(p.net);
            let mut driver = None;
            // las averías de este pin (M3r): cambian los elementos de la red
            let faults: &[crate::damage::PinFault] = pin_faults.get(elems.len()).map_or(&[], |f| f.as_slice());
            let mut driver_open = false;
            let mut r_driver = 0.0;
            let mut ends = (0, 0);
            let mut r_factor = 1.0;
            let (mut hi_open, mut hi_short, mut lo_open, mut lo_short) = (false, None, false, None);
            let mut extra: Vec<(usize, bool)> = Vec::new();
            for f in faults {
                use crate::damage::PinFault as F;
                match f {
                    F::DriverOpen => driver_open = true,
                    F::DriverDegraded { factor } | F::DriverHighResistance { factor } => r_factor *= factor,
                    F::DriverShort { to_vdd, ohms } | F::Leak { to_vdd, ohms } => {
                        let (a, b) = if *to_vdd { (vdd_node, n) } else { (n, 0) };
                        extra.push((net.add(Element::Resistor { a, b, ohms: *ohms }), *to_vdd));
                    }
                    F::ClampOpen { high: true } => hi_open = true,
                    F::ClampOpen { high: false } => lo_open = true,
                    F::ClampShort { high: true, ohms } => hi_short = Some(*ohms),
                    F::ClampShort { high: false, ohms } => lo_short = Some(*ohms),
                }
            }
            if running && !skip_driver {
                match self.driven(p.port, p.bit, ts) {
                    Some(_) if driver_open => {}
                    Some(hi) => {
                        let r = self.pin.driver_ohms_at(hi, vdd_guess.max(1.8), 0.0) * r_factor;
                        r_driver = r;
                        let (a, b) = if hi { (vdd_node, n) } else { (n, 0) };
                        driver = Some((net.add(Element::Resistor { a, b, ohms: r }), hi));
                        ends = (a, b);
                    }
                    None => {
                        if self.sys.lines.weak_pullup[usize::from(p.port as u8 - b'A').min(4)][usize::from(p.bit & 7)] {
                            if let Some(r) = self.pin.pullup_ohms() {
                                net.add(Element::Resistor { a: vdd_node, b: n, ohms: r });
                            }
                        }
                    }
                }
            }
            // la entrada de un pin CMOS tiene una resistencia enorme a masa (supuesto, L46): sin ella un nodo sin nada más queda numéricamente indeterminado
            if let Some(i) = p.leak_a {
                // fuga declarada: una corriente constante hacia masa y, solo como ancla numérica, 10 GΩ (0,5 nA a 5 V)
                net.add(Element::Current { node: n, amps: -i });
                net.add(Element::Resistor { a: n, b: 0, ohms: 10.0e9 });
            } else {
                net.add(Element::Resistor { a: n, b: 0, ohms: PIN_LEAK_OHMS });
            }
            let open = |a: usize, b: usize| Element::Resistor { a, b, ohms: 1e15 };
            let clamp_hi = net.add(match (hi_open, hi_short) {
                (_, Some(ohms)) => Element::Resistor { a: n, b: vdd_node, ohms },
                (true, None) => open(n, vdd_node),
                _ => clamp(n, vdd_node),
            });
            let clamp_lo = net.add(match (lo_open, lo_short) {
                (_, Some(ohms)) => Element::Resistor { a: 0, b: n, ohms },
                (true, None) => open(0, n),
                _ => clamp(0, n),
            });
            elems.push(PinElems { driver, clamp_hi, clamp_lo, extra, r_driver, ends, r_factor });
        }
        let mut solved = net.solve_dc();
        // una carga de corriente constante que hundiría su red por debajo de 1 V pasa a ser una resistencia (se resuelve otra vez)
        if let Ok(v0) = &solved {
            let mut changed = false;
            for &(i, node, amps) in &loads {
                if node > 0 && v0[node - 1] < 1.0 {
                    net.set(i, Element::Resistor { a: node, b: 0, ohms: 1.0 / amps });
                    changed = true;
                }
            }
            if changed {
                solved = net.solve_dc();
            }
        }
        // con una curva medida el driver no es una resistencia fija: su resistencia es la secante V(I)/I de la serie a esa VDD en la corriente que resulta (punto fijo)
        if self.pin.has_curves() {
            for _ in 0..24 {
                let Ok(v0) = &solved else { break };
                let mut changed = false;
                for e in elems.iter_mut() {
                    let Some((i, hi)) = e.driver else { continue };
                    let r = self.pin.driver_ohms_at(hi, vdd_guess.max(1.8), net.current(i, v0)) * e.r_factor;
                    if (r - e.r_driver).abs() > 1e-9 * r.max(1.0) {
                        net.set(i, Element::Resistor { a: e.ends.0, b: e.ends.1, ohms: r });
                        e.r_driver = r;
                        changed = true;
                    }
                }
                if !changed {
                    break;
                }
                solved = net.solve_dc();
            }
        }
        if self.pin.has_curves() {
            // fuera de lo medido el resultado es una estimación; un transitorio corto (descarga de la capacidad del pin) no cuenta: se avisa si dura INDETERMINATE_REPORT_PS
            let mut out_of_range = Vec::new();
            let mut state = vec![false; elems.len()];
            for (k, e) in elems.iter().enumerate() {
                if let (Some((i, hi)), Ok(v0)) = (e.driver, &solved) {
                    if let Some(s) = self.pin.series(hi, vdd_guess.max(1.8)) {
                        let a = net.current(i, v0).abs();
                        if a > s.max_amps() * 1.0001 {
                            state[k] = true;
                            out_of_range.push((k, a, s.max_amps()));
                        }
                    }
                }
            }
            if self.extrap_since.len() != state.len() {
                self.extrap_since = vec![None; state.len()];
            }
            for (k, over) in state.iter().enumerate() {
                if !over {
                    self.extrap_since[k] = None;
                }
            }
            for (k, a, max) in out_of_range {
                let since = *self.extrap_since[k].get_or_insert(t);
                if t.ps() - since.ps() < INDETERMINATE_REPORT_PS {
                    continue;
                }
                let (comp, net_id) = (format!("PIC {}", self.pins[k].name), self.pins[k].net);
                self.report(t, DiagKind::CurveExtrapolated, comp, Some(net_id), format!("el driver entrega {:.1} mA y la curva medida llega a {:.1} mA: por encima la tensión es una extrapolación lineal (resultado estimado, no medido)", a * 1e3, max * 1e3));
            }
        }
        let v = match solved {
            Ok(v) => v,
            Err(e) => {
                self.report(t, DiagKind::FloatingInput, "montaje".into(), None, format!("la red no se pudo resolver: {e}"));
                vec![0.0; self.nets.len() - 1]
            }
        };
        let at = |n: usize| if n == 0 { 0.0 } else { v[n - 1] };
        let vdd_v = at(vdd_node);
        // condiciones de funcionamiento: la frecuencia que el reloj del chip tiene ahora contra la VDD que la red le da
        if running && !self.fosc_limits.is_empty() {
            let hz = 1.0e12 / (self.sys.cpu.tosc_ps.max(1) as f64);
            let origin = self.sys.clock_origin();
            let mut need = self.fosc_limits.iter().find(|l| hz <= l.0 * 1.0001).map(|l| l.1);
            // entre 4 y 8 MHz la primera fila de D001 vale solo con el HFINTOSC o un reloj externo EC
            if let (Some(v8), Some(o), true) = (self.fosc_8mhz, origin, hz > 4.0e6 * 1.0001 && hz <= 8.0e6 * 1.0001) {
                if o == "HFINTOSC" || o == "EC" {
                    need = Some(v8);
                }
            }
            if need.map_or(true, |v| vdd_v < v) {
                let cause = match need {
                    Some(v) => format!("el chip corre a {:.2} MHz ({}) con VDD = {vdd_v:.2} V y el datasheet pide al menos {v:.1} V a esa frecuencia (D001, DS40001291H p. 241)", hz / 1e6, origin.unwrap_or("origen del reloj desconocido")),
                    None => format!("el chip corre a {:.2} MHz, por encima de los 20 MHz que admite el datasheet", hz / 1e6),
                };
                self.report(t, DiagKind::OutOfRangeClock, format!("PIC {:.1} MHz", hz / 1e6), None, cause);
            }
        }
        self.volts = v.clone();
        let mut max_dv = 0.0f64;
        for (k, &(x, b)) in caps.iter().enumerate() {
            if self.cap_v.len() <= k {
                self.cap_v.resize(k + 1, 0.0);
            }
            let new = at(x) - at(b);
            max_dv = max_dv.max((new - self.cap_v[k]).abs());
            self.cap_v[k] = new;
        }
        let prev_pin_v = std::mem::replace(&mut self.pin_cap_v, self.pins.iter().map(|p| at(p.net.0)).collect());
        for (k, p) in self.pins.iter().enumerate() {
            if !self.is_i2c_net(p.net) {
                max_dv = max_dv.max((self.pin_cap_v[k] - prev_pin_v.get(k).copied().unwrap_or(0.0)).abs());
            }
        }
        if let Some(x) = hold_node {
            max_dv = max_dv.max((at(x) - self.sys.analog.v_hold).abs());
            self.sys.analog.v_hold = at(x);
        }
        // los pines de referencia externa del ADC (RA3 = VREF+, RA2 = VREF−): su tensión es la referencia, y sin nada que los ate a un nivel flotan
        for p in &self.pins {
            match p.name.as_str() {
                "RA3" => {
                    self.sys.analog.vref_plus = at(p.net.0);
                    self.sys.analog.vref_floating.0 = !self.net_has_dc_path(p.net);
                }
                "RA2" => {
                    self.sys.analog.vref_minus = at(p.net.0);
                    self.sys.analog.vref_floating.1 = !self.net_has_dc_path(p.net);
                }
                _ => {}
            }
        }
        self.vdd_volts = vdd_v;
        self.sys.feed_vdd(vdd_v);
        // los niveles que lee el chip en sus entradas
        if self.last_level.len() != self.pins.len() {
            self.last_level = vec![false; self.pins.len()];
            self.last_periph = vec![None; self.pins.len()];
            self.indet_since = vec![None; self.pins.len()];
            self.driven_ext = vec![false; self.pins.len()];
            self.floating_since = vec![None; self.pins.len()];
        }
        let pins = self.pins.clone();
        for (k, p) in pins.iter().enumerate() {
            if self.is_i2c_net(p.net) {
                continue;
            }
            let drives = running && self.driven(p.port, p.bit, ts).is_some();
            let (pi, bi) = (usize::from(p.port as u8 - b'A').min(4), usize::from(p.bit & 7));
            if drives {
                if self.driven_ext[k] {
                    self.sys.lines.drive_pin(p.port, p.bit, ts.plus_ps(1), None);
                    self.driven_ext[k] = false;
                }
                // una salida lee la tensión que tiene de verdad (cargada o enfrentada a otra, no el latch)
                let lvl = PinSpec::read(p.buffer.unwrap_or(Buffer::Ttl), vdd_v.max(0.1), at(p.net.0), self.last_level[k]).as_bool();
                self.sys.lines.sense[pi][bi] = Some(lvl);
                self.last_level[k] = lvl;
                // una salida que la carga deja entre VIL y VIH tampoco tiene lectura definida: el firmware que relee el puerto (o hace una lectura-modificación-escritura) recibe un bit
                // que el simulador no impone como verdad física
                if let Some(bf) = p.buffer {
                    let (vil, vih) = PinSpec::thresholds(bf, vdd_v.max(0.1));
                    let v = at(p.net.0);
                    if v > vil && v < vih {
                        let since = *self.indet_since[k].get_or_insert(t);
                        if t.ps() - since.ps() >= INDETERMINATE_REPORT_PS {
                            let comp = format!("PIC {}", p.name);
                            self.report(t, DiagKind::IndeterminateInput, comp, Some(p.net), format!("la salida de la red {} está a {v:.2} V, entre VIL = {vil:.2} V y VIH = {vih:.2} V del buffer {bf:?}: lo que lee el firmware al releer el pin no está definido (se conserva el nivel anterior)", self.net_name(p.net)));
                        }
                    } else {
                        self.indet_since[k] = None;
                    }
                }
                continue;
            }
            self.sys.lines.sense[pi][bi] = None;
            // ¿hay algo conectado a la red, aparte de este pin? si no, flota
            let weak = self.sys.lines.weak_pullup[usize::from(p.port as u8 - b'A').min(4)][usize::from(p.bit & 7)];
            let attached = !weak && !self.net_has_dc_path(p.net);
            let level = if attached {
                // una entrada flotante lee ruido reproducible: un bit nuevo cada 100 µs
                let mut r = Rng::stream(self.seed, 0xF10A7 ^ (k as u64) << 32 ^ (t.ps() / 100_000_000));
                r.next_bit()
            } else {
                PinSpec::read(p.buffer.unwrap_or(Buffer::Ttl), vdd_v.max(0.1), at(p.net.0), self.last_level[k]).as_bool()
            };
            if p.buffer.is_none() {
                let comp = format!("PIC {}", p.name);
                self.report(t, DiagKind::BufferUnknown, comp, Some(p.net), "el chip no trae el tipo de buffer de este pin (tabla de pines del fabricante): se lee como TTL, sin confianza".into());
            }
            if !attached {
                self.floating_since[k] = None;
                // una entrada que se queda entre VIL y VIH no tiene lectura definida (los pines con canal analógico se saltan: pueden estar a media escala a propósito)
                if let (Some(b), None) = (p.buffer, p.an) {
                    let (vil, vih) = PinSpec::thresholds(b, vdd_v.max(0.1));
                    let v = at(p.net.0);
                    if v > vil && v < vih {
                        let since = *self.indet_since[k].get_or_insert(t);
                        if t.ps() - since.ps() >= INDETERMINATE_REPORT_PS {
                            let comp = format!("PIC {}", p.name);
                            self.report(t, DiagKind::IndeterminateInput, comp, Some(p.net), format!("la red {} está a {v:.2} V, entre VIL = {vil:.2} V y VIH = {vih:.2} V del buffer {:?}: el nivel que lee el chip no está definido (¿una salida de otra tensión?)", self.net_name(p.net), b));
                        }
                    } else {
                        self.indet_since[k] = None;
                    }
                }
            }
            let since = if attached { *self.floating_since[k].get_or_insert(t) } else { t };
            // el firmware tarda unas instrucciones en configurar un pin: solo es un fallo del montaje si flota de forma sostenida
            if attached && t.ps() - since.ps() >= FLOATING_REPORT_PS {
                let comp = format!("PIC {}", p.name);
                let net_id = p.net;
                self.report(t, DiagKind::FloatingInput, comp, Some(net_id), format!("la red {} no tiene resistencia, fuente ni pull-up: el pin flota y lee ruido", self.net_name(net_id)));
            }
            // la hora del cruce: interpolada entre la tensión que el pin tenía al empezar el tramo y la que tiene al acabar, contra el umbral que cruza
            let v0 = prev_pin_v.get(k).copied().unwrap_or(0.0);
            let cross = |buf: Option<Buffer>, rising: bool| -> SimTime {
                match (attached, buf) {
                    (false, Some(bf)) => {
                        let (vil, vih) = PinSpec::thresholds(bf, vdd_v.max(0.1));
                        cross_time(a, b, v0, at(p.net.0), if rising { vih } else { vil })
                    }
                    _ => b,
                }
            };
            if !self.driven_ext[k] || level != self.last_level[k] {
                // al menos 1 ps después del comienzo del tramo: un flanco justo en su comienzo ya quedó atrás para quien vigila los flancos de (inicio, fin]
                let when = if self.driven_ext[k] { cross(p.buffer, level) } else { ts.plus_ps(1) };
                self.sys.lines.drive_pin(p.port, p.bit, when, Some(level));
                self.driven_ext[k] = true;
            }
            // las funciones de entrada de periférico con otro buffer (INT, T0CKI...) ven el nivel con sus propios umbrales
            if let Some(pb) = p.periph {
                let lvl = if attached { level } else { PinSpec::read(pb, vdd_v.max(0.1), at(p.net.0), self.last_periph[k].unwrap_or(false)).as_bool() };
                if self.last_periph[k] != Some(lvl) {
                    let when = if self.last_periph[k].is_some() { cross(Some(pb), lvl) } else { ts.plus_ps(1) };
                    self.sys.lines.drive_pin_periph(p.port, p.bit, when, Some(lvl));
                }
                self.last_periph[k] = Some(lvl);
            }
            self.last_level[k] = level;
        }
        // el bus I2C sobre la red física: lo que hay conectado a cada línea (sin los transistores del bus) es su equivalente de Thevenin
        let mut chip_sink = [0.0f64; 2];
        // lo que se disipa en el transistor de salida del chip al bajar una línea I2C: la caída de la línea al cuadrado sobre su resistencia
        let mut i2c_heat = [0.0f64; 2];
        if let Some((sda, scl)) = self.i2c {
            let vref = vdd_v.max(1.0);
            let r_nominal = self.pin.driver_ohms(false, vref.max(1.8));
            // las averías de los pines de SDA y SCL: un driver abierto no baja la línea y uno degradado la baja con más resistencia
            let mut r_line = [r_nominal; 2];
            let mut blocked = [false; 2];
            for (i, n) in [sda, scl].into_iter().enumerate() {
                if let Some(k) = self.pins.iter().position(|p| p.net == n) {
                    for f in &pin_faults[k] {
                        match f {
                            crate::damage::PinFault::DriverOpen => blocked[i] = true,
                            crate::damage::PinFault::DriverDegraded { factor } | crate::damage::PinFault::DriverHighResistance { factor } => r_line[i] *= factor,
                            _ => {}
                        }
                    }
                }
            }
            self.sys.lines.i2c.set_mcu_blocked(ts, blocked[0], blocked[1]);
            let r_mcu = r_nominal;
            let mut e = [LineElec { v_up: 0.0, r_up: None, r_low_mcu: r_mcu, r_low_dev: DEVICE_ROL_OHMS, farads: 0.0, v_ih: 0.7 * vref, v_il: 0.3 * vref }; 2];
            for (i, n) in [sda, scl].into_iter().enumerate() {
                e[i].r_low_mcu = r_line[i];
                let (voc, rth) = net.thevenin(n.0).unwrap_or((at(n.0), 1e12));
                e[i].v_up = voc;
                e[i].r_up = (rth < 1e6).then_some(rth);
                e[i].farads = self.i2c_farads[i];
            }
            self.sys.lines.i2c.set_electrical(ts, e);
            self.i2c_elec = Some(e);
            if running {
                // cada dispositivo contra sus propios umbrales y su propia exigencia de retención
                let hold_ps = self.sys.lines.i2c.data_hold().0;
                for (name, de) in self.sys.lines.i2c.device_elecs() {
                    for (i, n) in [sda, scl].into_iter().enumerate() {
                        let (mcu, dev) = self.sys.lines.i2c.pulled_by(i);
                        let line = if i == 0 { "SDA" } else { "SCL" };
                        let comp = format!("I2C {name}");
                        if mcu || dev {
                            let rl = if mcu { e[i].r_low_mcu } else { self.sys.lines.i2c.r_low_devices(i, DEVICE_ROL_OHMS) };
                            if let Some(r) = e[i].r_up {
                                let v_low = e[i].v_up * rl / (r + rl);
                                if v_low > de.v_il.value {
                                    self.report(t, DiagKind::I2cDeviceLevel, comp, Some(n), format!("{line} baja a {v_low:.2} V y {name} necesita menos de {:.2} V para leer un 0 (VIL, {:?}: {})", de.v_il.value, de.v_il.confidence, de.v_il.source));
                                }
                            }
                        } else if e[i].r_up.is_some() && e[i].v_up < de.v_ih.value {
                            self.report(t, DiagKind::I2cDeviceLevel, comp, Some(n), format!("{line} suelta queda a {:.2} V y {name} necesita más de {:.2} V para leer un 1 (VIH, {:?}: {})", e[i].v_up, de.v_ih.value, de.v_ih.confidence, de.v_ih.source));
                        }
                    }
                    if let Some(req) = de.t_hd_dat_min_s {
                        if (hold_ps as f64) * 1e-12 < req.value {
                            self.report(t, DiagKind::I2cHoldTime, format!("I2C {name}"), None, format!("el maestro mantiene SDA {:.0} ns tras bajar SCL y {name} exige {:.0} ns ({:?}: {})", hold_ps as f64 * 1e-3, req.value * 1e9, req.confidence, req.source));
                        }
                    }
                }
                for (i, n) in [sda, scl].into_iter().enumerate() {
                    let (mcu, dev) = self.sys.lines.i2c.pulled_by(i);
                    let comp = format!("bus I2C {}", if i == 0 { "SDA" } else { "SCL" });
                    let Some(r) = e[i].r_up else { continue };
                    if mcu || dev {
                        let r_dev = self.sys.lines.i2c.r_low_devices(i, DEVICE_ROL_OHMS);
                        let rl = match (mcu, dev) {
                            (true, true) => e[i].r_low_mcu * r_dev / (e[i].r_low_mcu + r_dev),
                            (true, false) => e[i].r_low_mcu,
                            _ => r_dev,
                        };
                        let (v_low, i_sink) = (e[i].v_up * rl / (r + rl), e[i].v_up / (r + rl));
                        if mcu {
                            // lo que baja el transistor del chip es la caída de la línea sobre su resistencia, no la corriente total si otro dispositivo también la baja
                            chip_sink[i] = v_low / e[i].r_low_mcu;
                            i2c_heat[i] = v_low * v_low / e[i].r_low_mcu;
                        }
                        if v_low > e[i].v_il {
                            self.report(t, DiagKind::I2cStuckHigh, comp.clone(), Some(n), format!("al bajar la línea queda a {v_low:.2} V (resistencia de subida equivalente {r:.0} Ω a {:.2} V, transistor de {rl:.0} Ω), por encima de VIL = {:.2} V: nunca lee un cero", e[i].v_up, e[i].v_il));
                        } else if v_low > I2C_VOL_MAX {
                            self.report(t, DiagKind::I2cVol, comp.clone(), Some(n), format!("VOL = {v_low:.2} V contra un máximo de {I2C_VOL_MAX} V (UM10204): la resistencia de subida ({r:.0} Ω) es demasiado fuerte"));
                        }
                        if i_sink > I2C_IOL_MAX {
                            self.report(t, DiagKind::I2cSink, comp, Some(n), format!("la línea hunde {:.1} mA contra un máximo de {:.0} mA (UM10204)", i_sink * 1e3, I2C_IOL_MAX * 1e3));
                        }
                    } else if e[i].v_up < e[i].v_ih {
                        self.report(t, DiagKind::I2cNoHigh, comp, Some(n), format!("la línea suelta queda a {:.2} V, por debajo de VIH = {:.2} V (0,7·VDD): nunca lee un uno", e[i].v_up, e[i].v_ih));
                    } else {
                        // el flanco de subida del 30 % al 70 % de la tensión final: 0,847·R·C
                        let tr = 0.847 * r * e[i].farads;
                        if tr > I2C_TR_MAX {
                            self.report(t, DiagKind::I2cSlowEdge, comp, Some(n), format!("el flanco de subida tarda {:.2} µs contra un máximo de {:.0} µs (UM10204, modo estándar): {r:.0} Ω con {:.0} pF", tr * 1e6, I2C_TR_MAX * 1e6, e[i].farads * 1e12));
                        }
                    }
                }
            }
        }
        // las entradas analógicas: el ADC ve el equivalente de Thevenin de la red de cada pin ANn (tensión y resistencia de la fuente): carga el condensador de muestreo con ella
        if running {
            for p in &self.pins {
                if let Some(ch) = p.an {
                    if self.driven(p.port, p.bit, ts).is_none() {
                        // en continua (los condensadores abiertos: su modelo transitorio no es una resistencia de la fuente)
                        let mut dc = net.clone();
                        for (i, e) in &open_caps {
                            dc.set(*i, e.clone());
                        }
                        let (voc, rth) = dc.thevenin(p.net.0).unwrap_or((at(p.net.0), 1e6));
                        self.sys.analog.set_input(ch, voc, rth);
                    }
                }
            }
        }
        // las redes de módulos que deberían estar apagadas y reciben tensión por otro camino, y los máximos absolutos de los dispositivos
        for p in &self.parts.clone() {
            match p {
                // una salida a 0 V a la que un pin del chip está empujando es una contienda, no un módulo apagado alimentado al revés
                Part::Supply { name, net: n, volts, ohms, ramp: None } if *volts < 0.2 && at(n.0) > 1.0 && (*ohms >= 1_000.0 || !self.pins.iter().any(|p| p.net == *n && running && self.driven(p.port, p.bit, ts).is_some())) => {
                    self.report(t, DiagKind::ReversePower, name.clone(), Some(*n), format!("{name} está apagada (0 V) y su red {} está a {:.2} V: le llega tensión por un diodo de protección de otro pin", self.net_name(*n), at(n.0)));
                }
                Part::RailLimit { name, net: n, rail, margin } if at(n.0) > at(rail.0) + margin => {
                    self.report(t, DiagKind::AbsMax, name.clone(), Some(*n), format!("la red {} está a {:.2} V y la alimentación del dispositivo ({}) a {:.2} V: supera VDD + {margin:.1} V (máximo absoluto)", self.net_name(*n), at(n.0), self.net_name(*rail), at(rail.0)));
                }
                _ => {}
            }
        }
        // corrientes y esfuerzo
        let mut snap = Snapshot { vdd: vdd_v, ..Snapshot::default() };
        let (mut i_out, mut i_in) = (0.0, 0.0);
        // el calor que se queda en el chip (TH04-TH06): el núcleo (IDD·VDD) y, de cada pin, la caída dentro de su driver y de sus diodos de protección; lo que sale al circuito no cuenta
        let i_core = core_idx.map_or(0.0, |i| net.current(i, &v));
        let mut heat = vdd_v.max(0.0) * (self.last_idd + i_core);
        let mut sources: Vec<(NetId, f64)> = Vec::new();
        for (k, p) in self.pins.iter().enumerate() {
            let e = &elems[k];
            let amps = match e.driver {
                Some((i, true)) => net.current(i, &v),
                Some((i, false)) => -net.current(i, &v),
                None => 0.0,
            };
            let clamp = net.current(e.clamp_hi, &v).max(net.current(e.clamp_lo, &v)).max(0.0);
            if let Some((i, _)) = e.driver {
                let ia = net.current(i, &v);
                heat += ia * ia * e.r_driver;
            }
            heat += net.current(e.clamp_hi, &v).max(0.0) * (at(p.net.0) - vdd_v).max(0.0) + net.current(e.clamp_lo, &v).max(0.0) * (-at(p.net.0)).max(0.0);
            // la corriente que sale del pin por los diodos de protección (hacia VDD o desde VSS) cuenta como corriente del pin
            // (hacia VDD = entra al pin desde fuera = corriente de pin negativa)
            let diode_in = net.current(e.clamp_hi, &v) - net.current(e.clamp_lo, &v);
            let amps = amps - diode_in;
            // las averías del pin: lo que conducen hacia VDD sale del pin y lo que conducen hacia masa entra
            let mut fault_amps = 0.0;
            for (i, to_vdd) in &e.extra {
                let ia = net.current(*i, &v);
                if *to_vdd {
                    fault_amps += ia;
                    heat += ia.abs() * (vdd_v - at(p.net.0)).abs();
                } else {
                    fault_amps -= ia;
                    heat += ia.abs() * at(p.net.0).abs();
                }
            }
            let amps = amps + fault_amps;
            // lo que carga o descarga la capacidad del propio pin no sale del pin: se queda dentro del chip (y el límite del datasheet es de corriente sostenida)
            let amps = if self.is_i2c_net(p.net) { amps } else { amps - self.pin.cap_f() / dt * (at(p.net.0) - prev_pin_v.get(k).copied().unwrap_or(0.0)) };
            if let Some((_, hi)) = e.driver {
                sources.push((p.net, if hi { vdd_v } else { 0.0 }));
            }
            // el chip que baja SDA o SCL hunde la corriente de la red de subida (cuenta en lo que sale por VSS)
            let amps = match self.i2c {
                Some((sda, scl)) if p.net == sda || p.net == scl => {
                    heat += i2c_heat[usize::from(p.net == scl)];
                    amps - chip_sink[usize::from(p.net == scl)]
                }
                _ => amps,
            };
            if amps > 0.0 {
                i_out += amps;
            } else {
                i_in -= amps;
            }
            snap.pins.push(PinSample { name: p.name.clone(), volts: at(p.net.0), amps, clamp_amps: if clamp > 1e-5 { clamp } else { 0.0 } });
        }
        // dos fuentes (pines o partes) en la misma red con tensiones distintas
        for (i, s, n) in &idx_supply {
            let _ = (i, s);
            if self.pins.iter().any(|p| p.net == *n) {
                let volts = net.current(*i, &v);
                let _ = volts;
            }
        }
        for (_, name, n) in &idx_supply {
            // una fuente de más de 1 kΩ en serie (un módulo apagado, un divisor) no es un driver que pelee con el pin
            let weak = self.parts.iter().any(|p| matches!(p, Part::Supply { name: nm, ohms, .. } if nm == name && *ohms >= 1_000.0));
            if !weak && self.pins.iter().any(|p| p.net == *n && !self.is_i2c_net(*n)) {
                let volts = self.parts.iter().find_map(|p| if let Part::Supply { name: nm, volts, ramp, .. } = p { (nm == name).then(|| ramp.as_ref().map_or(*volts, |r| crate::power::Ramp::new(r.clone()).at(t))) } else { None }).unwrap_or(0.0);
                sources.push((*n, volts));
            }
        }
        let mut nets_seen: Vec<NetId> = sources.iter().map(|s| s.0).collect();
        nets_seen.sort_by_key(|n| n.0);
        nets_seen.dedup();
        for n in nets_seen {
            let vs: Vec<f64> = sources.iter().filter(|s| s.0 == n).map(|s| s.1).collect();
            if vs.len() >= 2 && vs.iter().cloned().fold(f64::MIN, f64::max) - vs.iter().cloned().fold(f64::MAX, f64::min) > 0.5 {
                snap.contention.push(self.net_name(n));
            }
        }
        self.heat_w = heat;
        let real_dt = b.ps().saturating_sub(a.ps()) as f64 * 1e-12;
        self.advance_thermal(t, real_dt, heat);
        snap.i_vdd = self.last_idd + i_core + i_out;
        snap.i_vss = self.last_idd + i_core + i_in;
        self.last_supply_amps = (snap.i_vdd, snap.i_vss);
        for ev in self.monitor.check(t, &snap) {
            let (component, net_id) = match &ev.subject {
                Some(s) if ev.kind == StressKind::Contention => (format!("red {s}"), None),
                Some(s) => (format!("PIC {s}"), self.pins.iter().find(|p| &p.name == s).map(|p| p.net)),
                None => ("alimentación".to_string(), Some(self.vdd)),
            };
            let cause = if ev.kind == StressKind::Contention {
                "dos salidas enfrentadas en la misma red (una en alto y otra en bajo)".to_string()
            } else {
                format!("{:?}: {:.4} contra el límite {:.4} ({})", ev.kind, ev.value, ev.limit, ev.cite)
            };
            self.report(ev.at, DiagKind::Stress(ev.kind), component, net_id, cause);
        }
        self.track_exposure(t, real_dt, &snap, heat);
        for (i, name, max) in idx_led {
            let amps = net.current(i, &v);
            if amps > max {
                self.report(t, DiagKind::LedOverCurrent, name.clone(), None, format!("{name}: {:.1} mA contra un máximo de {:.1} mA (sin resistencia limitadora suficiente)", amps * 1e3, max * 1e3));
            }
        }
        max_dv
    }

    /// Anota lo que la alimentación del chip hizo (brown-out, pérdida, arranque) desde la última vez.
    fn report_supply_events(&mut self) {
        let vdd_v = self.vdd_volts;
        while self.events_seen < self.sys.supply_events.len() {
            let (et, e) = self.sys.supply_events[self.events_seen];
            self.events_seen += 1;
            let supply = self.parts.iter().find_map(|p| if let Part::Supply { name, net, .. } = p { (*net == self.vdd).then(|| name.clone()) } else { None });
            let who = supply.clone().unwrap_or_else(|| "alimentación".to_string());
            match e {
                PowerEvent::BrownOut => {
                    let key = format!("{who}@{}", self.sys.supply_events.iter().take(self.events_seen).filter(|x| x.1 == PowerEvent::BrownOut).count());
                    self.report(et, DiagKind::BrownOut, key, Some(self.vdd), format!("VDD cayó a {vdd_v:.2} V, por debajo de VBOR, mientras el chip consume {:.1} mA desde {who}", self.last_idd * 1e3));
                }
                PowerEvent::Lost => self.report(et, DiagKind::PowerLost, who.clone(), Some(self.vdd), format!("VDD cayó a {vdd_v:.2} V, por debajo de VPOR")),
                PowerEvent::Release(_) => {
                    let fed_by_pin = supply.is_none() && vdd_v > 1.0;
                    if fed_by_pin {
                        self.report(et, DiagKind::ParasiticPower, "chip".into(), Some(self.vdd), format!("el chip arrancó con VDD = {vdd_v:.2} V sin fuente en la red {}: se alimenta por los diodos de protección de un pin", self.net_name(self.vdd)));
                    }
                }
            }
        }
    }

    /// La tensión de una red al final del último paso.
    pub fn net_volts(&self, name: &str) -> Option<f64> {
        if name.eq_ignore_ascii_case("GND") {
            return Some(0.0);
        }
        let i = self.nets.iter().position(|n| n == name)?;
        self.volts.get(i - 1).copied()
    }

    fn button_closed(&self, name: &str, now: SimTime) -> bool {
        match self.bounces.iter().find(|b| b.0 == name) {
            // el rebote alterna el contacto en cada hora de la lista; tras la última queda en su estado final
            Some((_, from, times)) => {
                let flips = times.iter().filter(|&&t| t <= now).count();
                *from ^ (flips % 2 == 1)
            }
            None => self.pressed.contains(name),
        }
    }

    /// ¿Hay algo en la red (resistencia, fuente, LED, pulsador cerrado) que la ate a un nivel?
    fn net_has_dc_path(&self, n: NetId) -> bool {
        self.parts.iter().any(|p| match p {
            Part::Supply { net, .. } => *net == n,
            Part::Resistor { a, b, .. } => *a == n || *b == n,
            Part::Led { anode, cathode, .. } => *anode == n || *cathode == n,
            Part::Button { a, b, name, .. } => (*a == n || *b == n) && self.button_closed(name, self.sys.cpu.time),
            Part::Capacitor { .. } | Part::Load { .. } | Part::RailLimit { .. } => false,
        })
    }

    /// Aprieta o suelta un pulsador con rebote: el contacto alterna `flips` veces (impar: acaba en el estado nuevo) en `span_us` microsegundos desde ahora, en horas que salen de la
    /// semilla del montaje.
    pub fn press_bouncing(&mut self, name: &str, down: bool, flips: usize, span_us: u64) {
        let from = self.button_closed(name, self.sys.cpu.time);
        let flips = if (from != down) == (flips % 2 == 1) { flips } else { flips + 1 };
        let mut rng = Rng::stream(self.seed, 0xB0C ^ (self.sys.cpu.time.ps() / 1000));
        let now = self.sys.cpu.time;
        let mut times: Vec<SimTime> = (0..flips).map(|_| now.plus_ps((rng.next_f64() * span_us as f64 * 1e6) as u64)).collect();
        times.sort();
        self.bounces.retain(|b| b.0 != name);
        // el estado fijo previo vale hasta que termina el rebote; después se retira la lista y manda `pressed`
        if down {
            self.pressed.insert(name.to_string());
        } else {
            self.pressed.remove(name);
        }
        self.bounces.push((name.to_string(), from, times));
    }

    /// La capacidad que cada pin de entrada pone en su red (F): la del datasheet con la variación de este chip.
    pub fn pin_cap_f(&self) -> f64 {
        self.pin.cap_f()
    }

    /// La resistencia del driver de un pin de este chip con la salida en alto (o en bajo) a esa VDD.
    pub fn pin_driver_ohms(&self, high: bool, vdd: f64) -> f64 {
        self.pin.driver_ohms(high, vdd)
    }

    /// Aprieta o suelta un pulsador por su nombre.
    pub fn press(&mut self, name: &str, down: bool) {
        self.bounces.retain(|b| b.0 != name);
        if down {
            self.pressed.insert(name.to_string());
        } else {
            self.pressed.remove(name);
        }
    }

    /// Avanza hasta la hora `t_ps` del reloj del chip.
    pub fn run_until(&mut self, t_ps: u64) {
        while self.sys.cpu.time.ps() < t_ps {
            self.step();
        }
    }
}
