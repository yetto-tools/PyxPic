//! Las líneas digitales que el chip maneja o recibe, como **formas de onda** (listas de flancos con su hora), no como bytes.
//!
//! Es provisional, como [`crate::analog`]: cuando llegue la red de pines (M3) esto pasa a ser el nivel de cada nodo. Mientras tanto el EUSART escribe aquí lo que saca por TX y lee
//! de aquí lo que llega por RX, y un decodificador puede mirar la señal exactamente como la vería un osciloscopio.

use std::sync::{Arc, Mutex};

use crate::time::SimTime;

/// Un pin de entrada del SPI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpiPin {
    Sdi = 0,
    Sck = 1,
    Ss = 2,
}

/// Qué tira a masa cada participante del bus I2C (colector abierto: nadie lo sube, la resistencia de pull-up lo hace).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drive {
    pub sda_low: bool,
    pub scl_low: bool,
}

/// Un dispositivo I2C externo que reacciona al bus (una EEPROM 24LCxx, un expansor...). Se le avisa de cada cambio de nivel y devuelve lo que tira a masa a partir de ese instante.
pub trait I2cDevice {
    fn on_bus(&mut self, t: SimTime, sda: bool, scl: bool) -> Drive;
}

/// Un pin del bus I2C.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum I2cPin {
    Sda = 0,
    Scl = 1,
}

type Device = Arc<Mutex<dyn I2cDevice + Send>>;

/// De dónde sale un parámetro eléctrico y cuánto hay que fiarse de él.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Confidence {
    /// Lo da el fabricante (datasheet o tabla de pines).
    Documented,
    /// Medido en banco con un instrumento.
    Measured,
    /// Una aproximación del simulador: el valor sirve para calcular, no es un dato.
    Estimated,
    /// No se sabe: el valor es un relleno y las conclusiones que dependan de él no valen.
    Unknown,
}

/// Un parámetro con su procedencia.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Param {
    pub value: f64,
    pub confidence: Confidence,
    /// Documento, tabla o medida de donde sale (o por qué se estima).
    pub source: &'static str,
}

impl Param {
    pub fn documented(value: f64, source: &'static str) -> Param {
        Param { value, confidence: Confidence::Documented, source }
    }
    pub fn measured(value: f64, source: &'static str) -> Param {
        Param { value, confidence: Confidence::Measured, source }
    }
    pub fn estimated(value: f64, source: &'static str) -> Param {
        Param { value, confidence: Confidence::Estimated, source }
    }
    pub fn unknown(value: f64) -> Param {
        Param { value, confidence: Confidence::Unknown, source: "sin dato" }
    }
}

/// Los parámetros eléctricos de un dispositivo I2C: cada uno con su procedencia. Un dispositivo sin ellos usa los del chip y la resistencia supuesta de la laguna L48.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DevElec {
    /// Resistencia de su transistor de salida en nivel bajo (Ω).
    pub r_ol: Param,
    /// Umbrales absolutos de su entrada (V): lo que ve como 1 por encima de `v_ih` y como 0 por debajo de `v_il`.
    pub v_ih: Param,
    pub v_il: Param,
    /// Retención de datos mínima que exige tras bajar SCL (s), si la declara.
    pub t_hd_dat_min_s: Option<Param>,
}

/// El bus I2C como cableado-AND: SDA y SCL valen 1 solo si nadie los tira a masa (el chip, un guion externo o un dispositivo reactivo).
#[derive(Clone)]
pub struct I2cBus {
    mcu: Drive,
    /// Lo que el MSSP pide y las líneas cuyo transistor del chip no puede conducir (una avería): `mcu` es lo pedido sin lo bloqueado.
    mcu_asked: Drive,
    mcu_blocked: [bool; 2],
    ext_now: Drive,
    ext: [Vec<(SimTime, bool)>; 2],
    devs: Vec<(Device, Drive)>,
    /// Los parámetros eléctricos de cada dispositivo (en el orden de `devs`), su nombre, el nivel que ve cada uno con sus propios umbrales y su próximo cruce.
    dev_elec: Vec<Option<DevElec>>,
    dev_name: Vec<String>,
    dev_seen: Vec<[bool; 2]>,
    dev_cross: Vec<[Option<SimTime>; 2]>,
    /// Retención de SDA tras la bajada de SCL (ps) y su procedencia: un supuesto del simulador, no medido en el MSSP real (laguna L48).
    data_hold: (u64, Confidence),
    /// Historial de niveles de cada línea tras cada cambio: (hora, nivel). Antes del primero valen 1.
    pub sda_hist: Vec<(SimTime, bool)>,
    pub scl_hist: Vec<(SimTime, bool)>,
    /// Las resistencias de subida. **Por omisión no hay ninguna** (un montaje sin declarar nada no recibe pull-ups implícitos): el modo ideal hay que pedirlo con
    /// [`I2cBus::set_ideal_pullups`].
    pullup: Pullups,
    /// ¿Alguien declaró las resistencias de subida (reales o ideales)?
    declared: bool,
    /// La hora en que cada línea (SDA, SCL) cruza el umbral de su nivel lógico (de subida o de bajada) si nadie cambia lo que la maneja.
    cross_at: [Option<SimTime>; 2],
    /// La tensión analítica de cada línea: parte de `v0` a la hora `t0` con el estado de manejo `low` y va hacia el régimen de ese estado con su constante RC.
    vstate: [VState; 2],
    /// ¿Ya llegó el primer circuito físico (`set_electrical`)? Hasta entonces la tensión de las líneas está normalizada.
    phys_init: bool,
}

#[derive(Clone, Copy, Debug)]
struct VState {
    v0: f64,
    t0: SimTime,
    low: bool,
}

impl Default for VState {
    fn default() -> Self {
        VState { v0: 0.0, t0: SimTime::ZERO, low: false }
    }
}

/// El tiempo que SDA espera tras el flanco de bajada de SCL cuando el mismo maestro cambia las dos (100 ns).
const DATA_HOLD_PS: u64 = 100_000;

