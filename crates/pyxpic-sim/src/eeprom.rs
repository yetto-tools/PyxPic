//! La EEPROM de datos (DS40001291H capítulo 10; igual en el PIC16F628A).
//!
//! - **Lectura**: `RD = 1` copia `EEPROM[EEADR]` a `EEDAT` y el hardware baja `RD`. Con `EEPGD = 1` sería memoria de programa: no se modela (se avisa).
//! - **Escritura** (10.1.3): hace falta `WREN = 1` y la secuencia **55h, AAh en EECON2 y luego `WR = 1`**. Sin ella `WR` no se inicia y queda en 0. Una interrupción entre
//!   las tres escrituras la rompe. Mientras escribe, `WR` sigue en 1 y el programa no puede borrarlo.
//! - **Tiempo** (D122): `TDEW`, 5 ms típico y 6 ms máximo (`dc.eeprom_write_ms`); sigue dormido. Al terminar el byte queda escrito, baja `WR` y sube `EEIF`.
//! - **Reinicio a mitad de escritura**: `WRERR = 1` (MCLR, WDT, BOR). El datasheet **no dice qué queda en el byte**: se conserva el valor anterior y se avisa.
//! - **Desgaste** (D120): cada byte aguanta como mínimo `dc.eeprom_endurance_cycles` borrados/escrituras; pasado eso se avisa.
//! - El contenido (borrado = 0xFF) **sobrevive a los reinicios**.

use pyxpic_device::ElectricalSpec;

use crate::bus::{Bus, Path, ResetKind};
use crate::periph::{raise, Nvm, Peripheral, TickCx};
use crate::time::SimTime;

type BitRef = (u16, u8);

#[derive(Clone, Copy, Debug)]
enum Ev {
    /// Se leyó (`RD = 1`).
    Read,
    /// Se puso `WR = 1`: `None` si se acepta o el motivo si se rechaza.
    Write(SimTime, Option<&'static str>),
}

#[derive(Clone, Copy, Debug)]
struct Active {
    done_at: SimTime,
    addr: usize,
    value: u8,
}

pub struct Eeprom {
    eedat: u16,
    eeadr: u16,
    eecon1: u16,
    eecon2: u16,
    rd: BitRef,
    wr: BitRef,
    wrerr: BitRef,
    data: Vec<u8>,
    wear: Vec<u32>,
    /// 0: nada; 1: llegó 55h; 2: llegó AAh (falta WR).
    stage: u8,
    events: Vec<Ev>,
    active: Option<Active>,
    write_typ_s: f64,
    write_max_s: f64,
    endurance_min: Option<f64>,
    /// Se interrumpió una escritura al reiniciar: al terminar el reinicio se sube WRERR.
    aborted: Option<ResetKind>,
    notices: Vec<String>,
    said: Vec<String>,
}

impl Eeprom {
    /// `None` si el chip no tiene EEPROM o faltan los datos (`dc.eeprom_write_ms` con típico y máximo) y el llamador avisa.
    pub fn new(bus: &Bus, bytes: usize, electrical: Option<&ElectricalSpec>) -> Option<Eeprom> {
        let e = electrical?;
        let w = e.param("dc.eeprom_write_ms")?;
        let (typ, max) = (w.typ?, w.max?);
        // EEDAT se llama EEDATA en el PIC16F628A
        let eedat = bus.addr_of("EEDAT").or_else(|| bus.addr_of("EEDATA"))?;
        Some(Eeprom {
            eedat,
            eeadr: bus.addr_of("EEADR")?,
            eecon1: bus.addr_of("EECON1")?,
            eecon2: bus.addr_of("EECON2")?,
            rd: bus.bit_of("RD")?,
            wr: bus.bit_of("WR")?,
            wrerr: bus.bit_of("WRERR")?,
            data: vec![0xFF; bytes],
            wear: vec![0; bytes],
            stage: 0,
            events: Vec::new(),
            active: None,
            write_typ_s: typ / 1000.0,
            write_max_s: max / 1000.0,
            endurance_min: e.param("dc.eeprom_endurance_cycles").and_then(|p| p.min),
            aborted: None,
            notices: Vec::new(),
            said: Vec::new(),
        })
    }

    fn warn_once(&mut self, cx: &mut TickCx, msg: String) {
        if !self.said.contains(&msg) && cx.warn.len() < 200 {
            self.said.push(msg.clone());
            cx.warn.push(msg);
        }
    }

