//! El mundo analógico que rodea al chip: la tensión de alimentación, la temperatura y lo que hay conectado a cada entrada analógica.
//!
//! Es provisional: cuando llegue la red de pines (M3) cada entrada será un nodo con su fuente y su impedancia, y esto se reemplaza. Mientras tanto una
//! entrada es una fuente de tensión ideal con una resistencia en serie (`source_ohms`), que es lo que importa para cargar el condensador de muestreo del ADC.

use crate::time::SimTime;

/// Lo que hay conectado a una entrada analógica: una fuente con su resistencia serie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnalogInput {
    pub volts: f64,
    pub source_ohms: f64,
}

/// Cuánto se aparta el ADC del convertidor ideal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ErrorProfile {
    /// Convertidor ideal (error 0): solo para comparar con simuladores que no modelan los errores.
    Ideal,
    /// Los valores típicos del datasheet (error de offset típico; el resto, que el datasheet solo da como máximo, a 0).
    Typical,
    /// Todos los errores en su máximo del datasheet, en el peor sentido.
    WorstCase,
    /// Los errores de un chip concreto: cada uno sorteado dentro de lo que permite el datasheet, de forma reproducible con la semilla.
    Sampled(u64),
}

/// Con qué valor del datasheet se toma un tiempo que el datasheet da como típico y máximo (la escritura de la EEPROM, ...).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimingProfile {
    Typical,
    /// El máximo del datasheet: el peor caso.
    WorstCase,
}

#[derive(Clone, Debug)]
pub struct AnalogEnv {
    /// Tensión de alimentación (V).
    pub vdd: f64,
    pub temp_c: f64,
    /// Tensión en los pines VREF+ y VREF- (cuando el ADC los usa como referencia).
    pub vref_plus: f64,
    pub vref_minus: f64,
    pub adc_errors: ErrorProfile,
    pub timing: TimingProfile,
    inputs: Vec<Option<AnalogInput>>,
    /// El montaje es una red física que integra el condensador de muestreo (CHOLD) cuando el interruptor está cerrado sobre uno de sus canales (`adc_channels`).
    pub adc_net: bool,
    /// Qué canales del ADC están en la red (los demás siguen con la fuente equivalente de `set_input`).
    pub adc_channels: Vec<bool>,
    /// El canal de la red al que el ADC tiene conectado CHOLD ahora (lo publica el ADC; la red lo integra).
    pub adc_sampling: Option<usize>,
    /// La tensión de CHOLD: la escribe la red mientras integra y el ADC en los demás casos.
    pub v_hold: f64,
    /// Las últimas tensiones de CHOLD que integró la red con su hora: el ADC mira la que había al ordenar GO.
    pub hold_trace: Vec<(SimTime, f64)>,
    /// El pin de referencia externa (VREF+, VREF−) existe en la red y no tiene nada que lo ate a un nivel.
    pub vref_floating: (bool, bool),
}

impl Default for AnalogEnv {
    fn default() -> Self {
        AnalogEnv { vdd: 5.0, temp_c: 25.0, vref_plus: 5.0, vref_minus: 0.0, adc_errors: ErrorProfile::Typical, timing: TimingProfile::Typical, inputs: vec![None; 32], adc_net: false, adc_channels: Vec::new(), adc_sampling: None, v_hold: 0.0, hold_trace: Vec::new(), vref_floating: (false, false) }
    }
}

impl AnalogEnv {
    pub fn new() -> AnalogEnv {
        Self::default()
    }

    /// Conecta una fuente a la entrada analógica `channel` (el número del canal del ADC: `AN3` es el 3).
    pub fn set_input(&mut self, channel: usize, volts: f64, source_ohms: f64) {
        if channel >= self.inputs.len() {
            self.inputs.resize(channel + 1, None);
        }
        self.inputs[channel] = Some(AnalogInput { volts, source_ohms });
    }

    pub fn disconnect(&mut self, channel: usize) {
        if let Some(i) = self.inputs.get_mut(channel) {
            *i = None;
        }
    }

    /// ¿La red física integra este canal?
    pub fn net_channel(&self, channel: usize) -> bool {
        self.adc_net && self.adc_channels.get(channel).copied().unwrap_or(false)
    }

    /// La tensión que tenía CHOLD en `t` según lo que integró la red (la última anotada hasta entonces).
    pub fn hold_at(&self, t: SimTime) -> f64 {
        let i = self.hold_trace.partition_point(|e| e.0 <= t);
        if i == 0 {
            self.hold_trace.first().map_or(self.v_hold, |e| e.1)
        } else {
            self.hold_trace[i - 1].1
        }
    }

    pub fn input(&self, channel: usize) -> Option<AnalogInput> {
        self.inputs.get(channel).copied().flatten()
    }
}
