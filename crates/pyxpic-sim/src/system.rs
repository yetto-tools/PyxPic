//! El chip entero: el núcleo, el bus y los periféricos, con las interrupciones, el sueño y el perro guardián.
//!
//! **Interrupciones** (DS40001291H sección 14.4): una bandera con su habilitación (y PEIE si la bandera no está en INTCON) y GIE piden la interrupción. Se
//! acepta al terminar la primera instrucción que acaba después del ciclo en que apareció la petición, y el vector se alcanza 3 ciclos después de ese
//! ciclo, sea la instrucción de uno o de dos ciclos (como el simulador de MPLAB). Las fuentes salen de `peripherals.json`, no de una lista del código.
//!
//! **SLEEP** (sección 14.8): el reloj de instrucciones se detiene (los temporizadores con reloj interno no cuentan) y el perro guardián sigue. Despierta una
//! bandera de interrupción con su habilitación **aunque GIE esté en 0** (con GIE = 1 se ejecuta una instrucción más y se entra a la interrupción), o el
//! vencimiento del perro guardián (que deja TO = 0 y sigue en la instrucción siguiente). El tiempo dormido se cuenta en ciclos de instrucción de 4 · Tosc.
//!
//! **Perro guardián fuera del sueño**: el vencimiento reinicia el chip como un MCLR (la columna MCLR/WDT de `simregs.json`) con TO = 0 y PD = 1; la RAM de
//! usuario se conserva.

use std::collections::BTreeMap;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};

use crate::adc::Adc;
use crate::analog::AnalogEnv;
use crate::bus::{Bus, Fill, Path, Peripherals, ResetKind};
use crate::ccp::Ccp;
use crate::comparator::Comparators;
use crate::core::baseline12;
use crate::core::midrange14::{decode, Cpu, Op, INTCON, PD, STATUS, TO};
use crate::eeprom::Eeprom;
use crate::eusart::Eusart;
use crate::lines::{port_letter, Lines};
use crate::mssp::Mssp;
use crate::power::{BorMode, PowerEvent, Ramp, SupplyConfig, SupplySpec, Supervisor};
use crate::periph::{Oscillator, Peripheral, Requests, TickCx, Timer0, Timer1, Timer2, Unmodeled, Watchdog};
use crate::ports::Ports;
use crate::time::SimTime;

/// Una fuente de interrupción: (dirección y bit de la bandera, dirección y bit de la habilitación, ¿necesita PEIE?).
#[derive(Clone, Copy, Debug)]
struct Source {
    flag: (u16, u8),
    enable: (u16, u8),
    needs_peie: bool,
}

struct Dispatch<'a>(&'a mut [Box<dyn Peripheral>]);

impl Peripherals for Dispatch<'_> {
    fn on_read(&mut self, addr: u16, path: Path, t: SimTime, value: u8) -> u8 {
        self.0.iter_mut().fold(value, |v, p| p.on_read(addr, path, t, v))
    }

    fn on_write(&mut self, addr: u16, old: u8, new: u8, path: Path, t: SimTime) {
        for p in self.0.iter_mut() {
            p.on_write(addr, old, new, path, t);
        }
    }

    fn on_clrwdt(&mut self, t: SimTime) {
        for p in self.0.iter_mut() {
            p.on_clrwdt(t);
        }
    }

    fn on_sleep(&mut self, t: SimTime) {
        for p in self.0.iter_mut() {
            p.on_sleep(t);
        }
    }
}

/// Donde está el bit WDTE en la palabra de configuración: (dirección de la palabra, bit menos significativo, ancho, valor que significa ON).
#[derive(Clone, Copy, Debug)]
struct WdteField {
    address: u32,
    lsb: u32,
    width: u32,
    on: u32,
}

/// Parámetros de arranque (de `electrical.json`).
#[derive(Clone, Copy, Debug, Default)]
struct Startup {
    pwrt_s: Option<f64>,
    tost_tosc: Option<f64>,
}

/// El campo FOSC de la configuración: bits de la palabra (del menos al más significativo) y los valores que significan oscilador interno.
#[derive(Clone, Debug)]
struct FoscField {
    address: u32,
    positions: Vec<u32>,
    internal: Vec<u32>,
    /// Nombre del valor -> valor (para saber si es LP, XT o HS, que esperan al OST).
    names: Vec<(String, u32)>,
}

/// Lo que `step_pre` deja a medias de una instrucción.
pub struct ExecPlan {
    start: u64,
    t_end: SimTime,
    /// Los ciclos de la instrucción.
    pub cyc: u32,
    is_sleep: bool,
    req: Requests,
}

/// El resultado de `System::step_pre`: el paso ya terminó (reset por alimentación, ciclo de sueño) o queda por repartir una instrucción en ciclos.
pub enum StepPhase {
    Done(u32),
    Exec(ExecPlan),
}

