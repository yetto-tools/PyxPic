//! Núcleo de gama media clásica (PIC12F6xx/PIC16Fxxx, 35 instrucciones de 14 bits), DS40001291H sección 2 y 15.
//!
//! Es una implementación independiente de `pyxpic-pic14::sim` (no usa su decodificador): se compara con ella en `pyxpic-sim-conformance`.
//!
//! **Tiempo.** Un ciclo de instrucción son cuatro ciclos de reloj Q1..Q4 (`tcy = 4 · tosc`). La instrucción lee su operando en Q2 y escribe el resultado en
//! Q4; cada acceso al bus lleva esa hora, así un periférico distingue una lectura de una escritura del mismo ciclo (lectura-modificación-escritura de un puerto).
//! Una instrucción que cambia el PC (salto, retorno, salto por PCL, o un salto condicional que salta) dura dos ciclos: el segundo es un NOP.
//!
//! **Particularidades del silicio que ya aplica** (no del simulador viejo):
//! - TO y PD de STATUS son de solo lectura para el programa (DS40001291H p.30).
//! - Una instrucción que cambia C, DC o Z y tiene STATUS por destino **no escribe** esos tres bits: ganan las banderas de la instrucción.
//!   `CLRF STATUS` deja `000u u1uu` (p.30). MOVWF, SWAPF, BCF y BSF sí pueden escribirlos.
//! - Una dirección sin registro ni RAM lee 0 y no guarda; un bit no implementado lee 0.
//! - La escritura a INDF cuando FSR apunta a INDF no hace nada y la lectura da 0.

use crate::bus::{Bus, Fill, Path, Peripherals, ResetKind};
use crate::rng::Rng;
use crate::time::SimTime;

pub const PCL: u16 = 0x02;
pub const STATUS: u16 = 0x03;
pub const FSR: u16 = 0x04;
pub const PCLATH: u16 = 0x0A;
pub const INTCON: u16 = 0x0B;

pub const C: u8 = 0x01;
pub const DC: u8 = 0x02;
pub const Z: u8 = 0x04;
pub const PD: u8 = 0x08;
pub const TO: u8 = 0x10;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Dest {
    W,
    F,
}

/// Las instrucciones. Una palabra que no es ninguna (`Invalid`) se ejecuta como NOP.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Addwf(u8, Dest),
    Andwf(u8, Dest),
    Clrf(u8),
    Clrw,
    Comf(u8, Dest),
    Decf(u8, Dest),
    Decfsz(u8, Dest),
    Incf(u8, Dest),
    Incfsz(u8, Dest),
    Iorwf(u8, Dest),
    Movf(u8, Dest),
    Movwf(u8),
    Nop,
    Rlf(u8, Dest),
    Rrf(u8, Dest),
    Subwf(u8, Dest),
    Swapf(u8, Dest),
    Xorwf(u8, Dest),
    Bcf(u8, u8),
    Bsf(u8, u8),
    Btfsc(u8, u8),
    Btfss(u8, u8),
    Addlw(u8),
    Andlw(u8),
    Call(u16),
    Clrwdt,
    Goto(u16),
    Iorlw(u8),
    Movlw(u8),
    Retfie,
    Retlw(u8),
    Return,
    Sleep,
    Sublw(u8),
    Xorlw(u8),
    /// Solo baseline: `OPTION` (carga W en OPTION_REG) y `TRIS f` (carga W en el TRIS de `f`).
    Option,
    Tris(u8),
    Invalid,
}

