//! El convertidor analógico-digital de 10 bits (DS40001291H capítulo 9), con el modelo físico que da el datasheet.
//!
//! - **Muestreo** (9.3, figura 9-4, ecuación 9-1): el condensador `CHOLD` se carga por `RIC + RSS + Rs` con constante `τ = CHOLD·(RIC + RSS + Rs)`. Al cambiar de
//!   canal arranca con la tensión que tenía (**no se descarga entre conversiones**), de modo que una adquisición corta deja pasar parte de la tensión del canal anterior.
//! - **Conversión** (tabla 17-11, figura 9-2 p.101): empieza `TGO = TOSC/2` después del Q4 de la instrucción que pone `GO/DONE` (más un TCY con el reloj RC), dura
//!   `11·TAD`, y al terminar `TAD11` se carga `ADRES`, baja `GO/DONE` y sube `ADIF`. El programa puede leer `ADRES` en el TCY siguiente.
//! - **Reloj** (`ADCS`): FOSC/2, /8, /32 o el oscilador RC interno (≈4 µs a 5 V y ≈6 µs a 2,5 V), que sigue convirtiendo dormido.
//! - **Errores** (tabla 17-10): offset, ganancia, INL (`ErrorProfile`).
//! - **Avisos** en `System::warnings`: `TAD` fuera de límites, adquisición menor de la que pide la ecuación 9-1, `GO` con el ADC apagado, canal con el pin digital, canal sin
//!   señal, referencia por debajo del mínimo.
//!
//! Los canales internos (CVREF, referencia fija de 0,6 V) todavía no se modelan: leen 0 V y se avisa.

use pyxpic_device::ElectricalSpec;

use crate::analog::ErrorProfile;
use crate::bus::{Bus, Path, ResetKind};
use crate::periph::{raise, Peripheral, TickCx};
use crate::rng::Rng;
use crate::time::SimTime;

type BitRef = (u16, u8);

/// Valores del datasheet que usa el ADC, leídos de `electrical.json`.
#[derive(Clone, Copy, Debug)]
struct Params {
    tad_tosc_min_us: f64,
    tad_tosc_max_us: f64,
    tad_fullref_min_us: f64,
    rc_5v_us: f64,
    rc_2v5_us: f64,
    tcnv_tad: f64,
    tgo_tosc: f64,
    tamp_us: f64,
    tcoff_us_per_c: f64,
    chold_f: f64,
    ric_ohm: f64,
    rss_5v_ohm: f64,
    rss_2v_ohm: f64,
    eoff: (f64, f64, f64),
    egn_max: f64,
    eil_max: f64,
    vref_min_v: f64,
}

impl Params {
    fn from(e: &ElectricalSpec) -> Option<Params> {
        let p = |k: &str| e.param(k);
        let typ = |k: &str| p(k).and_then(|x| x.typ);
        let max = |k: &str| p(k).and_then(|x| x.max);
        let min = |k: &str| p(k).and_then(|x| x.min);
        Some(Params {
            tad_tosc_min_us: min("adc.tad_tosc_us")?,
            tad_tosc_max_us: max("adc.tad_tosc_us")?,
            tad_fullref_min_us: min("adc.tad_tosc_fullref_us")?,
            rc_5v_us: typ("adc.tad_rc_vdd5v_us")?,
            rc_2v5_us: typ("adc.tad_rc_vdd2v5_us")?,
            tcnv_tad: typ("adc.tcnv_tad")?,
            tgo_tosc: typ("adc.tgo_tosc")?,
            tamp_us: typ("adc.tamp_eq_us")?,
            tcoff_us_per_c: typ("adc.tcoff_us_per_c")?,
            chold_f: typ("adc.chold_pf")? * 1e-12,
            ric_ohm: max("adc.ric_kohm")? * 1e3,
            rss_5v_ohm: typ("adc.rss_kohm_5v")? * 1e3,
            rss_2v_ohm: typ("adc.rss_kohm_2v")? * 1e3,
            eoff: (min("adc.eoff_lsb")?, typ("adc.eoff_lsb")?, max("adc.eoff_lsb")?),
            egn_max: max("adc.egn_lsb")?,
            eil_max: max("adc.eil_lsb")?,
            vref_min_v: min("adc.vref_min_v")?,
        })
    }