pub struct System {
    pub cpu: Cpu,
    pub bus: Bus,
    /// Alimentación, temperatura y lo que hay conectado a las entradas analógicas.
    pub analog: AnalogEnv,
    /// Las señales de los pines (TX y RX del EUSART).
    pub lines: Lines,
    periph: Vec<Box<dyn Peripheral>>,
    sources: Vec<Source>,
    /// Sin GIE ni PEIE (baseline): no hay interrupciones.
    gie: Option<(u16, u8)>,
    peie: Option<(u16, u8)>,
    /// Núcleo baseline: despertar de SLEEP es un reset.
    baseline: bool,
    irq_since: Option<u64>,
    interrupt_vector: u16,
    fill: Fill,
    wdte: Option<WdteField>,
    pwrte: Option<WdteField>,
    /// Los campos de configuración del BOR (`BOREN`, `BOR4V`) y los datos del datasheet para el supervisor de alimentación.
    boren: Option<WdteField>,
    bor4v: Option<WdteField>,
    supply_spec: Option<SupplySpec>,
    /// El supervisor de alimentación (rampa de VDD, POR, BOR, PWRT); `None` = alimentación ideal desde el instante 0.
    supply: Option<Supervisor>,
    /// VDD la da quien arma el circuito en cada paso (`feed_vdd`) y no una rampa.
    supply_external: bool,
    ext_vdd: f64,
    /// Los eventos de alimentación (pérdida, brown-out, salida del reset) con su hora, para los diagnósticos.
    pub supply_events: Vec<(SimTime, PowerEvent)>,
    fosc: Option<FoscField>,
    fosc_name: String,
    startup: Startup,
    /// Modelar el arranque del oscilador al despertar de SLEEP y el PWRT/OST al encender. El simulador viejo no lo modela: las pruebas que lo comparan lo apagan.
    pub realistic_startup: bool,
    wake_at: Option<SimTime>,
    wake_noticed: bool,
    config: BTreeMap<u32, u16>,
    /// Cada bandera de temporizador que se levantó y el ciclo (los primeros 4096).
    pub events: Vec<(&'static str, u64)>,
    /// Reinicios por desbordamiento del perro guardián.
    pub wdt_resets: u64,
    /// Interrupciones atendidas.
    pub interrupts: u64,
    /// Lo que el programa hizo mal o lo que el simulador no pudo modelar con los datos del chip.
    pub warnings: Vec<String>,
}

impl System {
    pub fn new(pack: &DevicePack, sim: &SimRegisters, fill: Fill) -> Result<System, String> {
        Self::new_with(pack, sim, None, fill)
    }