/// El circuito físico de una línea del bus I2C tal como lo ve el bus: el equivalente de Thevenin de todo lo que hay conectado (resistencias de subida a una o varias tensiones,
/// módulos, cortocircuitos, diodos de protección), la resistencia de los transistores que la bajan y su capacidad. Lo calcula el constructor de circuitos en cada paso.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineElec {
    /// La tensión en vacío (nadie baja la línea).
    pub v_up: f64,
    /// La resistencia de Thevenin hacia esa tensión; `None` = ninguna (la línea flota y conserva su tensión).
    pub r_up: Option<f64>,
    /// La resistencia del transistor de salida en nivel bajo del chip y de los dispositivos (en paralelo si bajan los dos).
    pub r_low_mcu: f64,
    pub r_low_dev: f64,
    /// Capacidad total de la línea (F).
    pub farads: f64,
    /// Umbrales absolutos del receptor del chip (V): sube a 1 por encima de `v_ih` y baja a 0 por debajo de `v_il`.
    pub v_ih: f64,
    pub v_il: f64,
}

impl LineElec {
    /// El modelo normalizado de las resistencias de subida a VDD = 1 (transistores ideales, umbrales 0,7 y 0,3).
    fn from_pullup(p: &I2cPullups, line: usize) -> LineElec {
        LineElec { v_up: 1.0, r_up: p.ohms[line], r_low_mcu: 0.0, r_low_dev: 0.0, farads: p.farads[line], v_ih: p.vih_frac, v_il: 0.3 }
    }

    /// El régimen al que va la línea y su constante de tiempo: (tensión, segundos); `hold` es la tensión actual si la línea flota.
    fn target(&self, low: bool, r_low: f64, hold: f64) -> (f64, f64) {
        match (low, self.r_up) {
            (true, Some(r)) if r_low <= 0.0 => (0.0, 0.0 * r),
            (true, Some(r)) => (self.v_up * r_low / (r + r_low), r * r_low / (r + r_low) * self.farads),
            (true, None) => (0.0, r_low * self.farads),
            (false, Some(r)) => (self.v_up, r * self.farads),
            (false, None) => (hold, f64::INFINITY),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pullups {
    /// La línea suelta vuelve a 1 al instante, sin resistencia ni capacidad: solo para pruebas que lo piden de forma explícita.
    Ideal,
    Real([LineElec; 2]),
}

/// Las resistencias de subida y la capacidad de cada línea del bus I2C (la del pin, la del cable y la de los dispositivos).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct I2cPullups {
    /// Resistencia a VDD de SDA y de SCL; `None` = sin pull-up en esa línea (suelta, se queda donde estaba).
    pub ohms: [Option<f64>; 2],
    /// Capacidad total de SDA y de SCL (F).
    pub farads: [f64; 2],
    /// La fracción de VDD a partir de la que el chip ve un 1 (0,7 en I2C).
    pub vih_frac: f64,
}

impl I2cPullups {
    /// La misma resistencia y capacidad en SDA y en SCL.
    pub fn both(ohms: f64, farads: f64) -> I2cPullups {
        I2cPullups { ohms: [Some(ohms); 2], farads: [farads; 2], vih_frac: 0.7 }
    }
}

impl Default for I2cBus {
    fn default() -> Self {
        I2cBus { mcu: Drive::default(), mcu_asked: Drive::default(), mcu_blocked: [false; 2], ext_now: Drive::default(), ext: [Vec::new(), Vec::new()], devs: Vec::new(), dev_elec: Vec::new(), dev_name: Vec::new(), dev_seen: Vec::new(), dev_cross: Vec::new(), data_hold: (DATA_HOLD_PS, Confidence::Estimated), sda_hist: Vec::new(), scl_hist: Vec::new(), pullup: Pullups::Real([LineElec::from_pullup(&I2cPullups { ohms: [None, None], farads: [0.0, 0.0], vih_frac: 0.7 }, 0); 2]), declared: false, cross_at: [None, None], vstate: [VState::default(); 2], phys_init: false }
    }
}

impl std::fmt::Debug for I2cBus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("I2cBus").field("sda", &self.sda()).field("scl", &self.scl()).field("devices", &self.devs.len()).finish()
    }
}

impl I2cBus {
    /// El nivel de una línea antes de que nadie la toque: alta si tiene resistencia de subida (o el modo ideal), baja si no la tiene (una entrada flotante no está
    /// definida en el chip real; el modelo la toma en 0 y avisa, laguna L44).
    fn idle(&self, line: usize) -> bool {
        match self.pullup {
            Pullups::Ideal => true,
            Pullups::Real(e) => e[line].r_up.is_some() && e[line].v_up >= e[line].v_ih,
        }
    }

    pub fn sda(&self) -> bool {
        self.sda_hist.last().map_or_else(|| self.idle(0), |e| e.1)
    }

    pub fn scl(&self) -> bool {
        self.scl_hist.last().map_or_else(|| self.idle(1), |e| e.1)
    }

    /// ¿Se declararon las resistencias de subida del bus (con `set_pullups` o `set_ideal_pullups`)?
    pub fn pullups_declared(&self) -> bool {
        self.declared
    }

    /// El nivel de SDA a la hora `t`.
    pub fn sda_at(&self, t: SimTime) -> bool {
        level_at(&self.sda_hist, t, self.idle(0))
    }

    pub fn scl_at(&self, t: SimTime) -> bool {
        level_at(&self.scl_hist, t, self.idle(1))
    }

    /// Lo que un dispositivo de prueba o un maestro externo manda: `(hora, true = tira de la línea a masa)`, en orden de hora.
    pub fn drive_ext(&mut self, pin: I2cPin, edges: impl IntoIterator<Item = (SimTime, bool)>) {
        self.ext[pin as usize].extend(edges);
    }

    /// Sustituye el guion externo de una línea (lo usa `Lines::drive_pin` para SDA y SCL).
    pub fn set_ext(&mut self, pin: I2cPin, edges: Vec<(SimTime, bool)>) {
        self.ext[pin as usize] = edges;
    }

