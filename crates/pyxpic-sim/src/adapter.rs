//! `Pic14Adapter`: el motor nuevo vestido con la interfaz del simulador viejo ([`pyxpic_simapi::SimApi`]), para correr con él las mismas pruebas.
//!
//! Se construye con un [`System`] ya cargado. Para que sea comparable con el simulador viejo conviene `realistic_startup = false` (sin OST/PWRT al encender):
//! [`Pic14Adapter::new`] lo desactiva. No implementa [`PinApi`] solo con la capa digital de puertos (`ports.rs`): niveles y flancos, sin el modelo eléctrico (M3).

use pyxpic_simapi::{PinApi, SimApi};

use crate::time::SimTime;

use crate::system::System;

pub struct Pic14Adapter {
    pub sys: System,
}

impl Pic14Adapter {
    /// Fuerza una interrupción entre dos instrucciones (como `Sim::interrupt` del simulador viejo).
    pub fn force_interrupt(&mut self) {
        self.sys.force_interrupt();
    }

    pub fn new(mut sys: System) -> Pic14Adapter {
        sys.realistic_startup = false;
        Pic14Adapter { sys }
    }
}

impl SimApi for Pic14Adapter {
    fn read(&self, addr: usize) -> u8 {
        self.sys.bus.peek(addr as u16)
    }

    fn write(&mut self, addr: usize, v: u8) {
        self.sys.bus.poke(addr as u16, v);
    }

    fn step(&mut self) -> bool {
        let was_asleep = self.sys.cpu.halted;
        let before = self.sys.cpu.cycles;
        self.sys.step();
        // dormido sin que nada lo despierte: no hay progreso del programa
        !(was_asleep && self.sys.cpu.halted && self.sys.cpu.cycles == before)
    }

    fn halted(&self) -> bool {
        self.sys.cpu.halted
    }

    fn cycles(&self) -> u64 {
        self.sys.cpu.cycles
    }

    fn pc(&self) -> u16 {
        self.sys.cpu.pc
    }

    fn w(&self) -> u8 {
        self.sys.cpu.w
    }
}

impl PinApi for Pic14Adapter {
    fn set_input(&mut self, port: char, bit: u8, level: Option<bool>) {
        let now = self.sys.cpu.time;
        self.sys.lines.drive_pin(port, bit, now, level);
    }

    fn schedule_input(&mut self, cycle: u64, port: char, bit: u8, level: Option<bool>) {
        let ahead = cycle.saturating_sub(self.sys.cpu.cycles);
        let at = SimTime(self.sys.cpu.time.0 + ahead * self.sys.tcy_ps());
        self.sys.lines.drive_pin(port, bit, at, level);
    }

    fn pin_level(&self, port: char, bit: u8) -> bool {
        self.sys.lines.pin_level(port, bit)
    }

    fn pin(&self, port: char, bit: u8) -> Option<bool> {
        let i = crate::lines::pin_index(port, bit);
        self.sys.lines.pin_out.get(i).and_then(|h| h.last()).and_then(|e| e.1)
    }
}