    /// `electrical` da la base de tiempo del perro guardián (`osc.lfintosc_khz`, `reset.twdt_ms`); sin él se usa el nominal del datasheet y se avisa.
    pub fn new_with(pack: &DevicePack, sim: &SimRegisters, electrical: Option<&ElectricalSpec>, fill: Fill) -> Result<System, String> {
        let mut bus = Bus::build(pack, sim)?;
        let baseline = pack.device.cpu.core == "baseline12";
        let mut cpu = if baseline { Cpu::new_baseline(pack.memory.program.words as usize) } else { Cpu::new(pack.memory.program.words as usize) };
        cpu.reset(&mut bus, ResetKind::Por, fill);
        let mut warnings = Vec::new();
        let mut periph: Vec<Box<dyn Peripheral>> = Vec::new();
        // el pin de T0CKI (RA4 en la gama media, GP2 en el baseline)
        let t0cki = pack.pins.packages.first().and_then(|pk| pk.pins.iter().find(|p| p.functions.iter().any(|f| f == "T0CKI"))).and_then(|p| Some((port_letter(p.port.as_deref()?)?, p.bit? as u8))).unwrap_or(('A', 4));
        let pulses = electrical.and_then(crate::extclk::PulseSpec::from_spec);
        if pulses.is_none() {
            warnings.push("sin los parámetros de T0CKI y T1CKI en electrical.json (timing.*, parámetros 40-47): no se vigilan los anchos y periodos mínimos".into());
        }
        if let Some(t) = Timer0::new(&bus, t0cki, pulses) {
            periph.push(Box::new(t));
        }
        if let Some(t) = Timer1::new(&bus, pulses) {
            periph.push(Box::new(t));
        }
        if let Some(t) = Timer2::new(&bus) {
            periph.push(Box::new(t));
        }
        // los módulos CCP: el pin de cada uno sale de pins.json (función CCP1 / CCP2) y su TRIS de registers.json
        for (k, function) in ["CCP1", "CCP2"].iter().enumerate() {
            let pin = pack.pins.packages.first().and_then(|pk| {
                let mut c = pk.pins.iter().filter(|p| p.functions.iter().any(|f| f == function));
                let first = c.clone().find(|p| p.port.as_deref() == Some("C")).or_else(|| c.next());
                first
            });
            let tris = pin.and_then(|p| Some(bus.bit_of(&format!("TRIS{}{}", p.port.as_deref()?, p.bit?))?));
            if let Some(c) = Ccp::new(&bus, k, tris) {
                periph.push(Box::new(c));
            }
        }
        if bus.bit_of("C1ON").is_some() {
            match Comparators::new(&bus, pack, electrical) {
                Some(c) => periph.push(Box::new(c)),
                None => {
                    warnings.push("sin los datos eléctricos de los comparadores en electrical.json (tablas 17-7 a 17-9): no se modelan".into());
                    if let Some(u) = Unmodeled::new(&bus, "CM1CON0", "sin datos eléctricos de los comparadores no se modelan") {
                        periph.push(Box::new(u));
                    }
                }
            }
        }
        let internal_table: Vec<(u8, f64)> = pack.oscillator.as_ref().and_then(|o| o.internal.as_ref()).map(|i| i.frequencies.iter().map(|f| (f.ircf, f64::from(f.hz))).collect()).unwrap_or_default();
        let hf_start = electrical.and_then(|e| e.param("osc.hfintosc_start_5v_us")).and_then(|p| p.typ).map(|us| us * 1e-6);
        let lf_start = electrical.and_then(|e| e.param("osc.lfintosc_start_us")).and_then(|p| p.typ).map(|us| us * 1e-6);
        let twarm = electrical.and_then(|e| e.param("osc.twarm_tosc")).and_then(|p| p.max);
        if let Some(o) = Oscillator::new(&bus, internal_table, hf_start, lf_start, twarm) {
            if hf_start.is_none() {
                warnings.push("sin electrical.json: el arranque del HFINTOSC (osc.hfintosc_start_5v_us) no se conoce; el cambio desde 31 kHz solo cuenta la sincronización".into());
            }
            periph.push(Box::new(o));
        }
        if let Some(u) = Unmodeled::new(&bus, "OSCTUNE", "el ajuste fino de frecuencia del HFINTOSC todavía no se modela") {
            periph.push(Box::new(u));
        }
        if bus.bit_of("SPEN").is_some() {
            if let Some(u) = Eusart::new(&bus) {
                periph.push(Box::new(u));
            }
        }
        if let Some(p) = Ports::new(&bus, pack) {
            periph.push(Box::new(p));
        }
        if bus.bit_of("SSPEN").is_some() {
            if let Some(m) = Mssp::new(&bus) {
                periph.push(Box::new(m));
            }
        }
        if bus.bit_of("WREN").is_some() {
            match Eeprom::new(&bus, pack.memory.eeprom.bytes as usize, electrical) {
                Some(e) => periph.push(Box::new(e)),
                None => {
                    warnings.push("sin los datos eléctricos de la EEPROM en electrical.json (dc.eeprom_write_ms): la escritura no se modela".into());
                    if let Some(u) = Unmodeled::new(&bus, "EECON1", "sin datos eléctricos de la EEPROM la escritura no se modela") {
                        periph.push(Box::new(u));
                    }
                }
            }
        }
        if bus.bit_of("ADON").is_some() {
            match Adc::new(&bus, electrical) {
                Some(a) => periph.push(Box::new(a)),
                None => {
                    warnings.push("sin los datos eléctricos del ADC en electrical.json (tabla 17-10 y 17-11): la conversión no se modela".into());
                    if let Some(u) = Unmodeled::new(&bus, "ADCON0", "sin datos eléctricos del ADC la conversión no se modela") {
                        periph.push(Box::new(u));
                    }
                }
            }
        }
        let lfintosc = electrical.and_then(|e| e.param("osc.lfintosc_khz")).and_then(|p| p.typ).map(|k| k * 1000.0);
        let nominal = electrical.and_then(|e| e.param("reset.twdt_ms")).and_then(|p| p.typ).map(|ms| ms / 1000.0);
        let wdte = pack.config.words.iter().find_map(|w| {
            w.fields.iter().find(|f| f.name == "WDTE").map(|f| WdteField { address: w.address.0, lsb: f.lsb, width: f.width, on: f.names.get("ON").and_then(|v| v.parse().ok()).unwrap_or(1) })
        });
        let field_on = |name: &str| {
            pack.config.words.iter().find_map(|w| {
                w.fields.iter().find(|f| f.name == name).map(|f| WdteField { address: w.address.0, lsb: f.lsb, width: f.width, on: f.names.get("ON").and_then(|v| v.parse().ok()).unwrap_or(1) })
            })
        };
        let pwrte = field_on("PWRTE");
        let boren = field_on("BOREN");
        let bor4v = field_on("BOR4V");
        if let Some(wdt) = Watchdog::new(&bus, lfintosc, nominal) {
            if lfintosc.is_none() && nominal.is_none() {
                warnings.push("sin electrical.json: el perro guardián usa el periodo nominal por omisión (31 kHz / 18 ms), no el del datasheet de este chip".into());
            }
            periph.push(Box::new(wdt));
        }
        let fosc = pack.config.words.iter().find_map(|w| {
            w.fields.iter().find(|f| f.name == "FOSC").map(|f| FoscField {
                address: w.address.0,
                positions: f.positions().collect(),
                internal: f.names.iter().filter(|(n, _)| n.starts_with("INTRC") || n.starts_with("INTOSC")).filter_map(|(_, v)| v.parse().ok()).collect(),
                names: f.names.iter().filter_map(|(n, v)| v.parse().ok().map(|v| (n.clone(), v))).collect(),
            })
        });
        let mut sources = Vec::new();
        for per in &pack.peripherals.peripherals {
            for i in &per.interrupts {
                if let (Some(flag), Some(enable)) = (bus.bit_of(&i.flag), bus.bit_of(&i.enable)) {
                    sources.push(Source { flag, enable, needs_peie: flag.0 != INTCON });
                }
            }
        }
        let (gie, peie) = if baseline { (None, None) } else { (Some(bus.bit_of("GIE").ok_or("el chip no tiene GIE")?), Some(bus.bit_of("PEIE").ok_or("el chip no tiene PEIE")?)) };
        let mut sys = System {
            cpu,
            bus,
            analog: AnalogEnv::new(),
            lines: {
                let mut l = Lines::new();
                if let Some(pk) = pack.pins.packages.first() {
                    l.set_pin_map(&pk.pins);
                }
                l
            },
            periph,
            sources,
            gie,
            peie,
            baseline,
            irq_since: None,
            interrupt_vector: pack.memory.program.interrupt_vector.0 as u16,
            fill,
            wdte,
            pwrte,
            boren,
            bor4v,
            supply_spec: electrical.and_then(|e| SupplySpec::from_spec(e).ok()),
            supply: None,
            supply_external: false,
            ext_vdd: 0.0,
            supply_events: Vec::new(),
            fosc,
            fosc_name: String::new(),
            startup: Startup {
                pwrt_s: electrical.and_then(|e| e.param("reset.tpwrt_ms")).and_then(|p| p.typ).map(|ms| ms / 1000.0),
                tost_tosc: electrical.and_then(|e| e.param("reset.tost_tosc")).and_then(|p| p.typ),
            },
            realistic_startup: true,
            wake_at: None,
            wake_noticed: false,
            config: BTreeMap::new(),
            events: Vec::new(),
            wdt_resets: 0,
            interrupts: 0,
            warnings,
        };
        // una memoria sin programar tiene la configuración por omisión (todo 1)
        for w in &pack.config.words {
            sys.set_config(w.address.0, w.default.0 as u16);
        }
        sys.refresh_clock();
        Ok(sys)
    }