    pub fn add_device(&mut self, d: impl I2cDevice + Send + 'static) {
        self.add_device_with("", d, None);
    }

    /// Añade un dispositivo con nombre y, si se conocen, sus propios parámetros eléctricos (resistencia de salida y umbrales de entrada).
    pub fn add_device_with(&mut self, name: &str, d: impl I2cDevice + Send + 'static, elec: Option<DevElec>) {
        self.devs.push((Arc::new(Mutex::new(d)), Drive::default()));
        self.dev_elec.push(elec);
        self.dev_name.push(name.to_string());
        self.dev_seen.push([true, true]);
        self.dev_cross.push([None, None]);
    }

    /// Los dispositivos que declararon sus parámetros: (nombre, parámetros).
    pub fn device_elecs(&self) -> Vec<(String, DevElec)> {
        self.dev_elec.iter().zip(&self.dev_name).filter_map(|(e, n)| e.map(|e| (n.clone(), e))).collect()
    }

    /// La retención de datos de SDA tras SCL (ps), con su procedencia. Por omisión 100 ns estimados.
    pub fn set_data_hold(&mut self, ps: u64, confidence: Confidence) {
        self.data_hold = (ps, confidence);
    }

    pub fn data_hold(&self) -> (u64, Confidence) {
        self.data_hold
    }

    /// La hora del primer flanco de un guion externo en `(after, upto]`.
    pub fn next_ext_edge(&self, after: SimTime, upto: SimTime) -> Option<SimTime> {
        self.ext
            .iter()
            .filter_map(|e| {
                let i = e.partition_point(|x| x.0 <= after);
                e.get(i).map(|x| x.0).filter(|&t| t <= upto)
            })
            .min()
    }

    fn script_low(&self, pin: usize, t: SimTime) -> bool {
        match self.ext[pin].partition_point(|x| x.0 <= t) {
            0 => false,
            n => self.ext[pin][n - 1].1,
        }
    }

    /// Los guiones externos valen lo que toca a la hora `t`.
    pub fn apply_ext(&mut self, t: SimTime) -> Option<(bool, bool)> {
        self.ext_now = Drive { sda_low: self.script_low(0, t), scl_low: self.script_low(1, t) };
        self.recompute(t)
    }

    /// El chip pasa a tirar de SDA/SCL (o a soltarlas) a la hora `t`. Devuelve los niveles nuevos si algo cambió.
    pub fn set_mcu(&mut self, t: SimTime, sda_low: bool, scl_low: bool) -> Option<(bool, bool)> {
        self.mcu_asked = Drive { sda_low, scl_low };
        self.mcu = Drive { sda_low: sda_low && !self.mcu_blocked[0], scl_low: scl_low && !self.mcu_blocked[1] };
        self.recompute(t)
    }

    /// El transistor de salida del chip no puede bajar SDA y/o SCL (avería, M3r): lo que pide el MSSP no llega a la línea.
    pub fn set_mcu_blocked(&mut self, t: SimTime, sda: bool, scl: bool) -> Option<(bool, bool)> {
        if self.mcu_blocked == [sda, scl] {
            return None;
        }
        self.mcu_blocked = [sda, scl];
        self.mcu = Drive { sda_low: self.mcu_asked.sda_low && !sda, scl_low: self.mcu_asked.scl_low && !scl };
        self.recompute(t)
    }

    /// Pone (o quita) el modelo eléctrico de las resistencias de subida. Sin él la línea suelta vuelve a 1 al instante.
    pub fn set_pullups(&mut self, p: I2cPullups) {
        let e = [LineElec::from_pullup(&p, 0), LineElec::from_pullup(&p, 1)];
        self.pullup = Pullups::Real(e);
        self.declared = true;
        self.cross_at = [None, None];
        self.vstate = [0, 1].map(|i| VState { v0: if e[i].r_up.is_some() { e[i].v_up } else { 0.0 }, t0: SimTime::ZERO, low: false });
    }

    /// El constructor de circuitos pone en cada paso lo que la red física dice de cada línea. La tensión de las líneas se conserva (la capacidad la carga) y los cruces de umbral
    /// se recalculan con el circuito nuevo; un cruce que ya toca cae un picosegundo después de `t` para que el MSSP lo vea en el paso siguiente.
    pub fn set_electrical(&mut self, t: SimTime, e: [LineElec; 2]) {
        let first = !self.phys_init;
        self.phys_init = true;
        for i in 0..2 {
            let v = if first { if e[i].r_up.is_some() { e[i].v_up } else { 0.0 } } else { self.v_at(i, t) };
            self.vstate[i] = VState { v0: v, t0: t, low: self.vstate[i].low };
        }
        self.pullup = Pullups::Real(e);
        self.declared = true;
        for i in 0..2 {
            self.cross_at[i] = self.cross_time(i).map(|c| c.max(t.plus_ps(1)));
        }
        for k in 0..self.devs.len() {
            if let Some(de) = self.dev_elec[k] {
                for i in 0..2 {
                    self.dev_cross[k][i] = self.cross_thr(i, self.dev_seen[k][i], de.v_ih.value, de.v_il.value, false).map(|c| c.max(t.plus_ps(1)));
                }
            }
        }
    }

    /// Resistencias de subida **ideales** (la línea suelta sube al instante): solo para pruebas que no estudian el bus eléctrico. Un circuito real nunca debe usarlo.
    pub fn set_ideal_pullups(&mut self) {
        self.pullup = Pullups::Ideal;
        self.declared = true;
        self.cross_at = [None, None];
    }

    /// ¿Tira el chip de la línea (0 = SDA, 1 = SCL)? ¿Tira algún dispositivo o guion externo?
    pub fn pulled_by(&self, line: usize) -> (bool, bool) {
        if line == 0 {
            (self.mcu.sda_low, self.ext_now.sda_low || self.devs.iter().any(|d| d.1.sda_low))
        } else {
            (self.mcu.scl_low, self.ext_now.scl_low || self.devs.iter().any(|d| d.1.scl_low))
        }
    }

