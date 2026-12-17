//! Los comparadores analógicos, la referencia de tensión CVREF, la referencia fija de 0,6 V y el latch SR (DS40001291H capítulo 8).
//!
//! - **Salida** (8.2, tabla 8-1): `CxOUT = (V+ > V-) ^ CxPOL`. `V+` es el pin `CxIN+` o, con `CxR = 1`, `CxVREF` (CVREF si `CxRSEL = 1`, la referencia fija si no); `V-` es uno de los cuatro
//!   pines `C12INn-`. Con el comparador apagado la salida es 0.
//! - **Errores reales** (tabla 17-7): un **offset de entrada** (±5 mV típico, ±10 mV máximo; por `ErrorProfile`), el **tiempo de respuesta** (150/600 ns bajando, 200/1000 ns subiendo) y
//!   el **modo común** (de 0 a VDD − 1,5 V: fuera de él la salida no es de fiar y se avisa). Al encender, la polarización puede dar una salida inválida ~1 µs (nota de la figura 8-5): la salida se
//!   mantiene mientras tanto.
//! - **Interrupción** (8.4): `CxIF` sube por el **flanco del desajuste** entre dos latches (uno se actualiza al **leer o escribir** `CMxCON0`, el otro en cada ciclo). Mientras el desajuste dura no sube otra
//!   vez; se rearma leyendo `CMxCON0` o volviendo la salida a su estado anterior. No sube en cada cambio.
//! - **CVREF** (8.10, ecuación 8-1): `VRR = 1`: `VR/24 · VLADDER`; `VRR = 0`: `VLADDER/4 + VR · VLADDER/32`; la escalera va de VSS a VDD (`VRSS = 0`) o de VREF- a VREF+. Está encendida con `VREN` o si
//!   `C1RSEL`/`C2RSEL` la eligen (8.10.7); apagada vale 0. Tarda `cvref.settling_us` en asentarse tras un cambio.
//! - **Referencia fija** (8.10.5): 0,6 V nominal (0,5 a 0,7). Se habilita con `FVREN` **y está siempre activa mientras el HFINTOSC funciona**; tarda `fvr.settling_us` en asentarse.
//! - **Latch SR** (8.9): lo pone `C1OUT` (con `C1SEN`) o un pulso `PULSS`, lo borra `C2OUT` (con `C2REN`) o `PULSR`; el borrado manda. `SR0`/`SR1` eligen si el pin lleva el latch.
//!
//! Los canales 14 (CVREF) y 15 (referencia fija) del ADC leen estas tensiones (`Lines::cvref_v` y `fvr_v`).
//! No modelado (se avisa): sincronizar `C2OUT` con Timer1, usar `C2OUT` como compuerta de Timer1, la salida de CVREF al pin RA2 (`VROE`).

use pyxpic_device::{DevicePack, ElectricalSpec};

use crate::analog::{ErrorProfile, TimingProfile};
use crate::bus::{Bus, Path, ResetKind};
use crate::periph::{raise, Peripheral, TickCx};
use crate::rng::Rng;
use crate::time::SimTime;

type BitRef = (u16, u8);

#[derive(Clone, Copy, Debug)]
struct Spec {
    vos_max_mv: f64,
    fall_typ_ns: f64,
    fall_max_ns: f64,
    rise_typ_ns: f64,
    rise_max_ns: f64,
    vcm_below_vdd: f64,
    bias_us: f64,
    cvref_settle_us: f64,
    fvr: (f64, f64, f64),
    fvr_settle: (f64, f64),
}

impl Spec {
    fn from(e: &ElectricalSpec) -> Option<Spec> {
        let p = |k: &str| e.param(k);
        Some(Spec {
            vos_max_mv: p("cmp.vos_mv")?.max?,
            fall_typ_ns: p("cmp.trt_fall_ns")?.typ?,
            fall_max_ns: p("cmp.trt_fall_ns")?.max?,
            rise_typ_ns: p("cmp.trt_rise_ns")?.typ?,
            rise_max_ns: p("cmp.trt_rise_ns")?.max?,
            vcm_below_vdd: p("cmp.vcm_max_below_vdd_v")?.max?,
            bias_us: p("cmp.bias_settling_us")?.typ?,
            cvref_settle_us: p("cvref.settling_us")?.max?,
            fvr: (p("fvr.vout_v")?.min?, p("fvr.vout_v")?.typ?, p("fvr.vout_v")?.max?),
            fvr_settle: (p("fvr.settling_us")?.typ?, p("fvr.settling_us")?.max?),
        })
    }
}

