//! Los módulos de captura, comparación y PWM (CCP1/ECCP1 y CCP2; DS40001291H capítulo 11).
//!
//! **PWM** (11.5), una salida (`P1M = 00` en ECCP1):
//! - Periodo `(PR2 + 1) · 4 · TOSC · prescaler`; ancho `CCPRxL:DCxB` unidades de `TOSC · prescaler`. Las dos unidades extra de resolución salen de los 2 bits de reloj internos o del
//!   preescalador, así que **los flancos caen con resolución de TOSC**, no de ciclo de instrucción.
//! - Al empezar cada periodo (TMR2 = PR2 y se borra) el pin sube (salvo con ciclo de trabajo 0) y el ciclo de trabajo **se engancha** de `CCPRxL` a `CCPRxH` (doble buffer): un cambio a mitad
//!   de periodo vale en el siguiente. Un ciclo de trabajo igual o mayor que el periodo deja el pin en alto.
//! - El pin solo es salida si su TRIS está en 0 (11.5); con TRIS = 1 el PWM corre pero no toca el pin. `CCP1M<1:0>` elige polaridad (`111x` = P1A activa en bajo).
//! - **El primer periodo empieza en el primer TMR2 = PR2**: el pin no sube antes.
//!
//! **Comparación**: cuando `TMR1 == CCPRx` sube `CCPxIF` y el pin se pone en 1 (`1000`), 0 (`1001`) o cambia (`0010`, solo CCP1); `1010` solo la bandera; `1011` evento especial: reinicia TMR1 y, en
//! CCP2, pone `GO/DONE` y arranca el ADC si está encendido.
//! **Captura**: en cada flanco de la entrada (`0100` bajada, `0101` subida, `0110` cada 4.ª, `0111` cada 16.ª) `TMR1` pasa a `CCPRx` y sube `CCPxIF`; el flanco se ve al terminar el ciclo en que ocurre.
//!
//! **PWM mejorado de ECCP1** (11.6; `P1M`, `PWM1CON`, `ECCPAS`, `PSTRCON`), cuatro salidas P1A..P1D con la polaridad de `CCP1M<1:0>` (A y C por `CCP1M1`, B y D por `CCP1M0`):
//! - `P1M = 00`: una salida; con `CCP1M<3:2> = 11` la orientación de pulsos (`PSTRCON`) elige en qué pines sale la señal (`STRA..STRD`).
//! - `P1M = 10` **medio puente**: P1A modulada y P1B complementaria; el paso de inactivo a activo de cada una se retrasa `PDC<6:0>` ciclos de instrucción (banda muerta).
//! - `P1M = 01/11` **puente completo** adelante/atrás: una salida activa fija (P1A o P1C), la opuesta modulada (P1D o P1B), las otras inactivas; el cambio de `P1M1` vale en el siguiente periodo.
//! - **Apagado automático** (`ECCPAS`): con la fuente elegida (C1, C2 o INT en bajo; es de nivel) o `ECCPASE` puesto por el programa, los pares A/C y B/D pasan a 0, a 1 o a alta impedancia según
//!   `PSSAC`/`PSSBD`, al instante. Con `PRSEN = 1` `ECCPASE` se borra solo al desaparecer la causa; si no, lo borra el programa (no mientras la causa siga). El PWM vuelve al empezar el siguiente periodo.
//! No se modela la sincronización de `STRSYNC` ni el retraso de C2 por Timer1 (`C2SYNC`).

use crate::bus::{Bus, ResetKind};
use crate::periph::{raise, Peripheral, TickCx};
use crate::time::SimTime;

type BitRef = (u16, u8);