    /// La resistencia con que bajan la línea los dispositivos (y el guion externo) que la están tirando: en paralelo, cada uno con la suya si la declaró.
    pub fn r_low_devices(&self, line: usize, default: f64) -> f64 {
        let mut g = 0.0;
        let mut any = false;
        for (k, (_, d)) in self.devs.iter().enumerate() {
            if if line == 0 { d.sda_low } else { d.scl_low } {
                any = true;
                let r = self.dev_elec[k].map_or(default, |x| x.r_ol.value);
                if r <= 0.0 {
                    return 0.0;
                }
                g += 1.0 / r;
            }
        }
        if if line == 0 { self.ext_now.sda_low } else { self.ext_now.scl_low } {
            any = true;
            if default <= 0.0 {
                return 0.0;
            }
            g += 1.0 / default;
        }
        if any {
            1.0 / g
        } else {
            default
        }
    }

    fn r_low(&self, e: &LineElec, line: usize) -> f64 {
        let dev = self.r_low_devices(line, e.r_low_dev);
        match self.pulled_by(line) {
            (true, true) => e.r_low_mcu * dev / (e.r_low_mcu + dev).max(1e-12),
            (true, false) => e.r_low_mcu,
            _ => dev,
        }
    }

    /// La tensión de la línea a la hora `t` (solo con el modelo físico; con pull-ups ideales vale 0 o 1).
    pub fn v_at(&self, line: usize, t: SimTime) -> f64 {
        let Pullups::Real(e) = &self.pullup else { return if [self.sda(), self.scl()][line] { 1.0 } else { 0.0 } };
        let st = self.vstate[line];
        let rl = self.r_low(&e[line], line);
        let (tgt, tau) = e[line].target(st.low, rl, st.v0);
        let dt = t.ps().saturating_sub(st.t0.ps()) as f64 * 1e-12;
        if tau <= 0.0 {
            tgt
        } else if tau.is_infinite() {
            st.v0
        } else {
            tgt + (st.v0 - tgt) * (-dt / tau).exp()
        }
    }

    /// La hora del cruce de umbral que cambiará el nivel lógico de la línea si nadie cambia lo que la maneja (`None` = nunca).
    fn cross_time(&self, line: usize) -> Option<SimTime> {
        let Pullups::Real(e) = &self.pullup else { return None };
        self.cross_thr(line, [self.sda(), self.scl()][line], e[line].v_ih, e[line].v_il, true)
    }

    /// El cruce de umbral de una línea vista desde un receptor con umbrales `v_ih`/`v_il` que ahora ve `high`; `chip` aplica la retención de datos del maestro.
    fn cross_thr(&self, line: usize, high: bool, v_ih: f64, v_il: f64, chip: bool) -> Option<SimTime> {
        let Pullups::Real(e) = &self.pullup else { return None };
        let e = &e[line];
        let st = self.vstate[line];
        let rl = self.r_low(e, line);
        let (tgt, tau) = e.target(st.low, rl, st.v0);
        let (thr, ok) = if high { (v_il, tgt < v_il) } else { (v_ih, tgt > v_ih) };
        if !ok {
            return None;
        }
        let there = if high { st.v0 <= thr } else { st.v0 >= thr };
        if there || tau <= 0.0 {
            return Some(st.t0);
        }
        let dt = -tau * ((thr - tgt) / (st.v0 - tgt)).ln();
        let mut at = st.t0.plus_ps((dt * 1e12).round().max(0.0) as u64);
        // un maestro cambia SDA con SCL ya baja (tiempo de retención de datos): con transistores reales los dos flancos de un mismo instante tardan distinto, y SDA no debe
        // adelantarse a SCL (un dispositivo lo vería como un Start o un Stop)
        if chip && line == 0 && e.r_low_mcu > 0.0 && self.scl() && self.pulled_by(1) != (false, false) {
            if let Some(sc) = self.cross_time(1) {
                at = at.max(sc.plus_ps(self.data_hold.0));
            }
        }
        Some(at)
    }

    /// La hora del próximo cruce de umbral en `(after, upto]`.
    pub fn next_rise(&self, after: SimTime, upto: SimTime) -> Option<SimTime> {
        self.cross_at.iter().chain(self.dev_cross.iter().flatten()).flatten().copied().filter(|&t| t > after && t <= upto).min()
    }

    /// Aplica los cruces de umbral que ya ocurrieron a la hora `t`. Devuelve los niveles nuevos si algo cambió.
    pub fn settle(&mut self, t: SimTime) -> Option<(bool, bool)> {
        self.recompute(t)
    }

    fn level_now(&mut self, t: SimTime) -> (bool, bool) {
        let sda_low = self.mcu.sda_low || self.ext_now.sda_low || self.devs.iter().any(|d| d.1.sda_low);
        let scl_low = self.mcu.scl_low || self.ext_now.scl_low || self.devs.iter().any(|d| d.1.scl_low);
        if matches!(self.pullup, Pullups::Ideal) {
            return (!sda_low, !scl_low);
        }
        let mut out = [self.sda(), self.scl()];
        for (i, low) in [sda_low, scl_low].into_iter().enumerate() {
            if low != self.vstate[i].low {
                let v = self.v_at(i, t);
                self.vstate[i] = VState { v0: v, t0: t, low };
            }
            match self.cross_time(i) {
                Some(c) if c <= t => {
                    out[i] = !out[i];
                    self.cross_at[i] = None;
                }
                other => self.cross_at[i] = other,
            }
        }
        (out[0], out[1])
    }

    fn recompute(&mut self, t: SimTime) -> Option<(bool, bool)> {
        let before = (self.sda(), self.scl());
        for _ in 0..4 {
            self.recompute_chip(t);
            if !self.dev_pass(t) {
                break;
            }
        }
        let now = (self.sda(), self.scl());
        (now != before).then_some(now)
    }

