//! El mapa de datos de un PIC, construido de los archivos de `devices/<chip>/` y no de constantes del código.
//!
//! - **Direcciones**: cada dirección de datos apunta a un byte físico (los espejos de `registers.json` y la RAM común de `memory.json` comparten byte)
//!   o a nada: una dirección sin registro ni RAM **lee 0 y no guarda** lo que se le escribe, como el silicio.
//! - **Bits**: un bit no implementado (`impl` del EDC) lee 0 y no se escribe; uno de solo lectura (`r`) ignora la escritura del programa; `w` (solo
//!   escritura) lee 0; `c` solo se puede borrar y `s` solo se puede activar por software.
//! - **Reset**: cada registro vuelve a su valor de POR o de MCLR (`simregs.json`). Los bits `x` (desconocidos) y la RAM de usuario toman el relleno
//!   que se pida: [`Fill::Zero`] (para comparar con otro simulador) o [`Fill::Seeded`] (aleatorio y reproducible, lo realista).
//! - **Rutas**: toda lectura y escritura declara por dónde entra ([`Path`]) y a qué hora, y los periféricos lo ven. Así el acceso por INDF ya no se salta
//!   los efectos de un registro.

use std::collections::HashMap;

use pyxpic_device::{DevicePack, SimReg, SimRegisters};

use crate::rng::Rng;
use crate::time::SimTime;

/// Por dónde llega un acceso a memoria.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Path {
    /// La instrucción nombra el registro.
    Direct,
    /// A través de INDF y FSR.
    Indirect,
    /// Lectura de tabla (PIC18).
    TblRd,
    /// El depurador o el arnés de pruebas: no activa efectos de lectura.
    Debugger,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ResetKind {
    /// Encendido (también el brown-out): todo lo que el datasheet llama POR.
    Por,
    /// MCLR en bajo.
    Mclr,
    /// Desbordamiento del perro guardián.
    Wdt,
    Bor,
}

/// Con qué se llenan los bits que el datasheet da por desconocidos tras el encendido.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Fill {
    Zero,
    Seeded(u64),
}

/// Lo que ven y pueden cambiar los periféricos. Los métodos por omisión no hacen nada (un PIC sin periféricos).
pub trait Peripherals {
    /// El valor que lee el programa de `addr` (dirección canónica del byte). Puede reemplazar el valor guardado (el nivel de un pin, un FIFO...).
    fn on_read(&mut self, _addr: u16, _path: Path, _t: SimTime, value: u8) -> u8 {
        value
    }
    /// El programa escribió `addr`; `old` y `new` ya pasaron por las máscaras de acceso.
    fn on_write(&mut self, _addr: u16, _old: u8, _new: u8, _path: Path, _t: SimTime) {}
    fn on_clrwdt(&mut self, _t: SimTime) {}
    fn on_sleep(&mut self, _t: SimTime) {}
}

pub struct NoPeripherals;
impl Peripherals for NoPeripherals {}

#[derive(Clone, Debug)]
struct Cell {
    name: String,
    imask: u8,
    rmask: u8,
    wmask: u8,
    /// Bits que solo se pueden borrar (`c`) y bits que solo se pueden activar (`s`).
    clear_only: u8,
    set_only: u8,
    por: [u8; 8],
    mclr: [u8; 8],
}

const UNKNOWN: [u8; 8] = *b"xxxxxxxx";
const KEEP: [u8; 8] = *b"uuuuuuuu";

fn pattern(text: &str) -> [u8; 8] {
    let mut out = *b"--------";
    for (i, c) in text.bytes().take(8).enumerate() {
        out[i] = c;
    }
    out
}

fn mask_of(access: &str, chars: &str) -> u8 {
    let mut m = 0u8;
    for (i, c) in access.chars().enumerate().take(8) {
        if chars.contains(c) {
            m |= 1 << (7 - i);
        }
    }
    m
}

impl Cell {
    fn from_sim(s: &SimReg, physical: bool) -> Cell {
        let imp = s.impl_value() as u8;
        let readable = mask_of(&s.access, "nrcs");
        let writable = mask_of(&s.access, "nwcs");
        Cell {
            name: s.name.clone(),
            imask: imp,
            rmask: if physical { imp & readable } else { 0 },
            wmask: imp & writable,
            clear_only: imp & mask_of(&s.access, "c"),
            set_only: imp & mask_of(&s.access, "s"),
            por: pattern(&s.por),
            mclr: pattern(&s.mclr),
        }
    }