/// El estado y los registros del PWM mejorado de ECCP1.
struct Bridge {
    pdc: [BitRef; 7],
    prsen: BitRef,
    eccpase: BitRef,
    src: [BitRef; 3],
    pssac: [BitRef; 2],
    pssbd: [BitRef; 2],
    str_: [BitRef; 4],
    c1out: Option<BitRef>,
    c2out: Option<BitRef>,
    /// El apagado está en vigor (`ECCPASE` = 1 y los pines en su estado de apagado).
    shut: bool,
    /// Se levantó el apagado: las salidas esperan al inicio del siguiente periodo.
    waiting: bool,
}

const PINS: [&str; 4] = ["P1A", "P1B", "P1C", "P1D"];

impl Bridge {
    fn new(bus: &Bus) -> Option<Bridge> {
        let b = |n: &str| bus.bit_of(n);
        Some(Bridge {
            pdc: [b("PDC0")?, b("PDC1")?, b("PDC2")?, b("PDC3")?, b("PDC4")?, b("PDC5")?, b("PDC6")?],
            prsen: b("PRSEN")?,
            eccpase: b("ECCPASE")?,
            src: [b("ECCPAS0")?, b("ECCPAS1")?, b("ECCPAS2")?],
            pssac: [b("PSSAC0")?, b("PSSAC1")?],
            pssbd: [b("PSSBD0")?, b("PSSBD1")?],
            str_: [b("STRA")?, b("STRB")?, b("STRC")?, b("STRD")?],
            c1out: b("C1OUT"),
            c2out: b("C2OUT"),
            shut: false,
            waiting: false,
        })
    }
}

pub struct Ccp {
    /// 0 = CCP1/ECCP1, 1 = CCP2.
    k: usize,
    con: u16,
    mbits: [BitRef; 4],
    dc: [BitRef; 2],
    p1m: Option<[BitRef; 2]>,
    ccpr_l: u16,
    ccpr_h: u16,
    tmr1_l: u16,
    tmr1_h: u16,
    pr2: u16,
    t2con: u16,
    /// El bit de TRIS del pin del módulo (la salida solo actúa con TRIS = 0).
    tris: Option<BitRef>,
    adc_on_special: bool,
    mode: u8,
    /// Último nivel que se escribió en el pin de salida.
    out: bool,
    prev_t1: u16,
    capture_count: u32,
    prev_in: bool,
    bridge: Option<Bridge>,
}

impl Ccp {
    /// `k` = 0 para CCP1 y 1 para CCP2; `tris` el bit de TRIS del pin del módulo.
    pub fn new(bus: &Bus, k: usize, tris: Option<BitRef>) -> Option<Ccp> {
        let n = k + 1;
        let m = |i: usize| bus.bit_of(&format!("CCP{n}M{i}"));
        Some(Ccp {
            k,
            con: bus.addr_of(&format!("CCP{n}CON"))?,
            mbits: [m(0)?, m(1)?, m(2)?, m(3)?],
            dc: [bus.bit_of(&format!("DC{n}B0"))?, bus.bit_of(&format!("DC{n}B1"))?],
            p1m: if k == 0 { bus.bit_of("P1M0").zip(bus.bit_of("P1M1")).map(|(a, b)| [a, b]) } else { None },
            ccpr_l: bus.addr_of(&format!("CCPR{n}L"))?,
            ccpr_h: bus.addr_of(&format!("CCPR{n}H"))?,
            tmr1_l: bus.addr_of("TMR1L")?,
            tmr1_h: bus.addr_of("TMR1H")?,
            pr2: bus.addr_of("PR2")?,
            t2con: bus.addr_of("T2CON")?,
            tris,
            adc_on_special: k == 1,
            mode: 0,
            out: false,
            prev_t1: 0,
            capture_count: 0,
            prev_in: false,
            bridge: if k == 0 { Bridge::new(bus) } else { None },
        })
    }

    fn bit(bus: &Bus, (a, b): BitRef) -> bool {
        bus.peek(a) >> b & 1 != 0
    }

    fn mode_bits(&self, bus: &Bus) -> u8 {
        self.mbits.iter().enumerate().fold(0u8, |acc, (i, &b)| acc | (Self::bit(bus, b) as u8) << i)
    }