/// Decodifica una palabra de 14 bits (mapa de opcodes, DS40001291H tabla 15-2).
pub fn decode(w: u16) -> Op {
    if w > 0x3FFF {
        return Op::Invalid;
    }
    let f = (w & 0x7F) as u8;
    let d = if w & 0x80 != 0 { Dest::F } else { Dest::W };
    let k = (w & 0xFF) as u8;
    let b = ((w >> 7) & 7) as u8;
    match w >> 12 {
        0 => match w {
            0x0008 => Op::Return,
            0x0009 => Op::Retfie,
            0x0063 => Op::Sleep,
            0x0064 => Op::Clrwdt,
            _ if w & 0x3F9F == 0 => Op::Nop,
            _ if w & 0x3F80 == 0x0100 => Op::Clrw,
            _ if w & 0x3F80 == 0x0180 => Op::Clrf(f),
            _ if w & 0x3F80 == 0x0080 => Op::Movwf(f),
            _ => match (w >> 8) & 0xF {
                0x2 => Op::Subwf(f, d),
                0x3 => Op::Decf(f, d),
                0x4 => Op::Iorwf(f, d),
                0x5 => Op::Andwf(f, d),
                0x6 => Op::Xorwf(f, d),
                0x7 => Op::Addwf(f, d),
                0x8 => Op::Movf(f, d),
                0x9 => Op::Comf(f, d),
                0xA => Op::Incf(f, d),
                0xB => Op::Decfsz(f, d),
                0xC => Op::Rrf(f, d),
                0xD => Op::Rlf(f, d),
                0xE => Op::Swapf(f, d),
                0xF => Op::Incfsz(f, d),
                _ => Op::Invalid,
            },
        },
        1 => match (w >> 10) & 3 {
            0 => Op::Bcf(f, b),
            1 => Op::Bsf(f, b),
            2 => Op::Btfsc(f, b),
            _ => Op::Btfss(f, b),
        },
        2 => {
            if w & 0x0800 == 0 {
                Op::Call(w & 0x7FF)
            } else {
                Op::Goto(w & 0x7FF)
            }
        }
        _ => match (w >> 8) & 0xF {
            0x0..=0x3 => Op::Movlw(k),
            0x4..=0x7 => Op::Retlw(k),
            0x8 => Op::Iorlw(k),
            0x9 => Op::Andlw(k),
            0xA => Op::Xorlw(k),
            0xB => Op::Invalid,
            0xC | 0xD => Op::Sublw(k),
            _ => Op::Addlw(k),
        },
    }
}

/// Lo que una instrucción hace a las banderas C, DC y Z (para saber si escribe esos bits de STATUS cuando es el destino).
pub(super) fn affects_flags(op: Op) -> bool {
    use Op::*;
    matches!(op, Addwf(..) | Andwf(..) | Clrf(_) | Comf(..) | Decf(..) | Incf(..) | Iorwf(..) | Movf(..) | Rlf(..) | Rrf(..) | Subwf(..) | Xorwf(..))
}

pub struct Cpu {
    pub w: u8,
    /// Dirección de la instrucción en curso (al leer PCL el programa ve la siguiente, como en el silicio).
    pub pc: u16,
    pub(super) stack: [u16; 8],
    pub(super) sp: u8,
    pub(super) flash: Vec<u16>,
    pub(super) pc_mask: u16,
    /// Núcleo baseline (palabra de 12 bits, pila de 2, sin interrupciones): `step` ejecuta `core::baseline12`.
    pub(super) baseline: bool,
    pub cycles: u64,
    /// Hora al comenzar la próxima instrucción.
    pub time: SimTime,
    /// Periodo del reloj del oscilador en picosegundos (Tcy = 4 · tosc).
    pub tosc_ps: u64,
    pub halted: bool,
    pub(super) pcl_write: Option<u16>,
}

pub(super) struct Cx<'a> {
    pub(super) bus: &'a mut Bus,
    pub(super) per: &'a mut dyn Peripherals,
    /// Hora del Q2 y del Q4 del ciclo en curso.
    pub(super) t_read: SimTime,
    pub(super) t_write: SimTime,
}

impl Cpu {
    /// `program_words`: tamaño de la memoria de programa (la dirección se envuelve a ese tamaño, redondeado a potencia de 2).
    pub fn new(program_words: usize) -> Cpu {
        let size = program_words.next_power_of_two().max(1);
        Cpu {
            w: 0,
            pc: 0,
            stack: [0; 8],
            sp: 0,
            flash: vec![0x3FFF; size], // la flash borrada lee 0x3FFF (ADDLW 0xFF)
            pc_mask: (size - 1) as u16,
            baseline: false,
            cycles: 0,
            time: SimTime::ZERO,
            tosc_ps: 250_000, // 4 MHz
            halted: false,
            pcl_write: None,
        }
    }

    /// Un núcleo baseline (PIC10F2xx, PIC12F5xx): el reset empieza en la última palabra y la memoria borrada lee 0xFFF.
    pub fn new_baseline(program_words: usize) -> Cpu {
        let mut c = Cpu::new(program_words);
        c.baseline = true;
        c.flash.iter_mut().for_each(|w| *w = 0xFFF);
        c
    }