/// Un comparador.
struct Cmp {
    k: usize,
    con: u16,
    on: BitRef,
    out: BitRef,
    oe: BitRef,
    pol: BitRef,
    r: BitRef,
    ch: [BitRef; 2],
    rsel: BitRef,
    mirror: BitRef,
    flag: &'static str,
    /// Canal de AnalogEnv del pin CxIN+ y de los cuatro C12INn-.
    pos_pin: Option<usize>,
    neg_pins: [Option<usize>; 4],
    out_tris: Option<BitRef>,
    // estado
    cur: bool,
    pending: Option<(bool, SimTime)>,
    cfg: (bool, u8, bool, bool),
    stable_at: SimTime,
    latch_read: bool,
    mismatch: bool,
    out_level: bool,
}

/// Un valor que cambia con un asentamiento (CVREF y la referencia fija).
#[derive(Default, Clone, Copy)]
struct Settling {
    applied: f64,
    target: f64,
    until: Option<SimTime>,
}

impl Settling {
    fn drive(&mut self, target: f64, now: SimTime, settle_ps: u64) {
        if (target - self.target).abs() > 1e-12 {
            self.target = target;
            self.until = Some(now.plus_ps(settle_ps));
        }
        if self.until.is_some_and(|t| now >= t) {
            self.applied = self.target;
            self.until = None;
        }
    }
}

pub struct Comparators {
    cmps: Vec<Cmp>,
    vrcon: u16,
    srcon: u16,
    cm2con1: u16,
    vr: [BitRef; 4],
    vrr: BitRef,
    vrss: BitRef,
    vroe: BitRef,
    vren: BitRef,
    fvren: BitRef,
    c1sen: BitRef,
    c2ren: BitRef,
    pulss: BitRef,
    pulsr: BitRef,
    sr: [BitRef; 2],
    t1gss: Option<BitRef>,
    c2sync: Option<BitRef>,
    hts: Option<BitRef>,
    spec: Spec,
    cvref: Settling,
    fvr: Settling,
    latch_q: bool,
    pulse_set: bool,
    pulse_reset: bool,
    offsets: [f64; 2],
    fvr_draw: Option<f64>,
    events: Vec<(usize, SimTime)>,
    said: Vec<String>,
}

/// Los canales de AnalogEnv de un pin: su función `ANn`.
fn analog_channel(pin: &pyxpic_device::Pin) -> Option<usize> {
    pin.functions.iter().find_map(|f| f.strip_prefix("AN")?.parse().ok())
}

impl Comparators {
    pub fn new(bus: &Bus, pack: &DevicePack, electrical: Option<&ElectricalSpec>) -> Option<Comparators> {
        let spec = Spec::from(electrical?)?;
        let pins = &pack.pins.packages.first()?.pins;
        let chan = |function: &str| pins.iter().find(|p| p.functions.iter().any(|f| f == function)).and_then(analog_channel);
        let tris_of = |function: &str| {
            let p = pins.iter().find(|p| p.functions.iter().any(|f| f == function))?;
            bus.bit_of(&format!("TRIS{}{}", p.port.as_deref()?, p.bit?))
        };
        let neg_pins = [chan("C12IN0-"), chan("C12IN1-"), chan("C12IN2-"), chan("C12IN3-")];
        let mut cmps = Vec::new();
        for k in 0..2usize {
            let n = k + 1;
            let b = |name: &str| bus.bit_of(name);
            cmps.push(Cmp {
                k,
                con: bus.addr_of(&format!("CM{n}CON0"))?,
                on: b(&format!("C{n}ON"))?,
                out: b(&format!("C{n}OUT"))?,
                oe: b(&format!("C{n}OE"))?,
                pol: b(&format!("C{n}POL"))?,
                r: b(&format!("C{n}R"))?,
                ch: [b(&format!("C{n}CH0"))?, b(&format!("C{n}CH1"))?],
                rsel: b(&format!("C{n}RSEL"))?,
                mirror: b(&format!("MC{n}OUT"))?,
                flag: if k == 0 { "C1IF" } else { "C2IF" },
                pos_pin: chan(&format!("C{n}IN+")),
                neg_pins,
                out_tris: tris_of(&format!("C{n}OUT")),
                cur: false,
                pending: None,
                cfg: (false, 0, false, false),
                stable_at: SimTime::ZERO,
                latch_read: false,
                mismatch: false,
                out_level: false,
            });
        }
        Some(Comparators {
            cmps,
            vrcon: bus.addr_of("VRCON")?,
            srcon: bus.addr_of("SRCON")?,
            cm2con1: bus.addr_of("CM2CON1")?,
            vr: [bus.bit_of("VR0")?, bus.bit_of("VR1")?, bus.bit_of("VR2")?, bus.bit_of("VR3")?],
            vrr: bus.bit_of("VRR")?,
            vrss: bus.bit_of("VRSS")?,
            vroe: bus.bit_of("VROE")?,
            vren: bus.bit_of("VREN")?,
            fvren: bus.bit_of("FVREN")?,
            c1sen: bus.bit_of("C1SEN")?,
            c2ren: bus.bit_of("C2REN")?,
            pulss: bus.bit_of("PULSS")?,
            pulsr: bus.bit_of("PULSR")?,
            sr: [bus.bit_of("SR0")?, bus.bit_of("SR1")?],
            t1gss: bus.bit_of("T1GSS"),
            c2sync: bus.bit_of("C2SYNC"),
            hts: bus.bit_of("HTS"),
            spec,
            cvref: Settling::default(),
            fvr: Settling::default(),
            latch_q: false,
            pulse_set: false,
            pulse_reset: false,
            offsets: [0.0; 2],
            fvr_draw: None,
            events: Vec::new(),
            said: Vec::new(),
        })
    }