    fn is_output(&self, bus: &Bus) -> bool {
        self.tris.is_none_or(|t| !Self::bit(bus, t))
    }

    fn flag(&self) -> &'static str {
        if self.k == 0 {
            "CCP1IF"
        } else {
            "CCP2IF"
        }
    }

    fn drive(&mut self, cx: &mut TickCx, at: SimTime, level: bool) {
        if self.out != level {
            self.out = level;
            if self.is_output(cx.bus) {
                cx.lines.ccp_out[self.k].push((at, level));
                cx.lines.emit(if self.k == 0 { "CCP1" } else { "CCP2" }, at, Some(level));
            }
        }
    }

    fn tmr1(&self, bus: &Bus) -> u16 {
        u16::from(bus.peek(self.tmr1_h)) << 8 | u16::from(bus.peek(self.tmr1_l))
    }

    fn ccpr(&self, bus: &Bus) -> u16 {
        u16::from(bus.peek(self.ccpr_h)) << 8 | u16::from(bus.peek(self.ccpr_l))
    }

    fn pwm(&mut self, cx: &mut TickCx, mode: u8) {
        if self.bridge.is_some() {
            self.bridge_pwm(cx, mode);
            return;
        }
        let Some(tp) = cx.req.t2_period_start else { return };
        let active_low = self.k == 0 && mode & 0b10 != 0;
        let (high, low) = (!active_low, active_low);
        let duty = u32::from(cx.bus.peek(self.ccpr_l)) << 2 | u32::from(Self::bit(cx.bus, self.dc[0])) | u32::from(Self::bit(cx.bus, self.dc[1])) << 1;
        // el ciclo de trabajo se engancha de CCPRxL a CCPRxH al empezar el periodo
        cx.bus.poke(self.ccpr_h, (duty >> 2) as u8);
        cx.lines.pwm_log.push((self.k as u8, tp, duty as u16));
        let pre = match cx.bus.peek(self.t2con) & 3 {
            0 => 1u64,
            1 => 4,
            _ => 16,
        };
        let unit_ps = cx.tcy_ps / 4 * pre;
        let period_units = 4 * (u32::from(cx.bus.peek(self.pr2)) + 1);
        if duty == 0 {
            self.drive(cx, tp, low); // con ciclo de trabajo 0 el pin no sube
        } else {
            self.drive(cx, tp, high);
            if duty < period_units {
                self.drive(cx, SimTime(tp.0 + u64::from(duty) * unit_ps), low);
            }
        }
    }

    fn pin_tris(cx: &TickCx, function: &str) -> bool {
        // `true` si el pin de esa función es salida (TRIS = 0)
        match cx.lines.pin_of(function).and_then(|(p, b)| cx.bus.bit_of(&format!("TRIS{p}{b}"))) {
            Some((a, b)) => cx.bus.peek(a) >> b & 1 == 0,
            None => true,
        }
    }

    /// El estado de apagado de cada pin (A..D): `Some(nivel)` lo maneja a ese nivel, `None` alta impedancia.
    fn shutdown_levels(&self, bus: &Bus) -> [Option<bool>; 4] {
        let br = self.bridge.as_ref().expect("puente");
        let two = |bits: [BitRef; 2]| match (Self::bit(bus, bits[1]), Self::bit(bus, bits[0])) {
            (true, _) => None,
            (false, one) => Some(one),
        };
        let (ac, bd) = (two(br.pssac), two(br.pssbd));
        [ac, bd, ac, bd]
    }

    /// El PWM mejorado: apagado automático cada ciclo y, al empezar un periodo, los flancos de las cuatro salidas con la resolución de TOSC.
    fn bridge_pwm(&mut self, cx: &mut TickCx, mode: u8) {
        let t_end = cx.t_end;
        // ---- apagado automático (de nivel)
        let (src, prsen, ase) = {
            let br = self.bridge.as_ref().expect("puente");
            let src = br.src.iter().enumerate().fold(0u8, |a, (i, &b)| a | (Self::bit(cx.bus, b) as u8) << i);
            (src, Self::bit(cx.bus, br.prsen), Self::bit(cx.bus, br.eccpase))
        };
        let c1 = self.bridge.as_ref().and_then(|b| b.c1out).is_some_and(|b| Self::bit(cx.bus, b));
        let c2 = self.bridge.as_ref().and_then(|b| b.c2out).is_some_and(|b| Self::bit(cx.bus, b));
        let int_low = cx.lines.pin_of("INT").is_some_and(|(p, b)| !cx.lines.pin_level(p, b));
        let cond = match src {
            0 => false,
            1 => c1,
            2 => c2,
            3 => c1 || c2,
            4 => int_low,
            5 => int_low || c1,
            6 => int_low || c2,
            _ => int_low || c1 || c2,
        };
        let eccpase_bit = self.bridge.as_ref().expect("puente").eccpase;
        let mut now_shut = ase;
        if cond && !ase {
            cx.bus.hw_set(eccpase_bit.0, 1 << eccpase_bit.1, 1 << eccpase_bit.1); // el evento pone ECCPASE
            now_shut = true; // y si el programa la borra mientras la causa persiste, vuelve a subir en el ciclo siguiente
        } else if ase && !cond && prsen {
            cx.bus.hw_set(eccpase_bit.0, 1 << eccpase_bit.1, 0); // reinicio automático
            now_shut = false;
        }
        let was_shut = self.bridge.as_ref().expect("puente").shut;
        if now_shut && !was_shut {
            // los pines pasan al estado de apagado al instante: lo programado por adelantado se anula
            let levels = self.shutdown_levels(cx.bus);
            for (i, f) in PINS.iter().enumerate() {
                if Self::pin_tris(cx, f) {
                    cx.lines.retract_after(f, t_end);
                    if i == 0 {
                        while cx.lines.ccp_out[0].last().is_some_and(|e| e.0 > t_end) {
                            cx.lines.ccp_out[0].pop();
                        }
                    }
                    match levels[i] {
                        Some(l) => {
                            cx.lines.set_hiz(f, false);
                            cx.lines.emit(f, t_end, Some(l));
                            if i == 0 {
                                cx.lines.ccp_out[0].push((t_end, l));
                            }
                        }
                        None => {
                            cx.lines.set_hiz(f, true);
                            cx.lines.emit(f, t_end, None);
                        }
                    }
                }
            }
        }
        let br = self.bridge.as_mut().expect("puente");
        if was_shut && !now_shut {
            br.waiting = true; // el PWM vuelve al empezar el siguiente periodo
            for f in PINS {
                cx.lines.set_hiz(f, false);
            }
        }
        br.shut = now_shut;
        let shut = now_shut;
        // ---- inicio de periodo
        if let (Some(tp), false) = (cx.req.t2_period_start, shut) {
            self.bridge.as_mut().expect("puente").waiting = false;
            self.bridge_period(cx, mode, tp);
        }
        // ---- dueños de los pines para la capa de puertos
        let p1m = self.p1m.map_or(0, |p| p.iter().enumerate().fold(0u8, |a, (i, &b)| a | (Self::bit(cx.bus, b) as u8) << i));
        let br = self.bridge.as_ref().expect("puente");
        let strs: [bool; 4] = [0, 1, 2, 3].map(|i| Self::bit(cx.bus, br.str_[i]));
        let any_str = strs.iter().any(|&b| b);
        let shut_levels = self.shutdown_levels(cx.bus);
        for (i, f) in PINS.iter().enumerate() {
            let in_use = p1m != 0 || if any_str { strs[i] } else { i == 0 };
            let released = shut && shut_levels[i].is_none();
            let level = cx.lines.out_level(f, t_end);
            let drives = in_use && Self::pin_tris(cx, f) && !released && level.is_some();
            cx.lines.own(f, if drives { level } else { None });
        }
    }

    /// Los flancos de las cuatro salidas para un periodo que empieza en `tp`.
    fn bridge_period(&mut self, cx: &mut TickCx, mode: u8, tp: SimTime) {
        let duty = u32::from(cx.bus.peek(self.ccpr_l)) << 2 | u32::from(Self::bit(cx.bus, self.dc[0])) | u32::from(Self::bit(cx.bus, self.dc[1])) << 1;
        cx.bus.poke(self.ccpr_h, (duty >> 2) as u8);
        cx.lines.pwm_log.push((0, tp, duty as u16));
        let pre = match cx.bus.peek(self.t2con) & 3 {
            0 => 1u64,
            1 => 4,
            _ => 16,
        };
        let unit_ps = cx.tcy_ps / 4 * pre;
        let period_units = 4 * (u32::from(cx.bus.peek(self.pr2)) + 1);
        let (duty_ps, period_ps) = (u64::from(duty) * unit_ps, u64::from(period_units) * unit_ps);
        let full = duty >= period_units;
        let br = self.bridge.as_ref().expect("puente");
        let td = (0..7).fold(0u64, |a, i| a | (Self::bit(cx.bus, br.pdc[i]) as u64) << i) * cx.tcy_ps;
        let strs: [bool; 4] = [0, 1, 2, 3].map(|i| Self::bit(cx.bus, br.str_[i]));
        let p1m = self.p1m.map_or(0, |p| p.iter().enumerate().fold(0u8, |a, (i, &b)| a | (Self::bit(cx.bus, b) as u8) << i));
        // (hora relativa, activo) por pin; el primer flanco de cada pin es el del inicio del periodo
        let mut ev: [Vec<(u64, bool)>; 4] = Default::default();
        let at = |on: bool| if on { Some(true) } else { None };
        let _ = at;
        let modulated = |v: &mut Vec<(u64, bool)>| {
            v.push((0, duty > 0));
            if duty > 0 && !full {
                v.push((duty_ps, false));
            }
        };
        match p1m {
            0 => {
                let any = strs.iter().any(|&b| b);
                for i in 0..4 {
                    if strs[i] || (!any && i == 0) {
                        modulated(&mut ev[i]);
                    }
                }
            }
            2 => {
                // medio puente: A modulada, B complementaria, banda muerta en cada paso a activo
                if full {
                    // al 100 % no hay transición: A solo se activa la primera vez (tras la banda muerta) y no baja entre periodos
                    let active = !(mode & 0b10 != 0);
                    if cx.lines.out_level("P1A", tp) != Some(active) {
                        ev[0].push((td, true));
                    }
                } else {
                    ev[0].push((0, false));
                    if duty > 0 && td < duty_ps {
                        ev[0].push((td, true));
                        ev[0].push((duty_ps, false));
                    }
                }
                ev[1].push((0, false));
                if !full && duty_ps + td < period_ps {
                    ev[1].push((duty_ps + td, true));
                }
            }
            1 => {
                ev[0].push((0, true));
                ev[1].push((0, false));
                ev[2].push((0, false));
                modulated(&mut ev[3]);
            }
            _ => {
                ev[0].push((0, false));
                modulated(&mut ev[1]);
                ev[2].push((0, true));
                ev[3].push((0, false));
            }
        }
        for (i, f) in PINS.iter().enumerate() {
            if ev[i].is_empty() || !Self::pin_tris(cx, f) {
                continue;
            }
            let low = mode & if i % 2 == 0 { 0b10 } else { 0b01 } != 0;
            for &(off, active) in &ev[i] {
                let level = active != low;
                let t = SimTime(tp.0 + off);
                cx.lines.emit(f, t, Some(level));
                if i == 0 && cx.lines.ccp_out[0].last().is_some_and(|e| e.1) != level {
                    cx.lines.ccp_out[0].push((t, level));
                }
            }
        }
    }

    fn compare(&mut self, cx: &mut TickCx, mode: u8) {
        let t1 = self.tmr1(cx.bus);
        if t1 == self.prev_t1 || t1 != self.ccpr(cx.bus) {
            self.prev_t1 = t1;
            return;
        }
        self.prev_t1 = t1;
        raise(cx, self.flag());
        let t = cx.t_end;
        match mode {
            0x08 => self.drive(cx, t, true),
            0x09 => self.drive(cx, t, false),
            0x02 if self.k == 0 => {
                let toggled = !self.out;
                self.drive(cx, t, toggled);
            }
            0x0B => {
                cx.bus.poke(self.tmr1_l, 0);
                cx.bus.poke(self.tmr1_h, 0);
                self.prev_t1 = 0;
                if self.adc_on_special {
                    if let Some((a, b)) = cx.bus.bit_of("ADON") {
                        if cx.bus.peek(a) >> b & 1 != 0 {
                            let (ga, gb) = cx.bus.bit_of("GO_DONE").unwrap_or((a, b));
                            cx.bus.hw_set(ga, 1 << gb, 1 << gb);
                            cx.req.adc_trigger = Some(t);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn capture(&mut self, cx: &mut TickCx, mode: u8) {
        let level = cx.lines.ccp_in_level(self.k, cx.t_end);
        let edge = if mode == 0x04 { self.prev_in && !level } else { !self.prev_in && level };
        self.prev_in = level;
        if !edge {
            return;
        }
        let every = match mode {
            0x06 => 4,
            0x07 => 16,
            _ => 1,
        };
        self.capture_count += 1;
        if self.capture_count >= every {
            self.capture_count = 0;
            let (lo, hi) = (cx.bus.peek(self.tmr1_l), cx.bus.peek(self.tmr1_h));
            cx.bus.poke(self.ccpr_l, lo);
            cx.bus.poke(self.ccpr_h, hi);
            raise(cx, self.flag());
        }
    }
}

impl Peripheral for Ccp {
    fn tick(&mut self, cx: &mut TickCx) {
        let mode = self.mode_bits(cx.bus);
        if mode != self.mode {
            // cambiar de modo reinicia el módulo (con CCPxM = 0000 se suelta el pin)
            self.mode = mode;
            self.capture_count = 0;
            self.prev_in = cx.lines.ccp_in_level(self.k, cx.t_end);
            self.prev_t1 = self.tmr1(cx.bus);
            if mode == 0 {
                self.out = false;
            }
        }
        match mode >> 2 {
            3 => self.pwm(cx, mode),
            2 => self.compare(cx, mode),
            1 => self.capture(cx, mode),
            _ if mode == 0x02 && self.k == 0 => self.compare(cx, mode),
            _ => {}
        }
        let _ = cx.bus.peek(self.con);
        // PWM o comparación con salida: el pin es del módulo mientras su TRIS lo deja salir
        if self.bridge.is_some() && mode >> 2 == 3 {
            return; // el PWM mejorado ya fijó los dueños de P1A..P1D
        }
        if let Some(br) = self.bridge.as_mut() {
            // fuera del PWM los cuatro pines vuelven al puerto y se suelta el apagado
            br.shut = false;
            br.waiting = false;
            for f in PINS {
                cx.lines.own(f, None);
                cx.lines.set_hiz(f, false);
            }
        }
        let drives = (mode >> 2 == 3 || mode >> 2 == 2 || (mode == 0x02 && self.k == 0)) && self.is_output(cx.bus);
        let level = cx.lines.ccp_out_level(self.k, cx.t_end);
        cx.lines.own(if self.k == 0 { "CCP1" } else { "CCP2" }, drives.then_some(level));
    }

    fn reset(&mut self, _kind: ResetKind) {
        self.mode = 0;
        self.out = false;
        self.capture_count = 0;
    }
}