    /// Carga palabras (dirección de palabra, valor): las de la memoria de programa van a la flash y las de la configuración al fusible que corresponda.
    pub fn load_words(&mut self, words: impl IntoIterator<Item = (u32, u16)>) {
        let flash = self.cpu.flash_len() as u32;
        for (a, w) in words {
            if a < flash {
                self.cpu.load(a as usize, &[w]);
            } else if self.config.contains_key(&a) {
                self.set_config(a, w);
            }
        }
        self.refresh_clock();
    }

    /// Los periféricos ajustan los bits que el hardware pone tras un reinicio (HTS, LTS...) y el reloj del sistema toma la frecuencia del oscilador
    /// interno si es el que manda.
    fn pwrt_enabled(&self) -> bool {
        let Some(f) = self.pwrte else { return false };
        let value = self.config.get(&f.address).copied().unwrap_or(0x3FFF);
        (u32::from(value) >> f.lsb) & ((1u32 << f.width) - 1) == f.on
    }

    /// Cuánto pasa desde que llega la alimentación hasta la primera instrucción (DS40001291H 14.4): el PWRT si está habilitado, y luego el arranque del
    /// oscilador (OST de 1024 periodos con LP, XT o HS; el arranque del HFINTOSC con el interno).
    pub fn power_on_delay_ps(&self) -> u64 {
        let pwrt = if self.pwrt_enabled() { self.startup.pwrt_s.unwrap_or(0.0) * 1e12 } else { 0.0 };
        pwrt as u64 + self.osc_start_ps()
    }

    /// El arranque del oscilador solo (sin el PWRT).
    fn osc_start_ps(&self) -> u64 {
        let mut ps = 0f64;
        if ["LP", "XT", "HS"].contains(&self.fosc_name.as_str()) {
            ps += self.startup.tost_tosc.unwrap_or(0.0) * self.cpu.tosc_ps as f64;
        } else if let Some((d, _)) = self.periph.iter().find_map(|p| p.wake_delay(&self.bus)) {
            ps += d as f64;
        }
        ps as u64
    }

    /// El arranque del oscilador al despertar de SLEEP, y el aviso si falta el dato.
    fn wake_delay_ps(&mut self) -> u64 {
        if !self.realistic_startup {
            return 0;
        }
        if ["LP", "XT", "HS"].contains(&self.fosc_name.as_str()) {
            return (self.startup.tost_tosc.unwrap_or(0.0) * self.cpu.tosc_ps as f64) as u64;
        }
        match self.periph.iter().find_map(|p| p.wake_delay(&self.bus)) {
            Some((d, note)) => {
                if let Some(n) = note.filter(|_| !self.wake_noticed) {
                    self.wake_noticed = true;
                    self.warnings.push(n);
                }
                d
            }
            None => 0,
        }
    }