    fn gpr() -> Cell {
        Cell { name: "GPR".into(), imask: 0xFF, rmask: 0xFF, wmask: 0xFF, clear_only: 0, set_only: 0, por: UNKNOWN, mclr: KEEP }
    }

    /// Un registro que el EDC no describe: se deja pasar todo (y `Bus::warnings` lo avisa).
    fn open(name: &str) -> Cell {
        Cell { name: name.into(), imask: 0xFF, rmask: 0xFF, wmask: 0xFF, clear_only: 0, set_only: 0, por: UNKNOWN, mclr: KEEP }
    }

    fn apply_write(&self, old: u8, v: u8) -> u8 {
        let mut new = (old & !self.wmask) | (v & self.wmask);
        // `c`: el programa solo puede poner 0; `s`: solo puede poner 1
        new = (new & !self.clear_only) | (old & v & self.clear_only);
        new = (new & !self.set_only) | ((old | v) & self.set_only);
        new & self.imask
    }
}

#[derive(Clone, Debug)]
pub struct Bus {
    ram: Vec<u8>,
    /// Para cada dirección de datos: el byte físico, o `None` si no hay nada.
    slot: Vec<Option<u16>>,
    cells: Vec<Option<Cell>>,
    /// Nombre de registro -> dirección canónica, y nombre de bit -> (dirección canónica, número de bit). Salen de `registers.json`.
    names: HashMap<String, u16>,
    bit_names: HashMap<String, (u16, u8)>,
    pub warnings: Vec<String>,
}

impl Bus {
    /// Construye el mapa de datos del chip. `sim` es su `simregs.json`: sin él no hay valores de reset ni máscaras.
    pub fn build(pack: &DevicePack, sim: &SimRegisters) -> Result<Bus, String> {
        let data = &pack.memory.data;
        let size = (data.banks * data.bank_size) as usize;
        let mut bus = Bus { ram: vec![0; size], slot: vec![None; size], cells: vec![None; size], names: HashMap::new(), bit_names: HashMap::new(), warnings: Vec::new() };

        for r in &data.gpr {
            for a in r.start.0..=r.end.0 {
                bus.map(a as usize, a as usize, Cell::gpr());
            }
        }
        // la RAM común se ve también en las direcciones espejo
        let c = &data.common;
        if c.end.0 >= c.start.0 {
            for m in &c.mirrors {
                for i in 0..=(c.end.0 - c.start.0) {
                    let (from, to) = ((c.start.0 + i) as usize, (m.0 + i) as usize);
                    if to < size {
                        bus.slot[to] = bus.slot[from];
                    }
                }
            }
        }
        for reg in &pack.registers.registers {
            let canonical = reg.addresses[0].0 as usize;
            if canonical >= size {
                continue;
            }
            let found = sim.registers.iter().chain(sim.core_registers.iter()).filter(|s| s.name == reg.name);
            let first_here = found.clone().find(|s| s.address_value() == Some(canonical as u32));
            // registers.json y simregs.json pueden llamar distinto a un mismo registro (EEDAT frente a EEDATA): si el nombre no está, se casa por dirección
            let by_address = || sim.registers.iter().chain(sim.core_registers.iter()).find(|s| s.address_value() == Some(canonical as u32));
            let entry = first_here.or_else(|| found.clone().next()).or_else(by_address);
            let cell = match entry {
                Some(s) => Cell::from_sim(s, reg.physical),
                None => {
                    bus.warnings.push(format!("{}: no está en simregs.json; sin máscaras ni valores de reset", reg.name));
                    Cell::open(&reg.name)
                }
            };
            bus.names.entry(reg.name.clone()).or_insert(canonical as u16);
            for (i, b) in reg.bits.iter().enumerate() {
                if let Some(b) = b {
                    bus.bit_names.entry(b.clone()).or_insert((canonical as u16, i as u8));
                }
            }
            // dos registros en una misma dirección (SSPMSK/SSPADD): manda el primero, el segundo queda para los periféricos
            if bus.cells[canonical].is_none() {
                bus.cells[canonical] = Some(cell);
            }
            for a in &reg.addresses {
                let a = a.0 as usize;
                if a < size && bus.slot[a].is_none() {
                    bus.slot[a] = Some(canonical as u16);
                }
            }
        }
        bus.reset(ResetKind::Por, Fill::Zero);
        Ok(bus)
    }

    fn map(&mut self, addr: usize, canonical: usize, cell: Cell) {
        self.slot[addr] = Some(canonical as u16);
        self.cells[canonical] = Some(cell);
    }

    /// La dirección canónica de un registro por su nombre (`"TMR0"`).
    pub fn addr_of(&self, name: &str) -> Option<u16> {
        self.names.get(name).copied()
    }