    pub fn set_fosc_hz(&mut self, hz: u64) {
        self.tosc_ps = (1_000_000_000_000u64 / hz.max(1)).max(1);
    }

    pub fn load(&mut self, addr: usize, words: &[u16]) {
        for (i, w) in words.iter().enumerate() {
            let a = addr + i;
            if a < self.flash.len() {
                self.flash[a] = *w & if self.baseline { 0xFFF } else { 0x3FFF };
            }
        }
    }

    /// La palabra de programa en `addr` (para el depurador y las pruebas).
    pub fn fetch_word(&self, addr: u16) -> u16 {
        self.flash[(addr & self.pc_mask) as usize]
    }

    pub fn flash_len(&self) -> usize {
        self.flash.len()
    }

    /// Reinicia el núcleo y el bus. El PC y la pila vuelven a cero; W y el contenido de la pila quedan desconocidos tras el encendido.
    pub fn reset(&mut self, bus: &mut Bus, kind: ResetKind, fill: Fill) {
        bus.reset(kind, fill);
        self.pc = if self.baseline { self.pc_mask } else { 0 };
        self.sp = 0;
        self.halted = false;
        self.pcl_write = None;
        if matches!(kind, ResetKind::Por | ResetKind::Bor) {
            match fill {
                Fill::Zero => {
                    self.w = 0;
                    self.stack = [0; 8];
                }
                Fill::Seeded(seed) => {
                    self.w = Rng::stream(seed, 2).next_u8();
                    let mut r = Rng::stream(seed, 3);
                    for s in &mut self.stack {
                        *s = (r.next_u64() as u16) & self.pc_mask;
                    }
                }
            }
        }
    }

    /// Entrada a la interrupción: empuja el PC siguiente, salta al vector y baja GIE. Los ciclos que tarda los cuenta quien llama (`System`).
    pub fn enter_interrupt(&mut self, bus: &mut Bus, vector: u16) {
        self.push(self.pc);
        self.pc = vector & self.pc_mask;
        bus.hw_set(INTCON, 0x80, 0);
        self.halted = false;
    }

    /// Fija el contador de ciclos y la hora (para quien reparte la latencia de una interrupción).
    pub fn set_cycles(&mut self, cycles: u64) {
        let delta = cycles.saturating_sub(self.cycles);
        self.cycles = cycles;
        self.time = self.time.plus_ps(delta * 4 * self.tosc_ps);
    }

    pub fn stack_depth_pointer(&self) -> u8 {
        self.sp
    }

    fn push(&mut self, a: u16) {
        self.stack[self.sp as usize] = a;
        self.sp = (self.sp + 1) & 7;
    }

    fn pop(&mut self) -> u16 {
        self.sp = (self.sp + 7) & 7;
        self.stack[self.sp as usize]
    }

    fn bank_base(bus: &Bus) -> u16 {
        (((bus.peek(STATUS) >> 5) & 3) as u16) << 7
    }

    /// La dirección que alcanza el operando `f` y por qué ruta.
    fn eff(bus: &Bus, f: u8) -> (u16, Path) {
        if f == 0 {
            let irp = ((bus.peek(STATUS) >> 7) & 1) as u16;
            ((irp << 8) | bus.peek(FSR) as u16, Path::Indirect)
        } else {
            (Self::bank_base(bus) | f as u16, Path::Direct)
        }
    }

    fn read_f(&self, cx: &mut Cx, f: u8) -> u8 {
        let (a, path) = Self::eff(cx.bus, f);
        if path == Path::Indirect && a & 0x7F == 0 {
            return 0; // INDF apuntando a INDF
        }
        if cx.bus.canonical(a) == Some(PCL) {
            return ((self.pc + 1) & 0xFF) as u8;
        }
        cx.bus.read(a, path, cx.t_read, cx.per)
    }

