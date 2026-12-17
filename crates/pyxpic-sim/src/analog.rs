//! El mundo analógico que rodea al chip: la tensión de alimentación, la temperatura y lo que hay conectado a cada entrada analógica.
//!
//! Es provisional: cuando llegue la red de pines (M3) cada entrada será un nodo con su fuente y su impedancia, y esto se reemplaza. Mientras tanto una
//! entrada es una fuente de tensión ideal con una resistencia en serie (`source_ohms`), que es lo que importa para cargar el condensador de muestreo del ADC.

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
}

impl Default for AnalogEnv {
    fn default() -> Self {
        AnalogEnv { vdd: 5.0, temp_c: 25.0, vref_plus: 5.0, vref_minus: 0.0, adc_errors: ErrorProfile::Typical, timing: TimingProfile::Typical, inputs: vec![None; 32] }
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

    pub fn input(&self, channel: usize) -> Option<AnalogInput> {
        self.inputs.get(channel).copied().flatten()
    }
}
