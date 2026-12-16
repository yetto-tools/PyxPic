//! El chip entero: el núcleo, el bus y los periféricos, con el reparto de interrupciones.
//!
//! **Interrupciones** (DS40001291H sección 14.4): una bandera con su habilitación (y PEIE si la bandera no está en INTCON) y GIE piden la interrupción. Se
//! acepta al terminar la primera instrucción que acaba después del ciclo en que apareció la petición, y el vector se alcanza 3 ciclos después de ese
//! ciclo, sea la instrucción de uno o de dos ciclos (como el simulador de MPLAB). Las fuentes salen de `peripherals.json`, no de una lista del código.

use pyxpic_device::{DevicePack, SimRegisters};

use crate::bus::{Bus, Fill, Path, Peripherals, ResetKind};
use crate::core::midrange14::{Cpu, INTCON};
use crate::periph::{Peripheral, TickCx, Timer0, Timer1, Timer2};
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
}

pub struct System {
    pub cpu: Cpu,
    pub bus: Bus,
    periph: Vec<Box<dyn Peripheral>>,
    sources: Vec<Source>,
    gie: (u16, u8),
    peie: (u16, u8),
    irq_since: Option<u64>,
    interrupt_vector: u16,
    /// Cada bandera de temporizador que se levantó y el ciclo (los primeros 4096).
    pub events: Vec<(&'static str, u64)>,
}

impl System {
    pub fn new(pack: &DevicePack, sim: &SimRegisters, fill: Fill) -> Result<System, String> {
        let mut bus = Bus::build(pack, sim)?;
        let mut cpu = Cpu::new(pack.memory.program.words as usize);
        cpu.reset(&mut bus, ResetKind::Por, fill);
        let mut periph: Vec<Box<dyn Peripheral>> = Vec::new();
        if let Some(t) = Timer0::new(&bus) {
            periph.push(Box::new(t));
        }
        if let Some(t) = Timer1::new(&bus) {
            periph.push(Box::new(t));
        }
        if let Some(t) = Timer2::new(&bus) {
            periph.push(Box::new(t));
        }
        let mut sources = Vec::new();
        for per in &pack.peripherals.peripherals {
            for i in &per.interrupts {
                if let (Some(flag), Some(enable)) = (bus.bit_of(&i.flag), bus.bit_of(&i.enable)) {
                    sources.push(Source { flag, enable, needs_peie: flag.0 != INTCON });
                }
            }
        }
        let gie = bus.bit_of("GIE").ok_or("el chip no tiene GIE")?;
        let peie = bus.bit_of("PEIE").ok_or("el chip no tiene PEIE")?;
        Ok(System { cpu, bus, periph, sources, gie, peie, irq_since: None, interrupt_vector: pack.memory.program.interrupt_vector.0 as u16, events: Vec::new() })
    }

    pub fn reset(&mut self, kind: ResetKind, fill: Fill) {
        self.cpu.reset(&mut self.bus, kind, fill);
        for p in &mut self.periph {
            p.reset(kind);
        }
        self.irq_since = None;
    }

    fn bit(&self, (a, b): (u16, u8)) -> bool {
        self.bus.peek(a) >> b & 1 != 0
    }

    /// ¿Hay una interrupción que atender ahora?
    pub fn interrupt_pending(&self) -> bool {
        if !self.bit(self.gie) {
            return false;
        }
        let peie = self.bit(self.peie);
        self.sources.iter().any(|s| (!s.needs_peie || peie) && self.bit(s.flag) && self.bit(s.enable))
    }

    fn tick(&mut self, now: u64) {
        for p in &mut self.periph {
            p.tick(&mut TickCx { bus: &mut self.bus, now, log: &mut self.events });
        }
        let pending = self.interrupt_pending();
        self.irq_since = if pending { self.irq_since.or(Some(now)) } else { None };
    }

    /// Ejecuta una instrucción (y la entrada a la interrupción si corresponde). Devuelve los ciclos que pasaron; 0 si el núcleo duerme.
    pub fn step(&mut self) -> u32 {
        if self.cpu.halted {
            return 0;
        }
        let start = self.cpu.cycles;
        let cyc = self.cpu.step(&mut self.bus, &mut Dispatch(&mut self.periph));
        for i in 1..=cyc as u64 {
            self.tick(start + i);
        }
        let end = self.cpu.cycles;
        if let Some(since) = self.irq_since.filter(|&since| since < end) {
            self.cpu.enter_interrupt(&mut self.bus, self.interrupt_vector);
            let arrive = (since + 3).max(end + 1);
            self.cpu.set_cycles(arrive);
            for now in end + 1..=arrive {
                self.tick(now);
            }
        }
        (self.cpu.cycles - start) as u32
    }
}
