//! Simulador del núcleo PIC18 clásico (DS39632E): instrucciones, banderas, pila, direccionamiento indirecto, tablas y puertos.
//! No modela periféricos, interrupciones, watchdog ni la escritura de Flash.

use crate::decode::decode;
use crate::isa::*;

pub mod sfr {
    //! Direcciones de los SFR del núcleo y de los puertos.
    pub const PORTA: u16 = 0xF80;
    pub const PORTB: u16 = 0xF81;
    pub const LATA: u16 = 0xF89;
    pub const LATB: u16 = 0xF8A;
    pub const LATE: u16 = 0xF8D;
    pub const TRISA: u16 = 0xF92;
    pub const TRISE: u16 = 0xF96;
    pub const PRODL: u16 = 0xFF3;
    pub const PRODH: u16 = 0xFF4;
    pub const TABLAT: u16 = 0xFF5;
    pub const TBLPTRL: u16 = 0xFF6;
    pub const PCL: u16 = 0xFF9;
    pub const PCLATH: u16 = 0xFFA;
    pub const PCLATU: u16 = 0xFFB;
    pub const STKPTR: u16 = 0xFFC;
    pub const TOSL: u16 = 0xFFD;
    pub const STATUS: u16 = 0xFD8;
    pub const BSR: u16 = 0xFE0;
    pub const WREG: u16 = 0xFE8;
    pub const FSR0L: u16 = 0xFE9;
    pub const FSR1L: u16 = 0xFE1;
    pub const FSR2L: u16 = 0xFD9;
}

pub const C: u8 = 0x01;
pub const DC: u8 = 0x02;
pub const Z: u8 = 0x04;
pub const OV: u8 = 0x08;
pub const N: u8 = 0x10;

const STACK_LEVELS: usize = 31;

/// Suma con acarreo de entrada: resultado y banderas. La resta es `a + !b + carry` (C y DC son «sin préstamo»).
fn add(a: u8, b: u8, carry: u8) -> (u8, u8) {
    let sum = a as u16 + b as u16 + carry as u16;
    let r = sum as u8;
    let mut flags = zn(r);
    if sum > 0xFF {
        flags |= C;
    }
    if (a & 0xF) + (b & 0xF) + carry > 0xF {
        flags |= DC;
    }
    if (a ^ r) & (b ^ r) & 0x80 != 0 {
        flags |= OV;
    }
    (r, flags)
}

fn zn(r: u8) -> u8 {
    (if r == 0 { Z } else { 0 }) | (if r & 0x80 != 0 { N } else { 0 })
}

const ARITH: u8 = C | DC | Z | OV | N;

pub struct Sim {
    program: Vec<u8>,
    data: [u8; 0x1000],
    /// Siguiente instrucción, en palabras.
    pub pc: u32,
    pub cycles: u64,
    stack: Vec<u32>,
    /// `W`, `STATUS` y `BSR` de `CALL FAST`.
    shadow: (u8, u8, u8),
    /// Niveles externos de los pines configurados como entrada (puertos A a E).
    pub inputs: [u8; 5],
    /// Por qué se detuvo: `SLEEP`, palabra desconocida o desbordamiento de pila.
    pub stopped: Option<String>,
}

impl Sim {
    /// `program`: los bytes de la memoria de programa desde la dirección 0.
    pub fn new(program: &[u8]) -> Sim {
        let mut s = Sim { program: program.to_vec(), data: [0; 0x1000], pc: 0, cycles: 0, stack: Vec::new(), shadow: (0, 0, 0), inputs: [0; 5], stopped: None };
        s.reset();
        s
    }

    fn reset(&mut self) {
        self.pc = 0;
        self.stack.clear();
        for tris in sfr::TRISA..=sfr::TRISE {
            self.data[tris as usize] = 0xFF;
        }
        self.data[sfr::BSR as usize] = 0;
    }

    fn word(&self, at: u32) -> u16 {
        let byte = |i: usize| self.program.get(i).copied().unwrap_or(0xFF) as u16;
        byte(at as usize * 2) | byte(at as usize * 2 + 1) << 8
    }

    /// El contenido de una dirección de datos, sin efectos secundarios.
    pub fn read(&self, addr: u16) -> u8 {
        let a = addr & 0xFFF;
        match a {
            sfr::PORTA..=0xF84 => {
                let port = (a - sfr::PORTA) as usize;
                let tris = self.data[sfr::TRISA as usize + port];
                (self.inputs[port] & tris) | (self.data[sfr::LATA as usize + port] & !tris)
            }
            sfr::STKPTR => self.stack.len() as u8,
            0xFFD..=0xFFF => (self.stack.last().map_or(0, |w| w * 2) >> (8 * (a - sfr::TOSL))) as u8,
            _ => self.data[a as usize],
        }
    }