    /// Los dispositivos con umbrales propios ven la línea cuando cruza **sus** umbrales, no los del chip. Devuelve si alguno cambió lo que maneja.
    fn dev_pass(&mut self, t: SimTime) -> bool {
        if !matches!(self.pullup, Pullups::Real(_)) {
            return false;
        }
        let mut changed = false;
        for k in 0..self.devs.len() {
            let Some(de) = self.dev_elec[k] else { continue };
            let mut flipped = false;
            for i in 0..2 {
                match self.cross_thr(i, self.dev_seen[k][i], de.v_ih.value, de.v_il.value, false) {
                    Some(c) if c <= t => {
                        self.dev_seen[k][i] = !self.dev_seen[k][i];
                        self.dev_cross[k][i] = None;
                        flipped = true;
                    }
                    other => self.dev_cross[k][i] = other,
                }
            }
            if flipped {
                let seen = self.dev_seen[k];
                let (d, last) = &mut self.devs[k];
                let drive = d.lock().expect("dispositivo I2C").on_bus(t, seen[0], seen[1]);
                if drive != *last {
                    *last = drive;
                    changed = true;
                }
            }
        }
        changed
    }

    fn recompute_chip(&mut self, t: SimTime) {
        let mut cur = self.level_now(t);
        // si el nivel cambió, los dispositivos reaccionan (y su reacción puede volver a cambiarlo)
        for _ in 0..4 {
            if cur == (self.sda(), self.scl()) {
                break;
            }
            let mut changed = false;
            for (k, (d, last)) in self.devs.iter_mut().enumerate() {
                if self.dev_elec[k].is_some() {
                    continue; // este dispositivo ve la línea con sus propios umbrales (`dev_pass`)
                }
                let drive = d.lock().expect("dispositivo I2C").on_bus(t, cur.0, cur.1);
                if drive != *last {
                    *last = drive;
                    changed = true;
                }
            }
            let next = self.level_now(t);
            // se anota el nivel con que los dispositivos fueron avisados para no avisarles dos veces del mismo
            if cur.0 != self.sda() {
                self.sda_hist.push((t, cur.0));
            }
            if cur.1 != self.scl() {
                self.scl_hist.push((t, cur.1));
            }
            if !changed {
                break;
            }
            cur = next;
        }
        if cur.0 != self.sda() {
            self.sda_hist.push((t, cur.0));
        }
        if cur.1 != self.scl() {
            self.scl_hist.push((t, cur.1));
        }
    }
}

#[derive(Default, Debug, Clone)]
pub struct Lines {
    /// Flancos de la línea TX del EUSART: (hora, nivel nuevo). Antes del primer flanco la línea está en reposo (1).
    pub tx_edges: Vec<(SimTime, bool)>,
    /// Cada carácter que el EUSART empezó a enviar: (byte, noveno bit, hora en que empieza el bit de inicio).
    pub tx_log: Vec<(u8, bool, SimTime)>,
    /// Flancos de la salida de cada módulo CCP (0 = CCP1/P1A, 1 = CCP2) cuando su pin es salida: (hora, nivel nuevo). Antes del primer flanco el pin está en 0.
    pub ccp_out: [Vec<(SimTime, bool)>; 2],
    /// Cada inicio de periodo de PWM: (módulo, hora, ciclo de trabajo de 10 bits que quedó enganchado).
    pub pwm_log: Vec<(u8, SimTime, u16)>,
    /// Salidas de los comparadores en sus pines (C1OUT, C2OUT) cuando `CxOE` y TRIS lo permiten: (hora, nivel nuevo).
    pub cmp_out: [Vec<(SimTime, bool)>; 2],
    /// Tensión de las referencias internas que ve el ADC (canales 14 y 15): CVREF y la referencia fija.
    pub cvref_v: f64,
    pub fvr_v: f64,
    /// Lo que el MSSP en modo SPI saca por SCK y SDO (cuando sus TRIS lo permiten): (hora, nivel nuevo).
    pub spi_sck_out: Vec<(SimTime, bool)>,
    pub spi_sdo_out: Vec<(SimTime, bool)>,
    /// SDO flotante (esclavo con SS en alto): (hora, `true` = flotante).
    pub spi_sdo_z: Vec<(SimTime, bool)>,
    spi_in: [Vec<(SimTime, bool)>; 3],
    /// Lo que el exterior pone en cada pin de puerto (índice `puerto · 8 + bit`): (hora, `Some(nivel)` lo impulsa, `None` lo suelta).
    pin_in: Vec<Vec<(SimTime, Option<bool>)>>,
    /// Lo mismo para las **entradas de periférico** cuando su buffer no es el del pin como E/S (RB0 es TTL como puerto y Schmitt como INT; RA4 igual con T0CKI): el circuito publica aquí
    /// el nivel con el umbral del buffer de la función. Un pin sin guion aquí usa el de `pin_in` para todo.
    pin_in_periph: Vec<Vec<(SimTime, Option<bool>)>>,
    /// Sube cada vez que cambian los guiones de `pin_in` (los periféricos lo comparan para refrescar su copia).
    pub pin_ver: u64,
    /// Lo que el chip impulsa en cada pin de puerto (`Some` = lo saca, `None` = alta impedancia), con su historial.
    pub pin_out: Vec<Vec<(SimTime, Option<bool>)>>,
    /// El nivel resuelto de cada pin al terminar el último ciclo (lo que lee el programa, sin contar ANSEL): el chip, el exterior o el pull-up.
    pub pin_now: [[bool; 8]; 5],
    /// Los pines con su pull-up débil interno habilitado ahora (`RBPU`/`WPUB`/`GPPU`): el constructor de circuitos lo lleva a la red como una resistencia a VDD.
    pub weak_pullup: [[bool; 8]; 5],
    /// Las entradas de los periféricos las produce un circuito en marcha (el futuro de la señal aún no existe): los receptores esperan a que pase el carácter entero antes de decodificarlo, en lugar de
    /// leer por adelantado la forma de onda que un guion de prueba les da completa.
    pub live_inputs: bool,
    /// La tensión física de un pin que el chip maneja como salida de puerto, vista como nivel lógico: si el circuito la publica (`Some`), `PORTx` la lee en lugar del latch (una salida
    /// sobrecargada o enfrentada a otra lee lo que la red le deja, y `BSF` copia ese valor al latch). `None` = el latch, como antes.
    pub sense: [[Option<bool>; 8]; 5],
    /// Los pines que un periférico maneja ahora (TX, CCP, SCK, SDO, CxOUT...): `Some(nivel)` manda sobre el latch y el TRIS; `None` = lo maneja el puerto.
    pub owner: [[Option<bool>; 8]; 5],
    /// Pines que un periférico deja en alta impedancia aunque su TRIS sea salida (el apagado automático del PWM con estado de alta impedancia).
    pub hiz: [[bool; 8]; 5],
    /// El nivel real que un bus tiene en un pin (SDA/SCL del I2C): manda sobre el latch, el TRIS y el exterior mientras el módulo lo publique.
    pub bus_level: [[Option<bool>; 8]; 5],
    /// Función → pin del chip (`"TX"` → RC6), de `pins.json`: así cada periférico encuentra su pin sin saber de qué chip es.
    fn_pin: Vec<(String, (char, u8))>,
    /// El bus I2C (RC3/SCL y RC4/SDA con el MSSP en modo I2C).
    pub i2c: I2cBus,
    ccp_in: [Vec<(SimTime, bool)>; 2],
    rx_edges: Vec<(SimTime, bool)>,
}