    fn refresh_clock(&mut self) {
        for p in &mut self.periph {
            p.after_reset(&mut self.bus, ResetKind::Por);
        }
        if let Some(hz) = self.periph.iter().find_map(|p| p.clock_hz()) {
            self.cpu.set_fosc_hz(hz as u64);
        }
        if self.realistic_startup && self.cpu.cycles == 0 {
            self.cpu.time = SimTime(self.power_on_delay_ps());
        }
    }

    /// De dónde sale el reloj del sistema ahora: `HFINTOSC` o `LFINTOSC` si manda el oscilador interno (configuración o SCS), y si no el modo de la configuración (`EC`, `XT`,
    /// `HS`, `LP`, `RC`); `None` si el chip no tiene el campo FOSC.
    pub fn clock_origin(&self) -> Option<&'static str> {
        if let Some(hz) = self.periph.iter().find_map(|p| p.clock_hz()) {
            return Some(if hz > 40_000.0 { "HFINTOSC" } else { "LFINTOSC" });
        }
        match self.fosc_name.as_str() {
            "EC" => Some("EC"),
            "XT" => Some("XT"),
            "HS" => Some("HS"),
            "LP" => Some("LP"),
            n if n.starts_with("EXTRC") => Some("RC"),
            n if n.starts_with("INTRC") || n.starts_with("INTOSC") => Some("HFINTOSC"),
            _ => None,
        }
    }

    /// La frecuencia del reloj del sistema cuando es externa (cristal, EC, RC): el programa la declara, el chip no la conoce.
    pub fn set_clock_hz(&mut self, hz: u64) {
        self.cpu.set_fosc_hz(hz);
    }

    /// Escribe una palabra de configuración y recalcula lo que depende de ella.
    pub fn set_config(&mut self, address: u32, value: u16) {
        self.config.insert(address, value);
        if let Some(f) = self.wdte.filter(|f| f.address == address) {
            let v = (u32::from(value) >> f.lsb) & ((1u32 << f.width) - 1);
            self.set_wdt_fused(v == f.on);
        }
        if let Some(f) = self.fosc.clone().filter(|f| f.address == address) {
            let v = f.positions.iter().enumerate().fold(0u32, |acc, (i, &pos)| acc | ((u32::from(value) >> pos & 1) << i));
            let internal = f.internal.contains(&v);
            self.fosc_name = f.names.iter().find(|(_, x)| *x == v).map(|(n, _)| n.clone()).unwrap_or_default();
            for p in &mut self.periph {
                p.on_config("FOSC_INTERNAL", internal);
            }
        }
    }

    fn set_wdt_fused(&mut self, on: bool) {
        for p in &mut self.periph {
            p.on_config("WDTE", on);
        }
    }

    /// La EEPROM de datos del chip (sobrevive a los reinicios), si la tiene.
    pub fn eeprom(&mut self) -> Option<&mut Vec<u8>> {
        self.periph.iter_mut().find_map(|p| p.nvm()).map(|n| n.data)
    }

    /// Cuántas veces se borró/escribió cada byte de la EEPROM (para el desgaste).
    pub fn eeprom_wear(&mut self) -> Option<&mut Vec<u32>> {
        self.periph.iter_mut().find_map(|p| p.nvm()).map(|n| n.wear)
    }

    /// Qué módulos suman corriente ahora (WDT, BOR, comparadores, CVREF, oscilador de T1, ADC, referencia VP6).
    pub fn active_modules(&self) -> crate::consumption::Modules {
        let on = |n: &str| self.bus.bit_of(n).is_some_and(|b| self.bit(b));
        let asleep = self.cpu.halted;
        let cvref = on("VREN");
        crate::consumption::Modules {
            wdt: self.periph.iter().any(|p| p.wdt_on(&self.bus)),
            bor: crate::power::bor_active(&self.supply_config(), asleep),
            comparators: u8::from(on("C1ON")) + u8::from(on("C2ON")),
            cvref_high: cvref && !on("VRR"),
            cvref_low: cvref && on("VRR"),
            t1osc: on("T1OSCEN"),
            adc: on("ADON"),
            vp6: on("FVREN"),
        }
    }

    /// Qué hace el chip a efectos de consumo: ejecutando (con el origen y la frecuencia de su reloj), dormido o retenido en reset.
    pub fn activity(&self) -> crate::consumption::Activity {
        use crate::consumption::{Activity, Mode};
        if self.in_reset() {
            Activity::Reset
        } else if self.cpu.halted {
            Activity::Sleep
        } else {
            Activity::Run { mode: self.clock_origin().and_then(Mode::from_origin), hz: 1.0e12 / (self.cpu.tosc_ps.max(1) as f64) }
        }
    }