    /// Lectura de una instrucción: leer `PCL` carga `PCLATH` y `PCLATU` con el resto del contador.
    fn fetch(&mut self, addr: u16) -> u8 {
        if addr == sfr::PCL {
            let pc = self.pc * 2;
            self.data[sfr::PCLATH as usize] = (pc >> 8) as u8;
            self.data[sfr::PCLATU as usize] = (pc >> 16) as u8;
            return pc as u8;
        }
        self.read(addr)
    }

    pub fn write(&mut self, addr: u16, v: u8) {
        let a = addr & 0xFFF;
        match a {
            // escribir en PORTx escribe el latch
            sfr::PORTA..=0xF84 => self.data[(a - sfr::PORTA + sfr::LATA) as usize] = v,
            sfr::PCL => {
                let high = (self.data[sfr::PCLATH as usize] as u32) << 8 | (self.data[sfr::PCLATU as usize] as u32) << 16;
                self.pc = (high | v as u32) / 2;
                self.cycles += 1;
            }
            sfr::BSR => self.data[a as usize] = v & 0x0F,
            sfr::STKPTR => self.stack.resize(v as usize & 0x1F, 0),
            0xFFD..=0xFFF => {
                if let Some(top) = self.stack.last_mut() {
                    let shift = 8 * (a - sfr::TOSL) as u32;
                    *top = (((*top * 2) & !(0xFF << shift)) | (v as u32) << shift) / 2;
                }
            }
            _ => self.data[a as usize] = v,
        }
    }

    pub fn w(&self) -> u8 {
        self.data[sfr::WREG as usize]
    }

    fn set_w(&mut self, v: u8) {
        self.data[sfr::WREG as usize] = v;
    }

    pub fn status(&self) -> u8 {
        self.data[sfr::STATUS as usize]
    }

    fn flags(&mut self, mask: u8, value: u8) {
        let s = &mut self.data[sfr::STATUS as usize];
        *s = (*s & !mask) | (value & mask);
    }

    fn pair(&self, low: u16) -> u16 {
        (self.data[low as usize] as u16 | (self.data[low as usize + 1] as u16) << 8) & 0xFFF
    }

    fn set_pair(&mut self, low: u16, v: u16) {
        self.data[low as usize] = v as u8;
        self.data[low as usize + 1] = (v >> 8) as u8 & 0x0F;
    }

    /// La dirección a la que apunta un operando `f`, aplicando una sola vez el efecto de `POSTINC`, `PREINC`...
    fn effective(&mut self, addr: u16) -> u16 {
        // cada FSR ocupa FSRnL, FSRnH y sus cinco registros virtuales: PLUSW, PREINC, POSTDEC, POSTINC e INDF
        let Some(low) = [sfr::FSR0L, sfr::FSR1L, sfr::FSR2L].into_iter().find(|&l| (l + 2..=l + 6).contains(&addr)) else { return addr };
        let fsr = self.pair(low);
        match addr - low {
            2 => fsr.wrapping_add(self.w() as i8 as u16) & 0xFFF,
            3 => {
                let next = (fsr + 1) & 0xFFF;
                self.set_pair(low, next);
                next
            }
            4 => {
                self.set_pair(low, fsr.wrapping_sub(1) & 0xFFF);
                fsr
            }
            5 => {
                self.set_pair(low, (fsr + 1) & 0xFFF);
                fsr
            }
            _ => fsr,
        }
    }

    fn operand(&mut self, f: u8, a: Access) -> u16 {
        let addr = match a {
            Access::Common if f < 0x60 => f as u16,
            Access::Common => 0xF00 | f as u16,
            Access::Banked => (self.data[sfr::BSR as usize] as u16) << 8 | f as u16,
        };
        self.effective(addr)
    }

    fn push(&mut self, at: u32) {
        if self.stack.len() == STACK_LEVELS {
            self.stopped = Some("desbordamiento de la pila".into());
        } else {
            self.stack.push(at);
        }
    }

    fn pop(&mut self) -> u32 {
        self.stack.pop().unwrap_or_else(|| {
            self.stopped = Some("retorno con la pila vacía".into());
            0
        })
    }

    fn ret(&mut self, fast: bool) {
        self.pc = self.pop();
        if fast {
            let (w, status, bsr) = self.shadow;
            self.set_w(w);
            self.data[sfr::STATUS as usize] = status;
            self.data[sfr::BSR as usize] = bsr;
        }
    }