/// Índice de un pin de puerto: `puerto · 8 + bit`.
pub fn pin_index(port: char, bit: u8) -> usize {
    usize::from((port.to_ascii_uppercase() as u8 - b'A').min(4)) * 8 + usize::from(bit & 7)
}

/// La letra con que el motor numera un puerto: `A`.. para PORTA.., y el GPIO del baseline (PIC10F2xx) es el puerto `A`.
pub fn port_letter(name: &str) -> Option<char> {
    if name == "GP" {
        Some('A')
    } else {
        name.chars().next()
    }
}

/// El nivel de un guion de pin a la hora `t`; suelto o antes del primer flanco vale `idle`.
fn wave_level(w: &[(SimTime, Option<bool>)], t: SimTime, idle: bool) -> bool {
    match w.partition_point(|e| e.0 <= t) {
        0 => idle,
        n => w[n - 1].1.unwrap_or(idle),
    }
}

fn level_at(edges: &[(SimTime, bool)], t: SimTime, idle: bool) -> bool {
    // el último flanco con hora <= t; sin ninguno, el nivel de reposo de la línea
    match edges.partition_point(|e| e.0 <= t) {
        0 => idle,
        n => edges[n - 1].1,
    }
}

impl Lines {
    pub fn new() -> Lines {
        Lines::default()
    }

    /// Añade flancos a la línea RX (lo que un dispositivo externo manda al pin). Deben ir en orden de hora y después de los que ya hay.
    pub fn drive_rx(&mut self, edges: impl IntoIterator<Item = (SimTime, bool)>) {
        for e in edges {
            assert!(self.rx_edges.last().is_none_or(|l| l.0 <= e.0), "los flancos de RX deben ir en orden de hora");
            self.rx_edges.push(e);
        }
    }

    pub fn rx_level(&self, t: SimTime) -> bool {
        if let Some(w) = self.wave_of("RX") {
            return wave_level(w, t, true);
        }
        level_at(&self.rx_edges, t, true)
    }

    /// Lo que un dispositivo externo manda al pin de captura del módulo `k` (flancos en orden de hora; en reposo 0).
    pub fn drive_ccp_in(&mut self, k: usize, edges: impl IntoIterator<Item = (SimTime, bool)>) {
        self.ccp_in[k].extend(edges);
    }

    pub fn ccp_in_level(&self, k: usize, t: SimTime) -> bool {
        if let Some(w) = self.wave_of(if k == 0 { "CCP1" } else { "CCP2" }) {
            return wave_level(w, t, false);
        }
        match self.ccp_in[k].partition_point(|e| e.0 <= t) {
            0 => false,
            n => self.ccp_in[k][n - 1].1,
        }
    }

    /// El nivel de la salida del módulo CCP `k` a la hora `t` (0 antes del primer flanco).
    pub fn ccp_out_level(&self, k: usize, t: SimTime) -> bool {
        match self.ccp_out[k].partition_point(|e| e.0 <= t) {
            0 => false,
            n => self.ccp_out[k][n - 1].1,
        }
    }

    /// Aprende de `pins.json` qué función cae en qué pin de puerto.
    pub fn set_pin_map(&mut self, pins: &[pyxpic_device::Pin]) {
        self.fn_pin.clear();
        for p in pins {
            let (Some(port), Some(bit)) = (p.port.as_deref().and_then(port_letter), p.bit) else { continue };
            for f in &p.functions {
                if !self.fn_pin.iter().any(|(n, _)| n == f) {
                    self.fn_pin.push((f.clone(), (port, bit as u8)));
                }
            }
        }
    }

    pub fn pin_of(&self, function: &str) -> Option<(char, u8)> {
        self.fn_pin.iter().find(|(n, _)| n == function).map(|(_, p)| *p)
    }

    /// Un periférico toma (`Some(nivel)`) o suelta (`None`) el pin de su función.
    pub fn own(&mut self, function: &str, level: Option<bool>) {
        if let Some((port, bit)) = self.pin_of(function) {
            self.owner[usize::from(port.to_ascii_uppercase() as u8 - b'A').min(4)][usize::from(bit & 7)] = level;
        }
    }

    /// Un periférico de bus publica (`Some`) o retira (`None`) el nivel real del pin de su función.
    pub fn set_bus_level(&mut self, function: &str, level: Option<bool>) {
        if let Some((port, bit)) = self.pin_of(function) {
            self.bus_level[usize::from(port.to_ascii_uppercase() as u8 - b'A').min(4)][usize::from(bit & 7)] = level;
        }
    }