    fn bit(bus: &Bus, (a, b): BitRef) -> bool {
        bus.peek(a) >> b & 1 != 0
    }

    fn warn_once(&mut self, cx: &mut TickCx, msg: String) {
        if !self.said.contains(&msg) && cx.warn.len() < 200 {
            self.said.push(msg.clone());
            cx.warn.push(msg);
        }
    }

    /// Los errores del perfil: offset de cada comparador (V) y tensión de la referencia fija.
    fn draw(&mut self, profile: ErrorProfile) {
        let s = self.spec;
        match profile {
            ErrorProfile::Ideal | ErrorProfile::Typical => {
                self.offsets = [0.0; 2];
                self.fvr_draw = Some(s.fvr.1);
            }
            ErrorProfile::WorstCase => {
                self.offsets = [s.vos_max_mv / 1000.0; 2];
                self.fvr_draw = Some(s.fvr.0);
            }
            ErrorProfile::Sampled(seed) => {
                let mut r = Rng::stream(seed, 0xC0);
                self.offsets = [(r.next_f64() * 2.0 - 1.0) * s.vos_max_mv / 1000.0, (r.next_f64() * 2.0 - 1.0) * s.vos_max_mv / 1000.0];
                self.fvr_draw = Some(s.fvr.0 + r.next_f64() * (s.fvr.2 - s.fvr.0));
            }
        }
    }

    fn cvref_fraction(&self, bus: &Bus) -> f64 {
        let vr = self.vr.iter().enumerate().fold(0u32, |acc, (i, &b)| acc | (Self::bit(bus, b) as u32) << i) as f64;
        if Self::bit(bus, self.vrr) {
            vr / 24.0
        } else {
            0.25 + vr / 32.0
        }
    }