    /// Salta la instrucción siguiente: un ciclo más por cada una de sus palabras.
    fn skip(&mut self, when: bool) {
        if when {
            let words = decode(self.word(self.pc), self.word(self.pc + 1)).map_or(1, |(_, n)| n);
            self.pc += words;
            self.cycles += words as u64;
        }
    }

    fn jump(&mut self, offset: i32) {
        self.pc = self.pc.wrapping_add_signed(offset);
        self.cycles += 1;
    }

    fn table(&mut self, p: TablePtr, write: bool) {
        let t = sfr::TBLPTRL as usize;
        let mut ptr = self.data[t] as u32 | (self.data[t + 1] as u32) << 8 | (self.data[t + 2] as u32) << 16;
        if p == TablePtr::PreInc {
            ptr += 1;
        }
        if !write {
            self.data[sfr::TABLAT as usize] = self.program.get(ptr as usize).copied().unwrap_or(0xFF);
        }
        match p {
            TablePtr::PostInc => ptr += 1,
            TablePtr::PostDec => ptr = ptr.wrapping_sub(1),
            _ => {}
        }
        self.data[t] = ptr as u8;
        self.data[t + 1] = (ptr >> 8) as u8;
        self.data[t + 2] = (ptr >> 16) as u8 & 0x3F;
        self.cycles += 1;
    }

    /// Ejecuta una instrucción; no hace nada si el núcleo está detenido.
    pub fn step(&mut self) {
        if self.stopped.is_some() {
            return;
        }
        let first = self.word(self.pc);
        let Some((instr, words)) = decode(first, self.word(self.pc + 1)) else {
            self.stopped = Some(format!("palabra desconocida {first:04X} en {:#06x}", self.pc * 2));
            return;
        };
        self.pc += words;
        // las instrucciones de dos palabras tardan dos ciclos
        self.cycles += words as u64;
        match instr {
            Instr::Byte { op, f, d, a } => self.byte(op, f, d, a),
            Instr::File { op, f, a } => self.file(op, f, a),
            Instr::Movff { src, dst } => {
                let from = self.effective(src);
                let v = self.fetch(from);
                let to = self.effective(dst);
                self.write(to, v);
            }
            Instr::Bit { op, f, b, a } => {
                let ea = self.operand(f, a);
                let v = self.fetch(ea);
                let mask = 1 << b;
                match op {
                    BitOp::Bcf => self.write(ea, v & !mask),
                    BitOp::Bsf => self.write(ea, v | mask),
                    BitOp::Btg => self.write(ea, v ^ mask),
                    BitOp::Btfsc => self.skip(v & mask == 0),
                    BitOp::Btfss => self.skip(v & mask != 0),
                }
            }
            Instr::Branch { cond, offset } => {
                let (flag, set) = match cond {
                    Cond::Z => (Z, true),
                    Cond::Nz => (Z, false),
                    Cond::C => (C, true),
                    Cond::Nc => (C, false),
                    Cond::Ov => (OV, true),
                    Cond::Nov => (OV, false),
                    Cond::N => (N, true),
                    Cond::Nn => (N, false),
                };
                if (self.status() & flag != 0) == set {
                    self.jump(offset);
                }
            }
            Instr::Bra { offset } => self.jump(offset),
            Instr::Rcall { offset } => {
                self.push(self.pc);
                self.jump(offset);
            }
            Instr::Goto { addr } => self.pc = addr,
            Instr::Call { addr, fast } => {
                if fast {
                    self.shadow = (self.w(), self.status(), self.data[sfr::BSR as usize]);
                }
                self.push(self.pc);
                self.pc = addr;
            }
            Instr::Lit { op, k } => self.literal(op, k),
            Instr::Movlb { bank } => self.data[sfr::BSR as usize] = bank,
            Instr::Lfsr { fsr, k } => self.set_pair([sfr::FSR0L, sfr::FSR1L, sfr::FSR2L][fsr as usize], k),
            Instr::Simple(s) => match s {
                Simple::Nop | Simple::Clrwdt => {}
                Simple::Sleep => self.stopped = Some("SLEEP".into()),
                Simple::Push => self.push(self.pc),
                Simple::Pop => {
                    self.pop();
                }
                Simple::Reset => self.reset(),
                Simple::Daw => {
                    let (w, status) = (self.w() as u16, self.status());
                    let mut r = w;
                    if r & 0x0F > 9 || status & DC != 0 {
                        r += 0x06;
                    }
                    if r >> 4 > 9 || status & C != 0 {
                        r += 0x60;
                    }
                    self.set_w(r as u8);
                    if r > 0xFF {
                        self.flags(C, C);
                    }
                }
            },
            Instr::Retfie { fast } | Instr::Return { fast } => {
                self.ret(fast);
                self.cycles += 1;
            }
            Instr::Tblrd(p) => self.table(p, false),
            Instr::Tblwt(p) => self.table(p, true),
        }
        // GOTO, CALL, MOVFF y LFSR ya cuentan dos por sus dos palabras; CALL, RCALL y los saltos suman al saltar
    }