    /// Un periférico deja (`true`) o suelta (`false`) en alta impedancia el pin de su función.
    pub fn set_hiz(&mut self, function: &str, on: bool) {
        if let Some((port, bit)) = self.pin_of(function) {
            self.hiz[usize::from(port.to_ascii_uppercase() as u8 - b'A').min(4)][usize::from(bit & 7)] = on;
        }
    }

    /// Lo que el chip impulsa en el pin de una función a la hora `t` según los flancos publicados (`None` = alta impedancia o sin publicar).
    pub fn out_level(&self, function: &str, t: SimTime) -> Option<bool> {
        let (port, bit) = self.pin_of(function)?;
        let h = self.pin_out.get(pin_index(port, bit))?;
        match h.partition_point(|e| e.0 <= t) {
            0 => None,
            n => h[n - 1].1,
        }
    }

    /// Borra los flancos ya publicados con hora posterior a `t` (el periférico los había programado por adelantado y un apagado los anula).
    pub fn retract_after(&mut self, function: &str, t: SimTime) {
        if let Some((port, bit)) = self.pin_of(function) {
            if let Some(h) = self.pin_out.get_mut(pin_index(port, bit)) {
                while h.last().is_some_and(|e| e.0 > t) {
                    h.pop();
                }
            }
        }
    }

    /// Un periférico publica un flanco de su pin con la hora exacta (si el nivel cambia respecto al último publicado).
    pub fn emit(&mut self, function: &str, at: SimTime, level: Option<bool>) {
        let Some((port, bit)) = self.pin_of(function) else { return };
        let i = pin_index(port, bit);
        if self.pin_out.len() <= i {
            self.pin_out.resize(i + 1, Vec::new());
        }
        if self.pin_out[i].last().map(|e| e.1) != Some(level) {
            self.pin_out[i].push((at, level));
        }
    }

    /// Retira lo que el transmisor había publicado de `from` en adelante (una trama que no llegó a salir).
    pub fn retract_tx(&mut self, from: SimTime) {
        if let Some((port, bit)) = self.pin_of("TX") {
            if let Some(w) = self.pin_out.get_mut(pin_index(port, bit)) {
                w.retain(|e| e.0 < from);
            }
        }
        self.tx_edges.retain(|e| e.0 < from);
        self.tx_log.retain(|e| e.2 < from);
    }

    /// El guion externo del pin de una función, si alguien lo impulsó con `drive_pin`.
    fn wave_of(&self, function: &str) -> Option<&Vec<(SimTime, Option<bool>)>> {
        let (port, bit) = self.pin_of(function)?;
        let i = pin_index(port, bit);
        self.periph_wave(i).or_else(|| self.pin_in.get(i)).filter(|w| !w.is_empty())
    }

    /// El exterior pone `level` en el pin `port`/`bit` a partir de `at` (`None` lo suelta). Los cambios van en orden de hora; uno a la misma hora sustituye al anterior.
    pub fn drive_pin(&mut self, port: char, bit: u8, at: SimTime, level: Option<bool>) {
        let i = pin_index(port, bit);
        Self::insert_wave(&mut self.pin_in, i, at, level);
        self.pin_ver += 1;
        // SDA y SCL son de colector abierto: lo que el exterior tira a masa en esos pines entra en el bus I2C (soltar o poner 1 es soltar)
        for (f, pin) in [("SDA", I2cPin::Sda), ("SCL", I2cPin::Scl)] {
            if self.pin_of(f) == Some((port.to_ascii_uppercase(), bit & 7)) {
                let edges: Vec<(SimTime, bool)> = self.pin_in[i].iter().map(|e| (e.0, e.1 == Some(false))).collect();
                self.i2c.set_ext(pin, edges);
            }
        }
    }

    fn insert_wave(w: &mut Vec<Vec<(SimTime, Option<bool>)>>, i: usize, at: SimTime, level: Option<bool>) {
        if w.len() <= i {
            w.resize(i + 1, Vec::new());
        }
        let v = &mut w[i];
        let pos = v.partition_point(|e| e.0 < at);
        if v.get(pos).is_some_and(|e| e.0 == at) {
            v[pos].1 = level;
        } else {
            v.insert(pos, (at, level));
        }
    }

    /// Como `drive_pin`, pero para lo que ve la función de entrada de un periférico con un buffer distinto del de puerto del pin.
    pub fn drive_pin_periph(&mut self, port: char, bit: u8, at: SimTime, level: Option<bool>) {
        Self::insert_wave(&mut self.pin_in_periph, pin_index(port, bit), at, level);
        self.pin_ver += 1;
    }

    fn periph_wave(&self, i: usize) -> Option<&Vec<(SimTime, Option<bool>)>> {
        self.pin_in_periph.get(i).filter(|w| !w.is_empty())
    }

    /// Lo que el exterior impulsa en el pin a la hora `t` (`None` = suelto) para un periférico: su buffer, si el pin tiene uno propio para sus funciones.
    pub fn pin_ext_at(&self, port: char, bit: u8, t: SimTime) -> Option<bool> {
        let i = pin_index(port, bit);
        Self::ext_at(if self.periph_wave(i).is_some() { &self.pin_in_periph } else { &self.pin_in }, i, t)
    }

    pub(crate) fn ext_at(pin_in: &[Vec<(SimTime, Option<bool>)>], i: usize, t: SimTime) -> Option<bool> {
        let v = pin_in.get(i)?;
        match v.partition_point(|e| e.0 <= t) {
            0 => None,
            n => v[n - 1].1,
        }
    }

    /// Las horas de los flancos de la señal externa de un pin con hora en `(from, to]`.
    pub fn pin_ext_edge_times(&self, port: char, bit: u8, from: SimTime, to: SimTime) -> Vec<SimTime> {
        let i = pin_index(port, bit);
        self.periph_wave(i).or_else(|| self.pin_in.get(i)).map(|w| w.iter().filter(|e| e.0 > from && e.0 <= to).map(|e| e.0).collect()).unwrap_or_default()
    }