    /// Dónde está un bit por su nombre (`"T0IF"` -> INTCON, bit 2).
    pub fn bit_of(&self, name: &str) -> Option<(u16, u8)> {
        self.bit_names.get(name).copied()
    }

    pub fn size(&self) -> usize {
        self.ram.len()
    }

    /// La dirección canónica (la del byte físico) de una dirección de datos.
    pub fn canonical(&self, addr: u16) -> Option<u16> {
        self.slot.get(addr as usize).copied().flatten()
    }

    /// El nombre del registro que vive en esa dirección (`"GPR"` para la RAM de usuario).
    pub fn name_of(&self, addr: u16) -> Option<&str> {
        self.canonical(addr).and_then(|c| self.cells[c as usize].as_ref()).map(|c| c.name.as_str())
    }

    /// Máscara de los bits que existen en ese registro (0 si la dirección no tiene nada).
    pub fn implemented(&self, addr: u16) -> u8 {
        self.canonical(addr).and_then(|c| self.cells[c as usize].as_ref()).map(|c| c.imask).unwrap_or(0)
    }

    /// Lo que lee el programa. Una dirección sin nada lee 0.
    pub fn read(&mut self, addr: u16, path: Path, t: SimTime, per: &mut dyn Peripherals) -> u8 {
        let Some(c) = self.canonical(addr) else { return 0 };
        let cell = self.cells[c as usize].as_ref().expect("byte sin celda");
        let v = self.ram[c as usize] & cell.rmask;
        per.on_read(c, path, t, v) & cell.imask
    }

    /// Lo que escribe el programa: pasa por las máscaras de acceso y luego lo ven los periféricos.
    pub fn write(&mut self, addr: u16, v: u8, path: Path, t: SimTime, per: &mut dyn Peripherals) {
        let Some(c) = self.canonical(addr) else { return };
        let cell = self.cells[c as usize].as_ref().expect("byte sin celda");
        let old = self.ram[c as usize];
        let new = cell.apply_write(old, v);
        self.ram[c as usize] = new;
        per.on_write(c, old, new, path, t);
    }

    /// Escribe `v` en los bits de `mask` como lo haría el hardware (ignora el acceso de software: TO y PD de STATUS, banderas de interrupción...).
    pub fn hw_set(&mut self, addr: u16, mask: u8, v: u8) {
        if let Some(c) = self.canonical(addr) {
            let imask = self.cells[c as usize].as_ref().map(|x| x.imask).unwrap_or(0xFF);
            let m = mask & imask;
            self.ram[c as usize] = (self.ram[c as usize] & !m) | (v & m);
        }
    }

    /// El byte guardado, sin máscaras ni efectos (para el arnés de pruebas y el depurador).
    pub fn peek(&self, addr: u16) -> u8 {
        self.canonical(addr).map(|c| self.ram[c as usize]).unwrap_or(0)
    }

    /// Escribe el byte guardado sin máscaras de acceso ni efectos.
    pub fn poke(&mut self, addr: u16, v: u8) {
        if let Some(c) = self.canonical(addr) {
            self.ram[c as usize] = v;
        }
    }

    /// Reinicia según el tipo de reset. En POR/BOR la RAM de usuario y los bits `x` toman `fill`; en MCLR/WDT la RAM de usuario no cambia
    /// (el datasheet lo da por desconocido solo tras el encendido) y los bits `u` y `q` tampoco: los resuelve el núcleo o el periférico.
    pub fn reset(&mut self, kind: ResetKind, fill: Fill) {
        let por = matches!(kind, ResetKind::Por | ResetKind::Bor);
        let mut rng = match fill {
            Fill::Seeded(seed) => Some(Rng::stream(seed, 1)),
            Fill::Zero => None,
        };
        for a in 0..self.ram.len() {
            let Some(cell) = &self.cells[a] else { continue };
            let pat = if por { cell.por } else { cell.mclr };
            let old = self.ram[a];
            let mut v = 0u8;
            for (i, &c) in pat.iter().enumerate() {
                let bit = 7 - i as u32;
                let b = match c {
                    b'0' | b'-' => false,
                    b'1' => true,
                    b'u' | b'q' => old >> bit & 1 == 1,
                    // `x`: desconocido
                    _ => rng.as_mut().map(|r| r.next_bit()).unwrap_or(false),
                };
                v |= (b as u8) << bit;
            }
            // RAM de usuario: tras MCLR/WDT conserva lo que tenía
            self.ram[a] = if cell.name == "GPR" && !por { old } else { v & cell.imask };
        }
    }
}