    /// Resistencia del interruptor de muestreo según VDD (figura 9-4): crece al bajar la tensión.
    fn rss(&self, vdd: f64) -> f64 {
        (self.rss_5v_ohm + (5.0 - vdd) * (self.rss_2v_ohm - self.rss_5v_ohm) / 3.0).max(1_000.0)
    }

    fn tau(&self, vdd: f64, source_ohms: f64) -> f64 {
        self.chold_f * (self.ric_ohm + self.rss(vdd) + source_ohms)
    }

    /// Periodo del oscilador RC del ADC según VDD (típico a 5,0 V y a 2,5 V, interpolado).
    fn rc_tad_us(&self, vdd: f64) -> f64 {
        let v = vdd.clamp(2.5, 5.0);
        self.rc_5v_us + (5.0 - v) * (self.rc_2v5_us - self.rc_5v_us) / 2.5
    }

    /// Los términos de error en LSb para el perfil pedido: (offset, ganancia a fondo de escala, amplitud de INL, fase de INL).
    fn errors(&self, profile: ErrorProfile) -> (f64, f64, f64, f64) {
        match profile {
            ErrorProfile::Ideal => (0.0, 0.0, 0.0, 0.0),
            ErrorProfile::Typical => (self.eoff.1, 0.0, 0.0, 0.0),
            ErrorProfile::WorstCase => (self.eoff.2, self.egn_max, self.eil_max, std::f64::consts::FRAC_PI_2),
            ErrorProfile::Sampled(seed) => {
                let mut r = Rng::stream(seed, 0xADC);
                let offset = self.eoff.0 + r.next_f64() * (self.eoff.2 - self.eoff.0);
                let gain = (r.next_f64() * 2.0 - 1.0) * self.egn_max;
                let inl = r.next_f64() * self.eil_max;
                (offset, gain, inl, r.next_f64() * std::f64::consts::TAU)
            }
        }
    }
}

/// El interruptor de muestreo y el condensador de retención (CHOLD, RIC, RSS) para quien integre la red alrededor del ADC.
#[derive(Clone, Copy, Debug)]
pub struct SamplingSwitch(Params);

impl SamplingSwitch {
    pub fn from_spec(e: &ElectricalSpec) -> Option<SamplingSwitch> {
        Params::from(e).map(SamplingSwitch)
    }

    /// El condensador de retención (F).
    pub fn chold_f(&self) -> f64 {
        self.0.chold_f
    }

    /// RIC + RSS a esa VDD (Ω): lo que hay entre el pin y CHOLD con el interruptor cerrado.
    pub fn ohms(&self, vdd: f64) -> f64 {
        self.0.ric_ohm + self.0.rss(vdd)
    }
}