    /// Una copia de los guiones de entrada de los pines (para los periféricos).
    pub(crate) fn pin_inputs(&self) -> &[Vec<(SimTime, Option<bool>)>] {
        &self.pin_in
    }

    /// Lo mismo con el buffer de las funciones de entrada de periférico (el INT de RB0 lo usa).
    pub(crate) fn pin_periph_inputs(&self) -> &[Vec<(SimTime, Option<bool>)>] {
        &self.pin_in_periph
    }

    /// El nivel real del pin al terminar el último ciclo.
    pub fn pin_level(&self, port: char, bit: u8) -> bool {
        self.pin_now[(port.to_ascii_uppercase() as u8 - b'A').min(4) as usize][usize::from(bit & 7)]
    }

    /// Lo que un dispositivo externo manda a SDI, SCK (esclavo) o SS (flancos en orden de hora). En reposo: SDI y SS en 1, SCK en 0.
    pub fn drive_spi(&mut self, pin: SpiPin, edges: impl IntoIterator<Item = (SimTime, bool)>) {
        self.spi_in[pin as usize].extend(edges);
    }

    pub fn spi_in_level(&self, pin: SpiPin, t: SimTime) -> bool {
        if let Some(w) = self.wave_of(Self::spi_fn(pin)) {
            return wave_level(w, t, pin != SpiPin::Sck);
        }
        let e = &self.spi_in[pin as usize];
        match e.partition_point(|x| x.0 <= t) {
            0 => pin != SpiPin::Sck,
            n => e[n - 1].1,
        }
    }

    /// Los flancos de un pin de entrada del SPI con hora en `(from, to]`.
    pub fn spi_in_edges(&self, pin: SpiPin, from: SimTime, to: SimTime) -> Vec<(SimTime, bool)> {
        if let Some(w) = self.wave_of(Self::spi_fn(pin)) {
            let idle = pin != SpiPin::Sck;
            return w.iter().filter(|e| e.0 > from && e.0 <= to).map(|e| (e.0, e.1.unwrap_or(idle))).collect();
        }
        let e = &self.spi_in[pin as usize];
        let a = e.partition_point(|x| x.0 <= from);
        let b = e.partition_point(|x| x.0 <= to);
        e[a..b].to_vec()
    }

    fn spi_fn(pin: SpiPin) -> &'static str {
        match pin {
            SpiPin::Sdi => "SDI",
            SpiPin::Sck => "SCK",
            SpiPin::Ss => "SS",
        }
    }

    pub fn tx_level(&self, t: SimTime) -> bool {
        level_at(&self.tx_edges, t, true)
    }

    /// El primer flanco de bajada de RX con hora estrictamente mayor que `after`.
    pub fn rx_next_falling(&self, after: SimTime) -> Option<SimTime> {
        if let Some(w) = self.wave_of("RX") {
            return w.iter().find(|e| e.0 > after && e.1 == Some(false)).map(|e| e.0);
        }
        let start = self.rx_edges.partition_point(|e| e.0 <= after);
        self.rx_edges[start..].iter().find(|e| !e.1).map(|e| e.0)
    }

    /// Los flancos de RX con hora estrictamente mayor que `after`, solo los que cambian el nivel (el pin suelto cuenta como reposo, 1).
    pub fn rx_edges_after(&self, after: SimTime) -> Vec<(SimTime, bool)> {
        let mut prev = self.rx_level(after);
        let mut out = Vec::new();
        let mut push = |t: SimTime, l: bool| {
            if l != prev {
                out.push((t, l));
                prev = l;
            }
        };
        if let Some(w) = self.wave_of("RX") {
            for e in w.iter().filter(|e| e.0 > after) {
                push(e.0, e.1.unwrap_or(true));
            }
        } else {
            for e in self.rx_edges.iter().filter(|e| e.0 > after) {
                push(e.0, e.1);
            }
        }
        out
    }

    /// Los flancos de un carácter asíncrono: bit de inicio, 8 bits de datos (LSb primero), el noveno si se da, y el de parada (`stop = false` es una trama con error de
    /// formato). La línea vuelve a reposo después. `bit_ps` es el periodo de un bit.
    pub fn frame(start: SimTime, bit_ps: f64, byte: u8, bit9: Option<bool>, stop: bool) -> Vec<(SimTime, bool)> {
        let mut levels: Vec<bool> = vec![false];
        levels.extend((0..8).map(|i| byte >> i & 1 != 0));
        if let Some(b) = bit9 {
            levels.push(b);
        }
        levels.push(stop);
        if !stop {
            levels.push(true); // el reposo que sigue a una parada en 0
        }
        let mut out = Vec::new();
        let mut cur = true;
        for (i, &l) in levels.iter().enumerate() {
            if l != cur {
                out.push((SimTime(start.0 + (i as f64 * bit_ps).round() as u64), l));
                cur = l;
            }
        }
        out
    }

    /// Los datos que un receptor ideal leería de la línea TX: (byte, noveno bit) por trama, muestreando a la mitad de cada bit. Sirve a las pruebas y a la interfaz.
    pub fn decode_tx(&self, bit_ps: f64, nine_bits: bool) -> Vec<(u8, bool)> {
        let mut out = Vec::new();
        let mut after = SimTime::ZERO;
        let falling = |a: SimTime| self.tx_edges.iter().find(|e| e.0 > a && !e.1).map(|e| e.0);
        while let Some(f) = falling(after) {
            let at = |bit: f64| SimTime(f.0 + (bit * bit_ps) as u64);
            let mut byte = 0u8;
            for i in 0..8 {
                byte |= (self.tx_level(at(1.5 + i as f64)) as u8) << i;
            }
            let b9 = nine_bits && self.tx_level(at(9.5));
            out.push((byte, b9));
            after = at(if nine_bits { 10.5 } else { 9.5 });
        }
        out
    }
}