    /// La configuración de la alimentación según los fusibles y `PCON`.
    fn supply_config(&self) -> SupplyConfig {
        let field = |f: Option<WdteField>| f.map(|f| (u32::from(self.config.get(&f.address).copied().unwrap_or(0x3FFF)) >> f.lsb) & ((1u32 << f.width) - 1));
        let sboren = self.bus.bit_of("SBOREN").is_some_and(|b| self.bit(b));
        let bor = match field(self.boren) {
            Some(3) | None => BorMode::On,
            Some(2) => BorMode::OnExceptSleep,
            Some(1) => BorMode::Software(sboren),
            _ => BorMode::Off,
        };
        // BOR4V: 1 = 4,0 V; sin el campo (un chip sin BORV) se usa el de 4,0 V
        SupplyConfig { bor, bor_4v: field(self.bor4v).is_none_or(|v| v == 1), pwrt: self.pwrt_enabled() }
    }

    /// Conecta la alimentación a una rampa de VDD (puntos `(hora, voltios)` unidos por rectas): el chip arranca sin alimentar y solo ejecuta cuando el supervisor lo suelta
    /// (VPOR, VBOR si el BOR vigila, y el PWRT). Mientras está en reset, `step` deja pasar el tiempo sin ejecutar y `in_reset` vale `true`. VDD se publica en `analog.vdd`
    /// en cada paso. Llamar **después** de cargar el programa. Falla si el chip no trae los datos de reset en `electrical.json`.
    pub fn set_supply(&mut self, ramp: Vec<(SimTime, f64)>) -> Result<(), String> {
        let spec = self.supply_spec.ok_or("sin los datos de reset (reset.vbor_*, reset.tbor_us, reset.tpwrt_ms) en electrical.json")?;
        self.supply = Some(Supervisor::new(spec, Ramp::new(ramp)));
        self.cpu.time = SimTime::ZERO;
        Ok(())
    }

    /// Como `set_supply`, pero VDD no sigue una rampa: la fija en cada paso quien arma el circuito con [`System::feed_vdd`] (el chip arranca sin alimentar).
    pub fn set_supply_external(&mut self) -> Result<(), String> {
        self.set_supply(vec![(SimTime::ZERO, 0.0)])?;
        self.supply_external = true;
        self.ext_vdd = 0.0;
        Ok(())
    }

    /// La tensión que hay ahora entre VDD y VSS (solo con `set_supply_external`).
    pub fn feed_vdd(&mut self, volts: f64) {
        self.ext_vdd = volts;
    }

    /// ¿El chip está en reset por la alimentación (sin alimentar, brown-out o esperando el PWRT)?
    pub fn in_reset(&self) -> bool {
        self.supply.as_ref().is_some_and(|s| s.held())
    }

    /// El supervisor de alimentación: devuelve `Some(1)` si el chip sigue en reset en este paso (pasó un ciclo de reloj sin ejecutar nada).
    fn supply_step(&mut self) -> Option<u32> {
        let cfg = self.supply_config();
        let now = self.cpu.time;
        let asleep = self.cpu.halted;
        let sup = self.supply.as_mut()?;
        let v = if self.supply_external { self.ext_vdd } else { sup.vdd(now) };
        self.analog.vdd = v;
        let ev = sup.evaluate_v(now, v, &cfg, asleep);
        if let Some(e) = ev {
            self.supply_events.push((now, e));
        }
        let held = sup.held();
        match ev {
            Some(PowerEvent::Release(kind)) => {
                self.reset(kind, self.fill);
                let flag = if kind == ResetKind::Bor { ("BOR", 0u8) } else { ("POR", 0u8) };
                if let Some((a, b)) = self.bus.bit_of(flag.0) {
                    self.bus.hw_set(a, 1 << b, flag.1 << b);
                }
                if self.realistic_startup {
                    self.cpu.time = self.cpu.time.plus_ps(self.osc_start_ps());
                }
                None
            }
            _ if held => {
                self.cpu.time = now.plus_ps(self.tcy_ps());
                self.cpu.cycles += 1;
                Some(1)
            }
            _ => None,
        }
    }

    pub fn reset(&mut self, kind: ResetKind, fill: Fill) {
        self.fill = fill;
        self.cpu.reset(&mut self.bus, kind, fill);
        for p in &mut self.periph {
            p.reset(kind);
        }
        self.irq_since = None;
        self.wake_at = None;
        for p in &mut self.periph {
            p.after_reset(&mut self.bus, kind);
        }
        if let Some(hz) = self.periph.iter().find_map(|p| p.clock_hz()) {
            self.cpu.set_fosc_hz(hz as u64);
        }
    }

    fn bit(&self, (a, b): (u16, u8)) -> bool {
        self.bus.peek(a) >> b & 1 != 0
    }

    /// Hay una bandera con su habilitación (y PEIE si hace falta), sin mirar GIE: es lo que despierta de SLEEP.
    pub fn wake_pending(&self) -> bool {
        let peie = self.peie.is_some_and(|b| self.bit(b));
        self.sources.iter().any(|s| (!s.needs_peie || peie) && self.bit(s.flag) && self.bit(s.enable))
    }