    /// `alu`: la instrucción cambia banderas, así que al escribir STATUS no se tocan C, DC ni Z.
    fn write_f(&mut self, cx: &mut Cx, f: u8, v: u8, alu: bool) {
        let (a, path) = Self::eff(cx.bus, f);
        if path == Path::Indirect && a & 0x7F == 0 {
            return;
        }
        match cx.bus.canonical(a) {
            Some(PCL) => {
                // PCH sale de PCLATH<4:0>; el salto se aplica al terminar la instrucción
                let pclath = cx.bus.peek(PCLATH) as u16 & 0x1F;
                self.pcl_write = Some((pclath << 8) | v as u16);
            }
            Some(STATUS) if alu => {
                let old = cx.bus.peek(STATUS);
                cx.bus.write(a, (v & !(C | DC | Z)) | (old & (C | DC | Z)), path, cx.t_write, cx.per);
            }
            _ => cx.bus.write(a, v, path, cx.t_write, cx.per),
        }
    }

    pub(super) fn flags(cx: &mut Cx, mask: u8, v: u8) {
        cx.bus.hw_set(STATUS, mask, v);
    }

    pub(super) fn zflag(cx: &mut Cx, r: u8) {
        Self::flags(cx, Z, if r == 0 { Z } else { 0 });
    }

    pub(super) fn store(&mut self, cx: &mut Cx, f: u8, d: Dest, r: u8, alu: bool) {
        match d {
            Dest::W => self.w = r,
            Dest::F => self.write_f(cx, f, r, alu),
        }
    }

    pub(super) fn add_flags(cx: &mut Cx, a: u8, b: u8) {
        let sum = a as u16 + b as u16;
        let carry = if sum > 0xFF { C } else { 0 };
        let dc = if (a & 0xF) + (b & 0xF) > 0xF { DC } else { 0 };
        Self::flags(cx, C | DC | Z, carry | dc | if sum as u8 == 0 { Z } else { 0 });
    }

    /// `a - b`: C = 1 si no hay préstamo (a >= b); DC igual en el nibble bajo.
    pub(super) fn sub_flags(cx: &mut Cx, a: u8, b: u8) {
        let c = if a >= b { C } else { 0 };
        let dc = if (a & 0xF) >= (b & 0xF) { DC } else { 0 };
        Self::flags(cx, C | DC | Z, c | dc | if a == b { Z } else { 0 });
    }