impl Ev {
    fn time(&self) -> SimTime {
        match *self {
            Ev::On(t, _) | Ev::Chs(t, _) | Ev::GoSet(t) | Ev::GoClear(t) => t,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Ev {
    On(SimTime, bool),
    Chs(SimTime, u8),
    GoSet(SimTime),
    GoClear(SimTime),
}

#[derive(Clone, Copy, Debug)]
struct Conv {
    start: SimTime,
    tad_ps: f64,
    tgo_ps: f64,
    done_at: SimTime,
    /// Tensión que quedó en CHOLD al cerrarse el interruptor de muestreo.
    sampled: f64,
    rc_clock: bool,
}

pub struct Adc {
    on: BitRef,
    go: BitRef,
    chs: Vec<BitRef>,
    adcs: Vec<BitRef>,
    adfm: BitRef,
    vcfg0: Option<BitRef>,
    vcfg1: Option<BitRef>,
    adresh: u16,
    adresl: u16,
    adcon0: u16,
    /// ANSx de cada canal analógico, en el orden del canal.
    ans: Vec<Option<BitRef>>,
    params: Params,
    events: Vec<Ev>,
    /// Canal seleccionado y si el ADC está encendido.
    channel: u8,
    powered: bool,
    /// El interruptor de muestreo está cerrado sobre `channel` desde esa hora (`None`: abierto, convirtiendo o ADC apagado).
    acq: Option<(u8, SimTime)>,
    v_hold: f64,
    conv: Option<Conv>,
    /// Las referencias que tuvo el convertidor en cada ciclo de la conversión en curso: el SAR decide cada bit contra la que hay en su instante.
    ref_trace: Vec<(SimTime, f64, f64)>,
    /// El módulo se apagó durante SLEEP (9.2.4): ADON sigue en 1 pero no muestrea; vuelve a adquirir al despertar.
    needs_reacquire: bool,
    /// Pasó al menos un ciclo dormido desde que se apagó el módulo (el ciclo de la propia instrucción SLEEP no cuenta).
    slept: bool,
    /// Aviso que `on_sleep` no puede emitir (no ve `warn`): sale en el próximo ciclo.
    notice: Option<String>,
    adie: Option<BitRef>,
    said: Vec<String>,
}

impl Adc {
    /// `None` si el chip no tiene ADC o `electrical.json` no trae los datos que hacen falta (el llamador avisa).
    pub fn new(bus: &Bus, electrical: Option<&ElectricalSpec>) -> Option<Adc> {
        let params = Params::from(electrical?)?;
        let chs = (0..4).filter_map(|i| bus.bit_of(&format!("CHS{i}"))).collect::<Vec<_>>();
        let adcs = (0..2).filter_map(|i| bus.bit_of(&format!("ADCS{i}"))).collect::<Vec<_>>();
        if chs.len() != 4 || adcs.len() != 2 {
            return None;
        }
        let ans = (0..14).map(|n| bus.bit_of(&format!("ANS{n}"))).collect();
        Some(Adc {
            on: bus.bit_of("ADON")?,
            go: bus.bit_of("GO_DONE")?,
            chs,
            adcs,
            adfm: bus.bit_of("ADFM")?,
            vcfg0: bus.bit_of("VCFG0"),
            vcfg1: bus.bit_of("VCFG1"),
            adresh: bus.addr_of("ADRESH")?,
            adresl: bus.addr_of("ADRESL")?,
            adcon0: bus.addr_of("ADCON0")?,
            ans,
            params,
            events: Vec::new(),
            channel: 0,
            powered: false,
            acq: None,
            v_hold: 0.0,
            conv: None,
            ref_trace: Vec::new(),
            needs_reacquire: false,
            slept: false,
            notice: None,
            adie: bus.bit_of("ADIE"),
            said: Vec::new(),
        })
    }

    fn bit(bus: &Bus, (a, b): BitRef) -> bool {
        bus.peek(a) >> b & 1 != 0
    }

    fn field(bus: &Bus, bits: &[BitRef]) -> u8 {
        bits.iter().enumerate().fold(0u8, |acc, (i, &b)| acc | (Self::bit(bus, b) as u8) << i)
    }

    fn warn_once(&mut self, cx: &mut TickCx, msg: String) {
        if !self.said.contains(&msg) && cx.warn.len() < 200 {
            self.said.push(msg.clone());
            cx.warn.push(msg);
        }
    }

    /// La fuente del canal: (tensión, resistencia serie). Un canal sin nada conectado o interno se lee como 0 V y se avisa.
    fn source(&mut self, cx: &mut TickCx, channel: u8) -> (f64, f64) {
        if usize::from(channel) >= self.ans.len() {
            // los canales internos: 14 = CVREF y 15 = la referencia fija de 0,6 V (los pone el módulo de comparadores); salen de una fuente interna, sin resistencia serie
            let (v, name) = match channel {
                14 => (cx.lines.cvref_v, "CVREF"),
                15 => (cx.lines.fvr_v, "referencia fija de 0,6 V"),
                _ => (0.0, "canal interno desconocido"),
            };
            if v == 0.0 {
                self.warn_once(cx, format!("canal {channel} del ADC ({name}): vale 0 V porque la referencia no está habilitada (VREN/C1RSEL/C2RSEL para CVREF; FVREN o HFINTOSC para la fija)"));
            }
            return (v, 0.0);
        }
        if let Some(bit) = self.ans[usize::from(channel)] {
            if !Self::bit(cx.bus, bit) {
                self.warn_once(cx, format!("canal {channel} del ADC elegido con ANS{channel} = 0: el pin es digital y su buffer de entrada conduce (DS40001291H 9.1.1)"));
            }
        }
        match cx.analog.input(usize::from(channel)) {
            Some(i) => (i.volts, i.source_ohms),
            None => {
                self.warn_once(cx, format!("canal {channel} del ADC sin señal conectada: se lee 0 V (el modelo de pines llega con la red analógica)"));
                (0.0, 0.0)
            }
        }
    }

    /// Carga CHOLD hasta `until` con la fuente del canal que estaba conectado.
    fn settle(&mut self, cx: &mut TickCx, until: SimTime) {
        let Some((channel, since)) = self.acq else { return };
        if cx.analog.net_channel(usize::from(channel)) {
            // la red integra CHOLD con el circuito de ese pin (condensadores externos incluidos)
            self.acq = Some((channel, until));
            return;
        }
        let dt = until.0.saturating_sub(since.0) as f64 * 1e-12;
        let (v, rs) = self.source(cx, channel);
        let tau = self.params.tau(cx.analog.vdd, rs);
        self.v_hold = v + (self.v_hold - v) * (-dt / tau).exp();
        self.acq = Some((channel, until));
    }

    fn references(&self, cx: &TickCx) -> (f64, f64) {
        let hi = if self.vcfg0.is_some_and(|b| Self::bit(cx.bus, b)) { cx.analog.vref_plus } else { cx.analog.vdd };
        let lo = if self.vcfg1.is_some_and(|b| Self::bit(cx.bus, b)) { cx.analog.vref_minus } else { 0.0 };
        (hi, lo)
    }

    /// El periodo del reloj del ADC con ADCS y la frecuencia actuales, en picosegundos.
    fn tad_ps(&self, cx: &TickCx) -> f64 {
        let tosc = cx.tcy_ps as f64 / 4.0;
        match Self::field(cx.bus, &self.adcs) {
            0 => 2.0 * tosc,
            1 => 8.0 * tosc,
            2 => 32.0 * tosc,
            _ => self.params.rc_tad_us(cx.analog.vdd) * 1e6,
        }
    }

    fn start_conversion(&mut self, cx: &mut TickCx, t: SimTime) {
        let p = self.params;
        // el tiempo que el condensador estuvo conectado antes de GO, comparado con lo que pide la ecuación 9-1
        let acquired_s = self.acq.map(|(_, since)| t.0.saturating_sub(since.0) as f64 * 1e-12).unwrap_or(0.0);
        self.settle(cx, t);
        // en una red, CHOLD se soltó de ella en la hora de GO (la red parte el tramo ahí): lo que trae `v_hold` es lo que había en ese instante (cargas residuales, condensadores
        // externos, fuente de alta impedancia); solo el disparo del CCP (que nace dentro del tick) se entera hasta un ciclo tarde
        let net = cx.analog.net_channel(usize::from(self.channel)) && self.acq.is_some();
        let (_, rs) = self.source(cx, self.channel);
        let vdd = cx.analog.vdd;
        let n = 10.0;
        let tc = -p.tau(vdd, rs) * (1.0 / (2f64.powf(n + 1.0) - 1.0)).ln();
        let required_s = p.tamp_us * 1e-6 + tc + p.tcoff_us_per_c * 1e-6 * (cx.analog.chip_temp_c() - 25.0).max(0.0);
        if net {
            let (hi, lo) = self.references(cx);
            let lsb = (hi - lo).max(1e-9) / 1024.0;
            if let Some(i) = cx.analog.input(usize::from(self.channel)) {
                if (self.v_hold - i.volts).abs() > 0.5 * lsb {
                    self.warn_once(
                        cx,
                        format!(
                            "ADC[acq]: en el canal {} CHOLD está a {:.3} V y la fuente a {:.3} V al ordenar GO (adquisición de {:.2} µs, fuente de {:.0} Ω): la conversión no llega a ½ LSb ({:.1} mV)",
                            self.channel,
                            self.v_hold,
                            i.volts,
                            acquired_s * 1e6,
                            rs,
                            0.5 * lsb * 1e3
                        ),
                    );
                }
            }
        } else if acquired_s < required_s {
            self.warn_once(
                cx,
                format!(
                    "adquisición de {:.2} µs en el canal {} con {:.0} Ω de fuente: la ecuación 9-1 pide {:.2} µs; el condensador de muestreo no llega a 1/2 LSb",
                    acquired_s * 1e6,
                    self.channel,
                    rs,
                    required_s * 1e6
                ),
            );
        }
        let rc_clock = Self::field(cx.bus, &self.adcs) == 3;
        let tosc = cx.tcy_ps as f64 / 4.0;
        let tad_ps = self.tad_ps(cx);
        let (hi, lo) = self.references(cx);
        if !rc_clock {
            let tad_us = tad_ps / 1e6;
            let min = if hi - lo >= 3.0 { p.tad_tosc_min_us } else { p.tad_fullref_min_us };
            if tad_us < min || tad_us > p.tad_tosc_max_us {
                self.warn_once(cx, format!("TAD de {tad_us:.2} µs: el datasheet exige {min:.1} a {:.1} µs (AD130, tabla 17-11)", p.tad_tosc_max_us));
            }
        }
        let floating = (self.vcfg0.is_some_and(|b| Self::bit(cx.bus, b)) && cx.analog.vref_floating.0) || (self.vcfg1.is_some_and(|b| Self::bit(cx.bus, b)) && cx.analog.vref_floating.1);
        if floating {
            self.warn_once(cx, "ADC[ref]: la referencia externa elegida (VREF+/VREF−) no tiene nada que la ate a un nivel: la conversión no tiene validez garantizada".into());
        }
        if hi - lo < p.vref_min_v {
            self.warn_once(cx, format!("referencia del ADC de {:.2} V: el mínimo para la precisión especificada es {:.1} V (AD06)", hi - lo, p.vref_min_v));
        }
        let tgo = p.tgo_tosc * tosc + if rc_clock { cx.tcy_ps as f64 } else { 0.0 };
        let done_ps = t.0 as f64 + tgo + p.tcnv_tad * tad_ps;
        self.ref_trace.clear();
        self.ref_trace.push((t, hi, lo));
        self.conv = Some(Conv { start: t, tad_ps, tgo_ps: tgo, done_at: SimTime(done_ps.ceil() as u64), sampled: self.v_hold, rc_clock });
        self.acq = None; // el muestreo se detiene
    }

    /// Las referencias efectivas de la conversión: el SAR decide el bit k (de MSB a LSB) a `tgo + k·TAD` contra la referencia de ese instante y pesa 2⁻ᵏ; con la referencia
    /// quieta sale la misma, y con rizado en VDD el bit más significativo manda.
    fn effective_refs(&self, cx: &TickCx, conv: &Conv) -> (f64, f64) {
        let now = self.references(cx);
        let at = |t: f64| {
            let i = self.ref_trace.partition_point(|e| e.0 .0 as f64 <= t);
            self.ref_trace.get(i.saturating_sub(1)).map_or(now, |e| (e.1, e.2))
        };
        let (mut hi, mut lo, mut w_sum) = (0.0, 0.0, 0.0);
        for k in 1..=10 {
            let w = 0.5f64.powi(k);
            let (h, l) = at(conv.start.0 as f64 + conv.tgo_ps + f64::from(k) * conv.tad_ps);
            hi += w * h;
            lo += w * l;
            w_sum += w;
        }
        (hi / w_sum, lo / w_sum)
    }

    fn code(&self, cx: &TickCx, volts: f64, refs: (f64, f64)) -> u16 {
        let (hi, lo) = refs;
        let span = (hi - lo).max(1e-9);
        let ideal = ((volts - lo) / span * 1024.0).clamp(0.0, 1024.0);
        let (offset, gain, inl, phase) = self.params.errors(cx.analog.adc_errors);
        let x = ideal / 1024.0;
        let real = ideal + offset + gain * x + inl * (std::f64::consts::TAU * x + phase).sin();
        real.floor().clamp(0.0, 1023.0) as u16
    }

    fn finish(&mut self, cx: &mut TickCx, conv: Conv, asleep: bool) {
        let refs = self.effective_refs(cx, &conv);
        let v = self.code(cx, conv.sampled, refs);
        let (hi, lo) = if Self::bit(cx.bus, self.adfm) { ((v >> 8) as u8, v as u8) } else { ((v >> 2) as u8, ((v & 3) << 6) as u8) };
        cx.bus.poke(self.adresh, hi);
        cx.bus.poke(self.adresl, lo);
        cx.bus.hw_set(self.go.0, 1 << self.go.1, 0);
        raise(cx, "ADIF");
        self.conv = None;
        // el condensador no se descarga: el muestreo sigue desde la tensión que tenía
        if asleep && !self.adie.is_some_and(|b| Self::bit(cx.bus, b)) {
            // dormido y sin interrupción del ADC: el módulo se apaga al terminar (ADON sigue en 1), 9.2.4
            self.needs_reacquire = true;
        } else if Self::bit(cx.bus, self.on) {
            self.acq = Some((self.channel, conv.done_at));
        }
    }

    fn run(&mut self, cx: &mut TickCx, asleep: bool) {
        if cx.analog.adc_net {
            // la red es la dueña de CHOLD mientras está conectado a uno de sus canales
            self.v_hold = cx.analog.v_hold;
        }
        self.run_inner(cx, asleep);
        if self.conv.is_some() {
            let (hi, lo) = self.references(cx);
            self.ref_trace.push((cx.t_end, hi, lo));
        }
        if cx.analog.adc_net {
            cx.analog.v_hold = self.v_hold;
            cx.analog.adc_sampling = self.acq.map(|(c, _)| usize::from(c)).filter(|c| cx.analog.net_channel(*c));
        }
    }

    fn run_inner(&mut self, cx: &mut TickCx, asleep: bool) {
        if let Some(m) = self.notice.take() {
            self.warn_once(cx, m);
        }
        if asleep {
            self.slept = true;
        }
        if !asleep && self.slept && self.needs_reacquire && self.powered && self.conv.is_none() {
            // despertó: el módulo vuelve a muestrear desde ahora
            self.needs_reacquire = false;
            self.slept = false;
            self.acq = Some((self.channel, cx.t_end));
        }
        if let Some(t) = cx.req.adc_trigger.take() {
            // el evento especial del CCP2 pone GO/DONE (lo hizo el módulo CCP) y empieza la conversión si el ADC está encendido
            if Self::bit(cx.bus, self.on) {
                self.events.push(Ev::GoSet(t));
            }
        }
        // un evento fechado después de este ciclo (escritura de una instrucción de varios ciclos) espera al ciclo que lo contiene: la red aún no llegó a esa hora
        let (now, later): (Vec<Ev>, Vec<Ev>) = std::mem::take(&mut self.events).into_iter().partition(|e| e.time() <= cx.t_end);
        self.events = later;
        for ev in now {
            match ev {
                Ev::On(t, true) => {
                    self.powered = true;
                    if self.conv.is_none() {
                        self.acq = Some((self.channel, t));
                    }
                }
                Ev::On(t, false) => {
                    self.settle(cx, t);
                    self.powered = false;
                    self.acq = None;
                    self.conv = None;
                }
                Ev::Chs(t, n) => {
                    if self.powered && self.conv.is_none() {
                        self.settle(cx, t);
                        self.acq = Some((n, t));
                    }
                    self.channel = n;
                }
                Ev::GoSet(t) => {
                    if !self.powered {
                        self.warn_once(cx, "GO/DONE puesto con el ADC apagado (ADON = 0): falta ADC.start()".into());
                    } else if self.conv.is_none() {
                        self.start_conversion(cx, t);
                    }
                }
                Ev::GoClear(t) => {
                    if self.conv.take().is_some() && self.powered {
                        // se aborta sin actualizar el resultado; hace falta un retardo de 2 TAD antes de que la adquisición se reanude solo (9.2.3, p.102)
                        let tad_ps = self.tad_ps(cx);
                        self.acq = Some((self.channel, t.plus_ps((2.0 * tad_ps) as u64)));
                    }
                }
            }
        }
        if let Some(conv) = self.conv {
            // dormido solo avanza la conversión con el reloj RC (9.2); con otro reloj se queda sin reloj y se aborta
            if asleep && !conv.rc_clock {
                return;
            }
            if conv.done_at <= cx.t_end {
                self.finish(cx, conv, asleep);
            }
        }
    }
}

impl Peripheral for Adc {
    fn on_write(&mut self, addr: u16, old: u8, new: u8, _path: Path, t: SimTime) {
        if addr != self.adcon0 {
            return;
        }
        let bit = |v: u8, (_, b): BitRef| v >> b & 1 != 0;
        if bit(old, self.on) != bit(new, self.on) {
            self.events.push(Ev::On(t, bit(new, self.on)));
        }
        let ch = |v: u8| self.chs.iter().enumerate().fold(0u8, |acc, (i, &(_, b))| acc | (v >> b & 1) << i);
        if ch(old) != ch(new) {
            self.events.push(Ev::Chs(t, ch(new)));
        }
        match (bit(old, self.go), bit(new, self.go)) {
            (false, true) => self.events.push(Ev::GoSet(t)),
            (true, false) => self.events.push(Ev::GoClear(t)),
            _ => {}
        }
    }

    /// Las conexiones de CHOLD que salen de las escrituras en cola: ADON y CHS conectan el canal, GO lo suelta (la conversión usa lo muestreado) y el fin de la conversión
    /// lo vuelve a conectar.
    fn adc_plan(&self) -> Vec<(SimTime, Option<usize>)> {
        let mut out = Vec::new();
        let (mut powered, mut ch, mut conv_end) = (self.powered, self.channel, self.conv.map(|c| c.done_at));
        for ev in &self.events {
            if let Some(d) = conv_end.filter(|d| *d <= ev.time()) {
                out.push((d, Some(usize::from(ch))));
                conv_end = None;
            }
            match *ev {
                Ev::On(t, true) => {
                    powered = true;
                    if conv_end.is_none() {
                        out.push((t, Some(usize::from(ch))));
                    }
                }
                Ev::On(t, false) => {
                    powered = false;
                    conv_end = None;
                    out.push((t, None));
                }
                Ev::Chs(t, n) => {
                    if powered && conv_end.is_none() {
                        out.push((t, Some(usize::from(n))));
                    }
                    ch = n;
                }
                Ev::GoSet(t) => {
                    if powered && conv_end.is_none() {
                        out.push((t, None));
                        conv_end = Some(SimTime(u64::MAX));
                    }
                }
                Ev::GoClear(t) => {
                    if powered && conv_end.take().is_some() {
                        out.push((t, None));
                    }
                }
            }
        }
        if let Some(d) = conv_end.filter(|d| d.0 != u64::MAX) {
            out.push((d, Some(usize::from(ch))));
        }
        out.sort_by_key(|e| e.0);
        out
    }

    fn on_sleep(&mut self, _t: SimTime) {
        // 9.2.4: con un reloj que no es FRC, SLEEP aborta la conversión y apaga el módulo (ADON sigue en 1); ADRES conserva el valor anterior
        if self.conv.is_some_and(|c| !c.rc_clock) {
            self.conv = None;
            self.events.clear();
            self.notice = Some("SLEEP con una conversión en curso y un reloj que no es FRC: se aborta (9.2.4). El datasheet no dice en qué estado queda GO/DONE; el simulador lo deja en 1 (pendiente de medir en el chip, prueba T22)".into());
        }
        if self.conv.is_none() {
            self.acq = None;
            self.needs_reacquire = self.powered;
        }
    }

    fn tick(&mut self, cx: &mut TickCx) {
        self.run(cx, false);
    }

    fn tick_asleep(&mut self, cx: &mut TickCx) {
        self.run(cx, true);
    }

    fn reset(&mut self, kind: ResetKind) {
        self.events.clear();
        self.conv = None;
        self.acq = None;
        self.powered = false;
        self.channel = 0;
        if matches!(kind, ResetKind::Por | ResetKind::Bor) {
            self.v_hold = 0.0;
        }
    }
}