    /// ¿Hay una interrupción que atender ahora?
    pub fn interrupt_pending(&self) -> bool {
        self.gie.is_some_and(|b| self.bit(b)) && self.wake_pending()
    }

    fn note_interrupt(&mut self, now: u64) {
        let pending = self.interrupt_pending();
        self.irq_since = if pending { self.irq_since.or(Some(now)) } else { None };
    }

    /// Duración de un ciclo de instrucción (4 · Tosc) en picosegundos.
    pub fn tcy_ps(&self) -> u64 {
        4 * self.cpu.tosc_ps
    }

    fn tick(&mut self, now: u64, t_end: SimTime, req: &mut Requests) {
        let tcy_ps = self.tcy_ps();
        for p in &mut self.periph {
            p.tick(&mut TickCx { bus: &mut self.bus, now, tcy_ps, t_end, req, analog: &mut self.analog, lines: &mut self.lines, warn: &mut self.warnings, log: &mut self.events });
        }
        // el inicio de periodo de Timer2 vale solo para los módulos CCP de este ciclo: no debe seguir en el siguiente de una instrucción de dos ciclos
        req.t2_period_start = None;
        // el oscilador interno terminó de conmutar: desde el próximo ciclo el reloj del sistema es otro
        if let Some(hz) = req.set_fosc_hz.take() {
            self.cpu.set_fosc_hz(hz as u64);
        }
        self.note_interrupt(now);
    }

    /// Fuerza una interrupción entre dos instrucciones, como lo hacía el simulador viejo (`Sim::interrupt`): empuja el PC, salta al vector, baja GIE, despierta al núcleo y
    /// gasta los tres ciclos de la entrada. Es una herramienta de prueba: las interrupciones reales salen de las banderas.
    pub fn force_interrupt(&mut self) {
        let end = self.cpu.cycles;
        self.interrupts += 1;
        self.cpu.enter_interrupt(&mut self.bus, self.interrupt_vector);
        for p in &mut self.periph {
            p.on_interrupt();
        }
        let arrive = end + 3;
        self.cpu.set_cycles(arrive);
        let tcy = self.tcy_ps();
        let mut t_end = SimTime(self.cpu.time.0.saturating_sub(3 * tcy));
        for now in end + 1..=arrive {
            t_end = t_end.plus_ps(tcy);
            self.tick(now, t_end, &mut Requests::default());
        }
    }

    /// Un reinicio por el perro guardián: como MCLR, con TO = 0 y PD = 1. La RAM de usuario se conserva.
    fn watchdog_reset(&mut self) {
        self.wdt_resets += 1;
        self.warnings.push(format!("el perro guardián reinició el programa en {:#06X} (falta CLRWDT)", self.cpu.pc));
        self.reset(ResetKind::Wdt, self.fill);
        self.bus.hw_set(STATUS, TO | PD, PD);
    }

    /// Ejecuta una instrucción (y la entrada a la interrupción si corresponde) o, con el núcleo dormido, un ciclo de sueño. Devuelve los ciclos que pasaron.
    pub fn step(&mut self) -> u32 {
        match self.step_pre() {
            StepPhase::Done(c) => c,
            StepPhase::Exec(mut plan) => {
                for i in 1..=plan.cyc {
                    self.step_cycle(&mut plan, i);
                }
                self.step_post(plan)
            }
        }
    }

    /// Primera fase de un paso: la alimentación, la sincronización de los periféricos y la ejecución de la instrucción. Los ciclos que gasta se reparten después con `step_cycle`, uno
    /// a uno, para que quien simula el circuito (`CircuitSim`) pueda resolver la red **dentro** de cada ciclo antes de que los periféricos lo vivan.
    pub fn step_pre(&mut self) -> StepPhase {
        if self.supply.is_some() {
            if let Some(c) = self.supply_step() {
                return StepPhase::Done(c);
            }
        }
        self.sync_periph();
        if self.cpu.halted {
            return StepPhase::Done(self.sleep_cycle());
        }
        let start = self.cpu.cycles;
        let t_start = self.cpu.time;
        let word = self.cpu.fetch_word(self.cpu.pc);
        let is_sleep = if self.baseline { baseline12::decode(word) } else { decode(word) } == Op::Sleep;
        let cyc = self.cpu.step(&mut self.bus, &mut Dispatch(&mut self.periph));
        StepPhase::Exec(ExecPlan { start, t_end: t_start, cyc, is_sleep, req: Requests::default() })
    }

    /// Pone al día lo que los periféricos copian de las líneas (los flancos que el exterior acaba de publicar).
    fn sync_periph(&mut self) {
        for p in &mut self.periph {
            p.sync(&self.bus, &self.lines);
        }
    }

    /// La hora a la que acabará el ciclo siguiente de una instrucción en curso.
    pub fn next_cycle_end(&self, plan: &ExecPlan) -> SimTime {
        plan.t_end.plus_ps(self.tcy_ps())
    }