    fn run(&mut self, cx: &mut TickCx) {
        if self.fvr_draw.is_none() {
            self.draw(cx.analog.adc_errors);
        }
        let s = self.spec;
        let vdd = cx.analog.vdd;
        let cycle_start = SimTime(cx.t_end.0.saturating_sub(cx.tcy_ps));
        let worst = cx.analog.timing == TimingProfile::WorstCase;

        // ---- CVREF y referencia fija
        let ladder_on = Self::bit(cx.bus, self.vren) || self.cmps.iter().any(|c| Self::bit(cx.bus, c.rsel));
        let (hi, lo) = if Self::bit(cx.bus, self.vrss) { (cx.analog.vref_plus, if Self::bit(cx.bus, self.vroe) { 0.0 } else { cx.analog.vref_minus }) } else { (vdd, 0.0) };
        let cvref_target = if ladder_on { lo + self.cvref_fraction(cx.bus) * (hi - lo) } else { 0.0 };
        self.cvref.drive(cvref_target, cx.t_end, (s.cvref_settle_us * 1e6) as u64);
        let hf_active = self.hts.is_some_and(|b| Self::bit(cx.bus, b));
        let fvr_on = Self::bit(cx.bus, self.fvren) || hf_active;
        let fvr_target = if fvr_on { self.fvr_draw.unwrap_or(s.fvr.1) } else { 0.0 };
        self.fvr.drive(fvr_target, cx.t_end, ((if worst { s.fvr_settle.1 } else { s.fvr_settle.0 }) * 1e6) as u64);
        cx.lines.cvref_v = self.cvref.applied;
        cx.lines.fvr_v = self.fvr.applied;
        if Self::bit(cx.bus, self.vroe) {
            self.warn_once(cx, "VROE = 1 (CVREF al pin RA2): todavía no se modela la salida de CVREF por el pin".into());
        }

        // ---- lecturas y escrituras de CMxCON0: rearman el latch del desajuste
        for (k, _t) in std::mem::take(&mut self.events) {
            self.cmps[k].latch_read = self.cmps[k].cur;
        }

        // ---- cada comparador
        let (mut outs, mut out_pins) = ([false; 2], [false; 2]);
        for i in 0..2 {
            let on = Self::bit(cx.bus, self.cmps[i].on);
            let ch = Self::bit(cx.bus, self.cmps[i].ch[0]) as u8 | (Self::bit(cx.bus, self.cmps[i].ch[1]) as u8) << 1;
            let r = Self::bit(cx.bus, self.cmps[i].r);
            let rsel = Self::bit(cx.bus, self.cmps[i].rsel);
            let cfg = (on, ch, r, rsel);
            if cfg != self.cmps[i].cfg {
                if on {
                    // encender o reconfigurar: la polarización tarda en asentarse y la salida no es de fiar
                    self.cmps[i].stable_at = cx.t_end.plus_ps((s.bias_us * 1e6) as u64);
                }
                self.cmps[i].cfg = cfg;
            }
            let pol = Self::bit(cx.bus, self.cmps[i].pol);
            let target = if !on {
                false
            } else {
                let vp = if r {
                    if rsel {
                        self.cvref.applied
                    } else {
                        self.fvr.applied
                    }
                } else {
                    self.input(cx, self.cmps[i].pos_pin, &format!("C{}IN+", i + 1))
                };
                let vn = self.input(cx, self.cmps[i].neg_pins[usize::from(ch)], &format!("C12IN{ch}-"));
                let max_cm = vdd - s.vcm_below_vdd;
                if !(0.0..=max_cm).contains(&vp) || !(0.0..=max_cm).contains(&vn) {
                    self.warn_once(
                        cx,
                        format!(
                            "comparador C{}: una entrada ({vp:.2} V / {vn:.2} V) está fuera del modo común (0 a VDD − {:.1} V = {max_cm:.2} V): la salida no es de fiar (CM02)",
                            i + 1,
                            s.vcm_below_vdd
                        ),
                    );
                }
                (vp + self.offsets[i] > vn) ^ pol
            };
            let c = &mut self.cmps[i];
            if cx.t_end >= c.stable_at {
                match c.pending {
                    Some((lvl, _)) if lvl == target => {}
                    _ if target == c.cur => c.pending = None,
                    _ => {
                        let ns = if target {
                            if worst {
                                s.rise_max_ns
                            } else {
                                s.rise_typ_ns
                            }
                        } else if worst {
                            s.fall_max_ns
                        } else {
                            s.fall_typ_ns
                        };
                        c.pending = Some((target, cycle_start.plus_ps((ns * 1000.0) as u64)));
                    }
                }
                if let Some((lvl, at)) = c.pending {
                    if cx.t_end >= at {
                        c.cur = lvl;
                        c.pending = None;
                    }
                }
            }
            outs[i] = c.cur;
            Self::set(cx.bus, c.out, c.cur);
            Self::set(cx.bus, c.mirror, c.cur);
        }

        // ---- interrupción: el flanco del desajuste, no cada cambio
        for c in &mut self.cmps {
            let mismatch = c.latch_read != c.cur;
            if mismatch && !c.mismatch {
                raise(cx, c.flag);
            }
            c.mismatch = mismatch;
        }

        // ---- latch SR
        let set_in = Self::bit(cx.bus, self.c1sen) && outs[0];
        let reset_in = Self::bit(cx.bus, self.c2ren) && outs[1];
        if Self::bit(cx.bus, self.c2sync.unwrap_or((self.srcon, 0))) && self.c2sync.is_some() && Self::bit(cx.bus, self.c2ren) {
            self.warn_once(cx, "C2SYNC con C2REN: la sincronización de C2OUT con Timer1 no se modela".into());
        }
        if self.t1gss.is_some_and(|b| !Self::bit(cx.bus, b)) {
            self.warn_once(cx, "T1GSS = 0 (C2OUT como compuerta de Timer1): todavía no se modela".into());
        }
        if reset_in || self.pulse_reset {
            self.latch_q = false;
        } else if set_in || self.pulse_set {
            self.latch_q = true;
        }
        self.pulse_set = false;
        self.pulse_reset = false;
        // PULSS y PULSR se borran solas (R/S)
        for b in [self.pulss, self.pulsr] {
            Self::set(cx.bus, b, false);
        }

        // ---- pines de salida
        for i in 0..2 {
            let c = &mut self.cmps[i];
            let sr_pin = Self::bit(cx.bus, self.sr[i]);
            out_pins[i] = if sr_pin { self.latch_q } else { outs[i] };
            let enabled = Self::bit(cx.bus, c.oe) && Self::bit(cx.bus, c.on) && c.out_tris.is_none_or(|t| !Self::bit(cx.bus, t));
            if enabled && out_pins[i] != c.out_level {
                cx.lines.cmp_out[i].push((cx.t_end, out_pins[i]));
                cx.lines.emit(if i == 0 { "C1OUT" } else { "C2OUT" }, cx.t_end, Some(out_pins[i]));
            }
            if enabled {
                c.out_level = out_pins[i];
            }
            cx.lines.own(if i == 0 { "C1OUT" } else { "C2OUT" }, enabled.then_some(out_pins[i]));
        }
    }