    fn byte(&mut self, op: ByteOp, f: u8, d: Dest, a: Access) {
        use ByteOp::*;
        let ea = self.operand(f, a);
        let v = self.fetch(ea);
        let w = self.w();
        let c = self.status() & C;
        let (r, mask, flags) = match op {
            Addwf => with(add(v, w, 0), ARITH),
            Addwfc => with(add(v, w, c), ARITH),
            Subwf => with(add(v, !w, 1), ARITH),
            Subwfb => with(add(v, !w, c), ARITH),
            Subfwb => with(add(w, !v, c), ARITH),
            Incf => with(add(v, 1, 0), ARITH),
            Decf => with(add(v, 0xFF, 0), ARITH),
            Andwf => with((v & w, zn(v & w)), Z | N),
            Iorwf => with((v | w, zn(v | w)), Z | N),
            Xorwf => with((v ^ w, zn(v ^ w)), Z | N),
            Comf => with((!v, zn(!v)), Z | N),
            Movf => with((v, zn(v)), Z | N),
            Rlcf => with((v << 1 | c, zn(v << 1 | c) | v >> 7), C | Z | N),
            Rrcf => with((v >> 1 | c << 7, zn(v >> 1 | c << 7) | (v & 1)), C | Z | N),
            Rlncf => with((v.rotate_left(1), zn(v.rotate_left(1))), Z | N),
            Rrncf => with((v.rotate_right(1), zn(v.rotate_right(1))), Z | N),
            Swapf => (v.rotate_left(4), 0, 0),
            Incfsz | Infsnz => (v.wrapping_add(1), 0, 0),
            Decfsz | Dcfsnz => (v.wrapping_sub(1), 0, 0),
        };
        match d {
            Dest::W => self.set_w(r),
            Dest::F => self.write(ea, r),
        }
        self.flags(mask, flags);
        match op {
            Incfsz | Decfsz => self.skip(r == 0),
            Infsnz | Dcfsnz => self.skip(r != 0),
            _ => {}
        }
    }

    fn file(&mut self, op: FileOp, f: u8, a: Access) {
        let ea = self.operand(f, a);
        let w = self.w();
        match op {
            FileOp::Clrf => {
                self.write(ea, 0);
                self.flags(Z, Z);
            }
            FileOp::Setf => self.write(ea, 0xFF),
            FileOp::Movwf => self.write(ea, w),
            FileOp::Negf => {
                let v = self.fetch(ea);
                let (r, flags) = add(0, !v, 1);
                self.write(ea, r);
                self.flags(ARITH, flags);
            }
            FileOp::Mulwf => {
                let v = self.fetch(ea);
                self.multiply(v);
            }
            FileOp::Cpfseq => {
                let v = self.fetch(ea);
                self.skip(v == w);
            }
            FileOp::Cpfsgt => {
                let v = self.fetch(ea);
                self.skip(v > w);
            }
            FileOp::Cpfslt => {
                let v = self.fetch(ea);
                self.skip(v < w);
            }
            FileOp::Tstfsz => {
                let v = self.fetch(ea);
                self.skip(v == 0);
            }
        }
    }

    fn multiply(&mut self, v: u8) {
        let p = self.w() as u16 * v as u16;
        self.data[sfr::PRODL as usize] = p as u8;
        self.data[sfr::PRODH as usize] = (p >> 8) as u8;
    }

    fn literal(&mut self, op: LitOp, k: u8) {
        let w = self.w();
        match op {
            LitOp::Movlw => self.set_w(k),
            LitOp::Retlw => {
                self.set_w(k);
                self.ret(false);
                self.cycles += 1;
            }
            LitOp::Mullw => self.multiply(k),
            LitOp::Addlw | LitOp::Sublw => {
                let (r, flags) = if op == LitOp::Addlw { add(w, k, 0) } else { add(k, !w, 1) };
                self.set_w(r);
                self.flags(ARITH, flags);
            }
            LitOp::Andlw | LitOp::Iorlw | LitOp::Xorlw => {
                let r = match op {
                    LitOp::Andlw => w & k,
                    LitOp::Iorlw => w | k,
                    _ => w ^ k,
                };
                self.set_w(r);
                self.flags(Z | N, zn(r));
            }
        }
    }
}

fn with((r, flags): (u8, u8), mask: u8) -> (u8, u8, u8) {
    (r, mask, flags)
}