    /// El ciclo `i` (1, 2...) de la instrucción: lo que ocurre en los periféricos mientras pasa.
    /// Las conexiones del condensador de muestreo del ADC que el programa ya ordenó y que ocurren a partir de ahora, con su hora.
    pub fn adc_plan(&self) -> Vec<(SimTime, Option<usize>)> {
        self.periph.iter().flat_map(|p| p.adc_plan()).collect()
    }

    pub fn step_cycle(&mut self, plan: &mut ExecPlan, i: u32) {
        plan.t_end = plan.t_end.plus_ps(self.tcy_ps());
        self.tick(plan.start + u64::from(i), plan.t_end, &mut plan.req);
    }

    /// Última fase: el perro guardián, la entrada a la interrupción y los ciclos que esa entrada gasta.
    pub fn step_post(&mut self, plan: ExecPlan) -> u32 {
        let ExecPlan { start, cyc, is_sleep, req, .. } = plan;
        if req.wdt_overflow {
            if self.cpu.halted {
                self.bus.hw_set(STATUS, TO, 0);
                self.cpu.halted = false;
            } else {
                self.watchdog_reset();
            }
        }
        // la instrucción SLEEP no deja pasar una interrupción en su propio paso: la petición se atiende al despertar
        if is_sleep && self.cpu.halted {
            return cyc;
        }
        let end = self.cpu.cycles;
        if let Some(since) = self.irq_since.filter(|&since| since < end) {
            self.interrupts += 1;
            self.cpu.enter_interrupt(&mut self.bus, self.interrupt_vector);
            for p in &mut self.periph {
                p.on_interrupt();
            }
            let arrive = (since + 3).max(end + 1);
            self.cpu.set_cycles(arrive);
            // la hora al terminar cada uno de los ciclos de entrada: el último es la hora actual del núcleo
            let tcy = self.tcy_ps();
            let mut t_end = SimTime(self.cpu.time.0.saturating_sub((arrive - end) * tcy));
            for now in end + 1..=arrive {
                t_end = t_end.plus_ps(tcy);
                self.tick(now, t_end, &mut Requests::default());
            }
        }
        (self.cpu.cycles - start) as u32
    }

    /// Un ciclo con el núcleo dormido: solo cuentan el perro guardián y lo que tenga reloj propio. Al llegar la causa de despertar el oscilador tiene que volver a
    /// arrancar: el núcleo sigue dormido hasta que pasa ese tiempo.
    fn sleep_cycle(&mut self) -> u32 {
        let now = self.cpu.cycles + 1;
        self.cpu.set_cycles(now);
        let tcy_ps = self.tcy_ps();
        let mut req = Requests::default();
        for p in &mut self.periph {
            p.tick_asleep(&mut TickCx {
                bus: &mut self.bus,
                now,
                tcy_ps,
                t_end: self.cpu.time,
                req: &mut req,
                analog: &mut self.analog,
                lines: &mut self.lines,
                warn: &mut self.warnings,
                log: &mut self.events,
            });
        }
        if self.baseline && (req.wdt_overflow || req.pin_wake) {
            self.baseline_wake_reset(req.wdt_overflow);
            return 1;
        }
        if req.wdt_overflow {
            self.bus.hw_set(STATUS, TO, 0);
            self.wake_trigger();
        }
        self.note_interrupt(now);
        if self.wake_pending() {
            self.wake_trigger();
        }
        if let Some(at) = self.wake_at {
            if self.cpu.time >= at {
                self.wake_at = None;
                self.cpu.halted = false;
            }
        }
        1
    }

    /// Baseline: el perro guardián o un cambio de pin despiertan con un **reset** (DS40001239 4.6/4.7): la RAM se conserva y STATUS dice por qué.
    /// WDT: TO = 0, PD = 0; cambio de pin: GPWUF = 1, TO = 1, PD = 0.
    fn baseline_wake_reset(&mut self, wdt: bool) {
        if wdt {
            self.wdt_resets += 1;
        }
        self.reset(ResetKind::Wdt, self.fill);
        if wdt {
            self.bus.hw_set(STATUS, TO | PD, 0);
        } else {
            self.bus.hw_set(STATUS, TO | PD, TO);
            if let Some((a, b)) = self.bus.bit_of("GPWUF") {
                self.bus.hw_set(a, 1 << b, 1 << b);
            }
        }
    }

    /// Llegó una causa de despertar: si el oscilador tiene que arrancar, se anota cuándo estará listo; si no, despierta ya.
    fn wake_trigger(&mut self) {
        if self.wake_at.is_some() {
            return;
        }
        let delay = self.wake_delay_ps();
        if delay == 0 {
            self.cpu.halted = false;
        } else {
            // el retardo se cuenta desde el instante del evento, que es el inicio de este ciclo de sueño (lo que se mide en el banco es del flanco de despertar
            // al primer reloj): el núcleo tarda lo que tarde el oscilador o, como mínimo, el ciclo en que nota la causa
            let event = SimTime(self.cpu.time.0.saturating_sub(self.tcy_ps()));
            self.wake_at = Some(event.plus_ps(delay));
        }
    }
}