    fn set(bus: &mut Bus, (a, b): BitRef, on: bool) {
        bus.hw_set(a, 1 << b, if on { 1 << b } else { 0 });
    }

    /// La tensión de un pin analógico (0 V y un aviso si no hay nada conectado o el pin está en digital).
    fn input(&mut self, cx: &mut TickCx, channel: Option<usize>, name: &str) -> f64 {
        let Some(ch) = channel else {
            self.warn_once(cx, format!("{name}: el chip no tiene ese pin"));
            return 0.0;
        };
        if let Some(bit) = cx.bus.bit_of(&format!("ANS{ch}")) {
            if !Self::bit(cx.bus, bit) {
                self.warn_once(cx, format!("{name} (AN{ch}) con ANS{ch} = 0: el pin es digital; para usarlo en un comparador hay que ponerlo analógico (8.2.2)"));
            }
        }
        match cx.analog.input(ch) {
            Some(i) => i.volts,
            None => {
                self.warn_once(cx, format!("{name} (AN{ch}) sin señal conectada: se lee 0 V"));
                0.0
            }
        }
    }
}

impl Peripheral for Comparators {
    fn on_read(&mut self, addr: u16, path: Path, t: SimTime, value: u8) -> u8 {
        if path != Path::Debugger {
            if let Some(c) = self.cmps.iter().find(|c| c.con == addr) {
                self.events.push((c.k, t));
            }
        }
        value
    }

    fn on_write(&mut self, addr: u16, old: u8, new: u8, _path: Path, t: SimTime) {
        // toda escritura incluye una lectura al principio del ciclo (8.4, nota 1)
        if let Some(c) = self.cmps.iter().find(|c| c.con == addr) {
            self.events.push((c.k, t));
        }
        if addr == self.srcon {
            let (a, b) = (self.pulss, self.pulsr);
            if new >> a.1 & 1 != 0 && old >> a.1 & 1 == 0 {
                self.pulse_set = true;
            }
            if new >> b.1 & 1 != 0 && old >> b.1 & 1 == 0 {
                self.pulse_reset = true;
            }
        }
        let _ = (self.vrcon, self.cm2con1);
    }

    fn tick(&mut self, cx: &mut TickCx) {
        self.run(cx);
    }

    fn tick_asleep(&mut self, cx: &mut TickCx) {
        // el comparador sigue activo durmiendo (8.5) y puede despertar al núcleo
        self.run(cx);
    }

    fn reset(&mut self, _kind: ResetKind) {
        for c in &mut self.cmps {
            c.cur = false;
            c.pending = None;
            c.cfg = (false, 0, false, false);
            c.latch_read = false;
            c.mismatch = false;
            c.out_level = false;
        }
        self.cvref = Settling::default();
        self.fvr = Settling::default();
        self.latch_q = false;
        self.pulse_set = false;
        self.pulse_reset = false;
        self.events.clear();
    }
}
