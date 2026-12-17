//! `Pic14Adapter`: el motor nuevo vestido con la interfaz del simulador viejo ([`pyxpic_simapi::SimApi`]), para correr con él las mismas pruebas.
//!
//! Se construye con un [`System`] ya cargado. Para que sea comparable con el simulador viejo conviene `realistic_startup = false` (sin OST/PWRT al encender):
//! [`Pic14Adapter::new`] lo desactiva. No implementa [`pyxpic_simapi::PinApi`]: los pines llegan con el modelo de pines (M3), y las pruebas que dependen de ellos
//! se quedan con el simulador viejo hasta entonces.

use pyxpic_simapi::SimApi;

use crate::system::System;

pub struct Pic14Adapter {
    pub sys: System,
}

impl Pic14Adapter {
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