    /// Ejecuta una instrucción y devuelve los ciclos que duró (0 si el núcleo duerme).
    pub fn step(&mut self, bus: &mut Bus, per: &mut dyn Peripherals) -> u32 {
        if self.halted {
            return 0;
        }
        if self.baseline {
            return self.step_baseline(bus, per);
        }
        let tosc = self.tosc_ps;
        let word = self.flash[(self.pc & self.pc_mask) as usize];
        let op = decode(word);
        let mut cx = Cx { bus, per, t_read: self.time.plus_ps(tosc), t_write: self.time.plus_ps(3 * tosc) };
        let alu = affects_flags(op);
        self.pcl_write = None;
        let mut cyc = 1u32;
        let mut skip = false;
        let mut next = (self.pc + 1) & self.pc_mask;
        let pclath_page = |cx: &Cx| ((cx.bus.peek(PCLATH) as u16 >> 3) & 3) << 11;
        use Op::*;
        match op {
            Addwf(f, d) => {
                let (a, b) = (self.w, self.read_f(&mut cx, f));
                self.store(&mut cx, f, d, a.wrapping_add(b), alu);
                Self::add_flags(&mut cx, a, b);
            }
            Andwf(f, d) => {
                let r = self.w & self.read_f(&mut cx, f);
                self.store(&mut cx, f, d, r, alu);
                Self::zflag(&mut cx, r);
            }
            Clrf(f) => {
                self.write_f(&mut cx, f, 0, alu);
                Self::flags(&mut cx, Z, Z);
            }
            Clrw => {
                self.w = 0;
                Self::flags(&mut cx, Z, Z);
            }
            Comf(f, d) => {
                let r = !self.read_f(&mut cx, f);
                self.store(&mut cx, f, d, r, alu);
                Self::zflag(&mut cx, r);
            }
            Decf(f, d) => {
                let r = self.read_f(&mut cx, f).wrapping_sub(1);
                self.store(&mut cx, f, d, r, alu);
                Self::zflag(&mut cx, r);
            }
            Decfsz(f, d) => {
                let r = self.read_f(&mut cx, f).wrapping_sub(1);
                self.store(&mut cx, f, d, r, alu);
                skip = r == 0;
            }
            Incf(f, d) => {
                let r = self.read_f(&mut cx, f).wrapping_add(1);
                self.store(&mut cx, f, d, r, alu);
                Self::zflag(&mut cx, r);
            }
            Incfsz(f, d) => {
                let r = self.read_f(&mut cx, f).wrapping_add(1);
                self.store(&mut cx, f, d, r, alu);
                skip = r == 0;
            }
            Iorwf(f, d) => {
                let r = self.w | self.read_f(&mut cx, f);
                self.store(&mut cx, f, d, r, alu);
                Self::zflag(&mut cx, r);
            }
            Movf(f, d) => {
                let r = self.read_f(&mut cx, f);
                self.store(&mut cx, f, d, r, alu);
                Self::zflag(&mut cx, r);
            }
            Movwf(f) => {
                let w = self.w;
                self.write_f(&mut cx, f, w, alu);
            }
            Nop | Invalid | Option | Tris(_) => {}
            Rlf(f, d) => {
                let v = self.read_f(&mut cx, f);
                let carry_in = cx.bus.peek(STATUS) & C;
                self.store(&mut cx, f, d, v << 1 | carry_in, alu);
                Self::flags(&mut cx, C, if v & 0x80 != 0 { C } else { 0 });
            }
            Rrf(f, d) => {
                let v = self.read_f(&mut cx, f);
                let carry_in = cx.bus.peek(STATUS) & C;
                self.store(&mut cx, f, d, v >> 1 | carry_in << 7, alu);
                Self::flags(&mut cx, C, if v & 1 != 0 { C } else { 0 });
            }
            Subwf(f, d) => {
                let (a, b) = (self.read_f(&mut cx, f), self.w);
                self.store(&mut cx, f, d, a.wrapping_sub(b), alu);
                Self::sub_flags(&mut cx, a, b);
            }
            Swapf(f, d) => {
                let v = self.read_f(&mut cx, f);
                self.store(&mut cx, f, d, v.rotate_left(4), alu);
            }
            Xorwf(f, d) => {
                let r = self.w ^ self.read_f(&mut cx, f);
                self.store(&mut cx, f, d, r, alu);
                Self::zflag(&mut cx, r);
            }
            Bcf(f, b) => {
                let v = self.read_f(&mut cx, f) & !(1 << b);
                self.write_f(&mut cx, f, v, alu);
            }
            Bsf(f, b) => {
                let v = self.read_f(&mut cx, f) | 1 << b;
                self.write_f(&mut cx, f, v, alu);
            }
            Btfsc(f, b) => skip = self.read_f(&mut cx, f) >> b & 1 == 0,
            Btfss(f, b) => skip = self.read_f(&mut cx, f) >> b & 1 == 1,
            Addlw(k) => {
                let a = self.w;
                self.w = a.wrapping_add(k);
                Self::add_flags(&mut cx, a, k);
            }
            Andlw(k) => {
                self.w &= k;
                Self::zflag(&mut cx, self.w);
            }
            Iorlw(k) => {
                self.w |= k;
                Self::zflag(&mut cx, self.w);
            }
            Xorlw(k) => {
                self.w ^= k;
                Self::zflag(&mut cx, self.w);
            }
            Movlw(k) => self.w = k,
            Sublw(k) => {
                let a = self.w;
                self.w = k.wrapping_sub(a);
                Self::sub_flags(&mut cx, k, a);
            }
            Call(k) => {
                self.push((self.pc + 1) & self.pc_mask);
                next = (pclath_page(&cx) | k) & self.pc_mask;
                cyc = 2;
            }
            Goto(k) => {
                next = (pclath_page(&cx) | k) & self.pc_mask;
                cyc = 2;
            }
            Retlw(k) => {
                self.w = k;
                next = self.pop();
                cyc = 2;
            }
            Return => {
                next = self.pop();
                cyc = 2;
            }
            Retfie => {
                next = self.pop();
                cx.bus.hw_set(INTCON, 0x80, 0x80); // RETFIE vuelve a activar GIE
                cyc = 2;
            }
            Clrwdt => {
                Self::flags(&mut cx, TO | PD, TO | PD);
                let t = cx.t_write;
                cx.per.on_clrwdt(t);
            }
            Sleep => {
                Self::flags(&mut cx, TO | PD, TO);
                let t = cx.t_write;
                cx.per.on_sleep(t);
                self.halted = true;
            }
        }
        if skip {
            next = (next + 1) & self.pc_mask;
            cyc = 2;
        }
        // escribir PCL cambia el PC: la instrucción cuesta dos ciclos
        if let Some(target) = self.pcl_write.take() {
            next = target & self.pc_mask;
            cyc = 2;
        }
        self.pc = next;
        self.cycles += cyc as u64;
        self.time = self.time.plus_ps(cyc as u64 * 4 * tosc);
        cyc
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::NoPeripherals;
    use pyxpic_device::{DevicePack, SimRegisters};
    use std::path::PathBuf;

    fn chip(name: &str) -> (Cpu, Bus) {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices").join(name);
        let pack = DevicePack::load(&dir).unwrap_or_else(|e| panic!("{e}"));
        let sim = SimRegisters::load(&dir).unwrap_or_else(|e| panic!("{e}"));
        let bus = Bus::build(&pack, &sim).unwrap_or_else(|e| panic!("{e}"));
        let mut cpu = Cpu::new(pack.memory.program.words as usize);
        let mut bus2 = bus.clone();
        cpu.reset(&mut bus2, ResetKind::Por, Fill::Zero);
        (cpu, bus2)
    }

    // codificación de instrucciones para las pruebas
    fn movlw(k: u8) -> u16 {
        0x3000 | k as u16
    }
    fn movwf(f: u8) -> u16 {
        0x0080 | f as u16
    }
    fn clrf(f: u8) -> u16 {
        0x0180 | f as u16
    }
    fn addwf(f: u8, d: u16) -> u16 {
        0x0700 | d << 7 | f as u16
    }
    fn bsf(f: u8, b: u16) -> u16 {
        0x1400 | b << 7 | f as u16
    }
    fn bcf(f: u8, b: u16) -> u16 {
        0x1000 | b << 7 | f as u16
    }
    fn movf(f: u8, d: u16) -> u16 {
        0x0800 | d << 7 | f as u16
    }

    fn run(cpu: &mut Cpu, bus: &mut Bus, steps: usize) {
        for _ in 0..steps {
            cpu.step(bus, &mut NoPeripherals);
        }
    }

    #[test]
    fn reset_values_come_from_the_device_data() {
        let (cpu, bus) = chip("pic16f887");
        assert_eq!(bus.peek(STATUS), 0x18, "STATUS tras POR: 0001 1xxx con x = 0");
        assert_eq!(bus.peek(0x85), 0xFF, "TRISA tras POR: entradas");
        assert_eq!(cpu.pc, 0);
    }

    #[test]
    fn status_to_and_pd_cannot_be_written_by_the_program() {
        let (mut cpu, mut bus) = chip("pic16f887");
        // MOVLW 0x00 ; MOVWF STATUS : intenta borrar TO y PD (que valen 1 tras POR)
        cpu.load(0, &[movlw(0x00), movwf(3)]);
        run(&mut cpu, &mut bus, 2);
        assert_eq!(bus.peek(STATUS) & (TO | PD), TO | PD);
    }

    #[test]
    fn clrf_status_leaves_000uu1uu_as_the_datasheet_says() {
        let (mut cpu, mut bus) = chip("pic16f887");
        // pone RP0, RP1, IRP y C, DC con la ayuda de BSF y luego CLRF STATUS (p.30 de DS40001291H)
        bus.poke(STATUS, 0b1110_0011 | TO | PD); // IRP RP1 RP0 TO PD . DC C
        cpu.load(0, &[clrf(3)]);
        run(&mut cpu, &mut bus, 1);
        // los tres bits altos a 0, TO PD y C DC sin cambio, Z = 1
        assert_eq!(bus.peek(STATUS), 0b0001_1111);
    }

    #[test]
    fn an_alu_result_written_to_status_does_not_overwrite_the_flags() {
        let (mut cpu, mut bus) = chip("pic16f887");
        // W = 0xE8 ; ADDWF STATUS,F con STATUS = 0x18: 0xE8 + 0x18 = 0x100 -> resultado 0x00, C = 1, DC = 1, Z = 1.
        // Si el resultado se escribiera tal cual, STATUS quedaría en 0x00; en el silicio ganan las banderas y TO y PD no se pueden borrar.
        cpu.load(0, &[movlw(0xE8), addwf(3, 1)]);
        run(&mut cpu, &mut bus, 2);
        assert_eq!(bus.peek(STATUS), 0x18 | C | DC | Z);
    }

    #[test]
    fn bank_switching_reaches_the_second_bank_and_back() {
        let (mut cpu, mut bus) = chip("pic16f887");
        // BSF STATUS,RP0 ; MOVLW 0x0F ; MOVWF TRISA(0x85) ; BCF STATUS,RP0 ; MOVLW 0x55 ; MOVWF PORTA(0x05)
        cpu.load(0, &[bsf(3, 5), movlw(0x0F), movwf(0x05), bcf(3, 5), movlw(0x55), movwf(0x05)]);
        run(&mut cpu, &mut bus, 6);
        assert_eq!(bus.peek(0x85), 0x0F);
        assert_eq!(bus.peek(0x05), 0x55);
    }

    #[test]
    fn unimplemented_addresses_read_zero_and_keep_nothing() {
        let (mut cpu, mut bus) = chip("pic16f887");
        // 0x1F0 (banco 3, común) existe; 0x0F0 es espejo. La dirección 0x1A0 (banco 3 GPR) existe; probar un hueco:
        // en el 16F887 el banco 0 llega a 0x7F; 0x1F0..0x1FF es la RAM común. Un hueco real: 0x0F0 ya no (espejo), así que se usa 0x1D0? existe.
        // Se escribe en una dirección fuera del tamaño: el bus devuelve 0.
        assert_eq!(bus.read(0x3FF, Path::Debugger, SimTime::ZERO, &mut NoPeripherals), 0);
        bus.write(0x3FF, 0xAA, Path::Direct, SimTime::ZERO, &mut NoPeripherals);
        assert_eq!(bus.read(0x3FF, Path::Debugger, SimTime::ZERO, &mut NoPeripherals), 0);
        let _ = &mut cpu;
    }

    #[test]
    fn common_ram_is_one_byte_seen_from_every_bank() {
        let (mut cpu, mut bus) = chip("pic16f887");
        // BSF RP0 ; MOVLW 0xA5 ; MOVWF 0x70 (común, visto desde el banco 1 = 0xF0) ; BCF RP0 ; MOVF 0x70,W
        cpu.load(0, &[bsf(3, 5), movlw(0xA5), movwf(0x70), bcf(3, 5), movlw(0), movf(0x70, 0)]);
        run(&mut cpu, &mut bus, 6);
        assert_eq!(cpu.w, 0xA5);
    }

    #[test]
    fn indirect_access_goes_through_the_same_registers() {
        let (mut cpu, mut bus) = chip("pic16f887");
        // FSR = 0x20 ; MOVLW 0x3C ; MOVWF INDF ; MOVF 0x20,W (directo) = 0x3C
        cpu.load(0, &[movlw(0x20), movwf(4), movlw(0x3C), movwf(0), movlw(0), movf(0x20, 0)]);
        run(&mut cpu, &mut bus, 6);
        assert_eq!(cpu.w, 0x3C);
    }

    #[test]
    fn two_cycle_instructions_and_skips_advance_the_clock() {
        let (mut cpu, mut bus) = chip("pic16f887");
        // GOTO 3 (2 ciclos) ; NOP ; NOP ; BTFSS STATUS,2 con Z = 0 no salta (1 ciclo) ; BTFSS STATUS,3 con PD = 1 salta (2 ciclos)
        cpu.load(0, &[0x2803, 0, 0, 0x1D03, 0x1D83]);
        assert_eq!(cpu.step(&mut bus, &mut NoPeripherals), 2);
        assert_eq!(cpu.pc, 3);
        assert_eq!(cpu.step(&mut bus, &mut NoPeripherals), 1);
        assert_eq!(cpu.step(&mut bus, &mut NoPeripherals), 2);
        assert_eq!(cpu.cycles, 5);
        // a 4 MHz Tcy = 1 us
        assert_eq!(cpu.time, SimTime(5_000_000));
    }

    #[test]
    fn reads_happen_in_q2_and_writes_in_q4_of_the_same_cycle() {
        struct Spy(Vec<(char, u16, SimTime)>);
        impl Peripherals for Spy {
            fn on_read(&mut self, a: u16, _p: Path, t: SimTime, v: u8) -> u8 {
                self.0.push(('r', a, t));
                v
            }
            fn on_write(&mut self, a: u16, _o: u8, _n: u8, _p: Path, t: SimTime) {
                self.0.push(('w', a, t));
            }
        }
        let (mut cpu, mut bus) = chip("pic16f887");
        // BSF PORTB,0 es lectura-modificación-escritura: lee en Q2 y escribe en Q4
        cpu.load(0, &[bsf(6, 0)]);
        let mut spy = Spy(Vec::new());
        cpu.step(&mut bus, &mut spy);
        assert_eq!(spy.0, vec![('r', 6, SimTime(250_000)), ('w', 6, SimTime(750_000))]);
    }

    #[test]
    fn the_stack_has_eight_levels_and_wraps() {
        let (mut cpu, mut bus) = chip("pic16f887");
        // nueve CALL seguidas a la dirección siguiente: la novena pisa la primera dirección de retorno
        let prog: Vec<u16> = (0..9).map(|i| 0x2000 | (i + 1)).collect();
        cpu.load(0, &prog);
        run(&mut cpu, &mut bus, 9);
        assert_eq!(cpu.stack_depth_pointer(), 1);
    }

    #[test]
    fn a_seeded_reset_is_reproducible_and_a_zero_reset_is_not_random() {
        let (mut cpu, mut bus) = chip("pic16f887");
        cpu.reset(&mut bus, ResetKind::Por, Fill::Seeded(42));
        let a: Vec<u8> = (0x20..0x70).map(|x| bus.peek(x)).collect();
        let wa = cpu.w;
        cpu.reset(&mut bus, ResetKind::Por, Fill::Seeded(42));
        let b: Vec<u8> = (0x20..0x70).map(|x| bus.peek(x)).collect();
        assert_eq!((a.clone(), wa), (b, cpu.w));
        assert!(a.iter().any(|&v| v != 0), "la RAM de usuario tras POR queda desconocida (aquí, aleatoria)");
        // y el valor fijo de STATUS no cambia: 0001 1xxx
        assert_eq!(bus.peek(STATUS) & 0xF8, 0x18);
        cpu.reset(&mut bus, ResetKind::Por, Fill::Zero);
        assert!((0x20..0x70).all(|x| bus.peek(x) == 0));
    }

    #[test]
    fn an_mclr_reset_keeps_user_ram_and_the_u_bits() {
        let (mut cpu, mut bus) = chip("pic16f887");
        bus.poke(0x20, 0x77);
        bus.poke(0x01, 0x42); // TMR0: tras MCLR 'uuuuuuuu'
        cpu.reset(&mut bus, ResetKind::Mclr, Fill::Zero);
        assert_eq!(bus.peek(0x20), 0x77);
        assert_eq!(bus.peek(0x01), 0x42);
        assert_eq!(cpu.pc, 0);
    }

    /// Rendimiento del núcleo solo (sin periféricos): `cargo test -p pyxpic-sim --release -- --ignored --nocapture throughput`.
    /// Un PIC a 20 MHz ejecuta 5 millones de ciclos de instrucción por segundo: el simulador debe ir muy por encima para que los periféricos y la red
    /// analógica tengan margen.
    #[test]
    #[ignore]
    fn throughput() {
        let (mut cpu, mut bus) = chip("pic16f887");
        // bucle: INCF 0x20,F ; ADDWF 0x21,F ; BTFSS 0x22,0 ; GOTO 0
        cpu.load(0, &[0x0AA0, 0x07A1, 0x1C22, 0x2800]);
        let t0 = std::time::Instant::now();
        let mut ops = 0u64;
        while ops < 50_000_000 {
            cpu.step(&mut bus, &mut NoPeripherals);
            ops += 1;
        }
        let secs = t0.elapsed().as_secs_f64();
        println!("{:.1} millones de instrucciones/s ({:.1} millones de ciclos/s)", ops as f64 / secs / 1e6, cpu.cycles as f64 / secs / 1e6);
    }
}
