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
//! No modelado (se avisa): puente completo, medio puente, banda muerta, apagado automático y direccionamiento del PWM de ECCP1 (`P1M ≠ 00`, `PWM1CON`, `ECCPAS`, `PSTRCON`).

use crate::bus::{Bus, ResetKind};
use crate::periph::{raise, Peripheral, TickCx};
use crate::time::SimTime;

type BitRef = (u16, u8);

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
    warned: Vec<String>,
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
            warned: Vec::new(),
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

    fn warn_once(&mut self, cx: &mut TickCx, msg: String) {
        if !self.warned.contains(&msg) && cx.warn.len() < 200 {
            self.warned.push(msg.clone());
            cx.warn.push(msg);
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
        if self.p1m.is_some_and(|p| p.iter().any(|&b| Self::bit(cx.bus, b))) {
            self.warn_once(cx, "ECCP1 con P1M ≠ 00 (puente completo o medio puente, banda muerta, apagado automático): todavía no se modela; se genera solo P1A".into());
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