    fn duration_ps(&self, cx: &TickCx) -> u64 {
        let s = match cx.analog.timing {
            crate::analog::TimingProfile::Typical => self.write_typ_s,
            crate::analog::TimingProfile::WorstCase => self.write_max_s,
        };
        (s * 1e12) as u64
    }

    fn run(&mut self, cx: &mut TickCx) {
        for n in std::mem::take(&mut self.notices) {
            self.warn_once(cx, n);
        }
        if let Some(kind) = self.aborted.take() {
            if matches!(kind, ResetKind::Mclr | ResetKind::Wdt | ResetKind::Bor) {
                cx.bus.hw_set(self.wrerr.0, 1 << self.wrerr.1, 1 << self.wrerr.1);
            }
            self.warn_once(cx, "un reinicio interrumpió una escritura de la EEPROM: WRERR = 1; el datasheet no dice qué queda en el byte y el simulador conserva el valor anterior".into());
        }
        for ev in std::mem::take(&mut self.events) {
            match ev {
                Ev::Read => {
                    let addr = usize::from(cx.bus.peek(self.eeadr)) % self.data.len();
                    cx.bus.poke(self.eedat, self.data[addr]);
                    cx.bus.hw_set(self.rd.0, 1 << self.rd.1, 0);
                }
                Ev::Write(t, Some(why)) => {
                    cx.bus.hw_set(self.wr.0, 1 << self.wr.1, 0); // la escritura no se inicia y WR queda en 0
                    self.warn_once(cx, format!("WR = 1 sin iniciar la escritura: {why}"));
                    let _ = t;
                }
                Ev::Write(t, None) => {
                    let addr = usize::from(cx.bus.peek(self.eeadr)) % self.data.len();
                    let value = cx.bus.peek(self.eedat);
                    self.active = Some(Active { done_at: t.plus_ps(self.duration_ps(cx)), addr, value });
                }
            }
        }
        if let Some(a) = self.active {
            if a.done_at <= cx.t_end {
                self.active = None;
                self.data[a.addr] = a.value;
                self.wear[a.addr] += 1;
                cx.bus.hw_set(self.wr.0, 1 << self.wr.1, 0);
                raise(cx, "EEIF");
                if let Some(min) = self.endurance_min {
                    if f64::from(self.wear[a.addr]) > min {
                        self.warn_once(cx, format!("el byte {} de la EEPROM lleva {} borrados/escrituras: pasa de los {min:.0} que garantiza el datasheet (D120)", a.addr, self.wear[a.addr]));
                    }
                }
            }
        }
    }
}

impl Peripheral for Eeprom {
    fn on_write(&mut self, addr: u16, old: u8, new: u8, _path: Path, t: SimTime) {
        if addr == self.eecon2 {
            self.stage = match (new, self.stage) {
                (0x55, _) => 1,
                (0xAA, 1) => 2,
                _ => 0,
            };
        } else if addr == self.eecon1 {
            let bit = |v: u8, (_, b): BitRef| v >> b & 1 != 0;
            if bit(new, self.rd) && !bit(old, self.rd) {
                self.events.push(Ev::Read);
            }
            if bit(new, self.wr) && !bit(old, self.wr) {
                let wren = new & 0x04 != 0; // WREN: bit 2 en el PIC16F887 y en el PIC16F628A
                let eepgd = new & 0x80 != 0;
                let busy = self.active.is_some();
                let why = if eepgd {
                    Some("EEPGD = 1 (escritura de la memoria de programa: no se modela)")
                } else if !wren {
                    Some("WREN = 0")
                } else if busy {
                    Some("ya hay una escritura en curso")
                } else if self.stage != 2 {
                    Some("falta la secuencia 55h, AAh en EECON2")
                } else {
                    None
                };
                self.stage = 0;
                self.events.push(Ev::Write(t, why));
            }
        }
    }

    fn on_interrupt(&mut self) {
        if self.stage > 0 {
            self.stage = 0;
            self.notices.push("interrupción a mitad de la secuencia de escritura de la EEPROM (55h/AAh/WR): GIE debía estar en 0 (10.1.3)".into());
        }
    }

    fn tick(&mut self, cx: &mut TickCx) {
        self.run(cx);
    }

    fn tick_asleep(&mut self, cx: &mut TickCx) {
        self.run(cx);
    }

    fn reset(&mut self, kind: ResetKind) {
        self.stage = 0;
        self.events.clear();
        if self.active.take().is_some() {
            self.aborted = Some(kind);
        }
    }

    fn nvm(&mut self) -> Option<Nvm<'_>> {
        Some(Nvm { data: &mut self.data, wear: &mut self.wear })
    }
}
