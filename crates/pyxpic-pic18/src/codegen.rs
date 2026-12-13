//! IR → PIC18 (docs/plan-pic18.md, fase D): el lenguaje, GPIO, registros y esperas; sin periféricos, interrupciones, punteros ni ensamblador en línea.
//!
//! Cada variable tiene su dirección fija y la RAM es lineal desde 000h: los primeros bytes (Access Bank) son del compilador y detrás van
//! globales, locales, temporales y arreglos. `mem` pone el `MOVLB` cuando la dirección lo pide, así que detrás de un salto de una palabra
//! (`BTFSC`, `CPFSEQ`...) nunca se emite un operando que pueda necesitarlo.
// shortcut: la RAM de locales y temporales no se solapa entre funciones; si un programa no cabe en 2 KB, portar `overlay` de PIC14.

use std::collections::{BTreeMap, HashMap};
use std::fmt;

use pyxpic_ir::ir::{AddrTarget, BinOp, BitsOp, CmpOp, DelayUnit, Function, Inst, Module, Operand, Pin, Place, RegCall, RegOp, Terminator, Type, UnaryOp};

use crate::isa::{Access, BitOp, ByteOp, Cond, Dest, FileOp, Instr, LitOp, Simple, TablePtr};

// Registros del núcleo (DS39632E, tabla 5-1), en el Access Bank de todos los PIC18 clásicos.
const STATUS: u16 = 0xFD8;
const PRODL: u16 = 0xFF3;
const PRODH: u16 = 0xFF4;
const TABLAT: u16 = 0xFF5;
const TBLPTRL: u16 = 0xFF6;
const INDF0: u16 = 0xFEF;
const POSTINC0: u16 = 0xFEE;
const FSR0L: u16 = 0xFE9;
const FSR0H: u16 = 0xFEA;
const C: u8 = 0;

// Reparto del Access Bank (000h-05Fh).
const SCRATCH: u16 = 0x00; // 12 bytes: resultado y operandos de una operación
const RETV: u16 = 0x0C; // 4 bytes: valor devuelto
const DELAY: u16 = 0x10; // 5 bytes: 3 contadores y la cantidad variable
const RT_A: u16 = 0x15; // división: dividendo y cociente
const RT_B: u16 = 0x19; // divisor
const RT_R: u16 = 0x1D; // resto
const RT_CNT: u16 = 0x21;
const RT_SIGN: u16 = 0x22; // bit 0: negar el cociente; bit 1: negar el resto
const DATA_START: u16 = 0x23;

const STACK_LEVELS: usize = 31;

#[derive(Clone, Debug)]
pub struct Options {
    /// Nombre del dispositivo (`PIC18F2550`).
    pub device: String,
    pub program_words: u32,
    /// Bytes de RAM de propósito general, seguidos desde 000h.
    pub ram_bytes: u16,
    /// `registers.json` del Device Pack: puertos y conversor por nombre.
    pub registers: pyxpic_device::Registers,
    /// Ciclos de instrucción por segundo (FOSC/4 de la CPU, ya con `PLLDIV`/`CPUDIV`); sin él no hay esperas.
    pub fcy: Option<u32>,
    /// Lo que el arranque escribe en `OSCCON` para la frecuencia del oscilador interno.
    pub osccon: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodegenError {
    Unsupported(String),
    Device(String),
    NoMain,
    NoRam { needed: usize, available: usize },
    TooLarge { words: usize },
}

impl fmt::Display for CodegenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CodegenError::Unsupported(s) => write!(f, "PyxPic todavía no genera para PIC18: {s}"),
            CodegenError::Device(s) => write!(f, "{s}"),
            CodegenError::NoMain => write!(f, "falta la función main"),
            CodegenError::NoRam { needed, available } => write!(f, "no cabe en la RAM: hacen falta {needed} bytes y hay {available}"),
            CodegenError::TooLarge { words } => write!(f, "el programa no cabe en la memoria: {words} palabras"),
        }
    }
}

impl std::error::Error for CodegenError {}

#[derive(Debug)]
pub struct Compiled {
    /// La memoria de programa desde la dirección 0, byte bajo primero.
    pub program: Vec<u8>,
    /// (nombre, dirección, tipo) de cada global.
    pub globals: Vec<(String, u16, Type)>,
    /// (nombre, dirección, elementos) de cada arreglo.
    pub arrays: Vec<(String, u16, usize)>,
    pub ram_bytes: usize,
}

fn unsupported<T>(msg: impl Into<String>) -> Result<T, CodegenError> {
    Err(CodegenError::Unsupported(msg.into()))
}

/// `true` si el chip usa el juego clásico: núcleo `pic18`, datos en 12 bits y los SFR en el banco 15 (los K42/K83/Q los tienen más arriba
/// y usan otras instrucciones).
pub fn is_supported(core: &str, registers: &pyxpic_device::Registers) -> bool {
    core == "pic18"
        && registers.registers.iter().flat_map(|r| &r.addresses).all(|a| a.0 <= 0xFFF)
        && registers.registers.iter().any(|r| r.name == "STATUS" && r.addresses.iter().any(|a| a.0 == u32::from(STATUS)))
}

// ---- ensamblado con etiquetas ----------------------------------------------------------------

type Label = usize;

enum Item {
    Inst(Instr),
    Label(Label),
    Goto(Label),
    Call(Label),
    Branch(Cond, Label),
    Bra(Label),
    /// `MOVLW` con el byte `n` de la dirección en bytes de la etiqueta más `add`.
    AddrByte(Label, u8),
    /// Bytes constantes en la memoria de programa.
    Data(Vec<u8>),
    Org(u32),
}

impl Item {
    fn words(&self) -> u32 {
        match self {
            Item::Inst(Instr::Movff { .. } | Instr::Lfsr { .. } | Instr::Goto { .. } | Instr::Call { .. }) | Item::Goto(_) | Item::Call(_) => 2,
            Item::Inst(_) | Item::Branch(..) | Item::Bra(_) | Item::AddrByte(..) => 1,
            Item::Data(d) => d.len().div_ceil(2) as u32,
            Item::Label(_) | Item::Org(_) => 0,
        }
    }
}

fn assemble(items: &[Item], labels: usize, program_words: u32) -> Result<Vec<u8>, CodegenError> {
    let mut at = vec![0u32; labels];
    let mut pc = 0;
    for it in items {
        match it {
            Item::Label(l) => at[*l] = pc,
            Item::Org(a) => pc = *a,
            _ => pc += it.words(),
        }
    }
    if pc > program_words {
        return Err(CodegenError::TooLarge { words: pc as usize });
    }
    let mut out = Vec::with_capacity(pc as usize * 2);
    for it in items {
        let pc = (out.len() / 2) as u32;
        let offset = |l: Label| at[l] as i32 - pc as i32 - 1;
        let inst = match it {
            Item::Label(_) => continue,
            Item::Org(a) => {
                out.resize(*a as usize * 2, 0xFF);
                continue;
            }
            Item::Data(d) => {
                out.extend_from_slice(d);
                out.resize(out.len().next_multiple_of(2), 0xFF);
                continue;
            }
            Item::Inst(i) => *i,
            Item::Goto(l) => Instr::Goto { addr: at[*l] },
            Item::Call(l) => Instr::Call { addr: at[*l], fast: false },
            Item::Branch(cond, l) => Instr::Branch { cond: *cond, offset: offset(*l) },
            Item::Bra(l) => Instr::Bra { offset: offset(*l) },
            Item::AddrByte(l, n) => Instr::Lit { op: LitOp::Movlw, k: ((at[*l] * 2) >> (8 * n)) as u8 },
        };
        let words = inst.encode().map_err(|e| CodegenError::Device(format!("error interno: {e}")))?;
        out.extend(words.iter().flat_map(|w| w.to_le_bytes()));
    }
    Ok(out)
}

// ---- generador -------------------------------------------------------------------------------

/// Un byte de un operando: constante o dirección de datos.
#[derive(Clone, Copy)]
enum B {
    Imm(u8),
    Reg(u16),
}

struct Gen<'a> {
    m: &'a Module,
    opts: &'a Options,
    items: Vec<Item>,
    labels: usize,
    /// Banco que se sabe que tiene `BSR`; se olvida en cada etiqueta y llamada.
    bsr: Option<u8>,
    globals: Vec<u16>,
    arrays: Vec<u16>,
    /// (función, local) y (función, temporal) -> dirección.
    locals: HashMap<(usize, u32), u16>,
    temps: HashMap<(usize, u32), u16>,
    fn_labels: HashMap<usize, Label>,
    roms: BTreeMap<usize, Label>,
    /// (bytes, con signo) -> rutina de división.
    divs: BTreeMap<(usize, bool), Label>,
    cur: usize,
}

fn size(ty: Type) -> usize {
    ty.bits().div_ceil(8).max(1) as usize
}

impl<'a> Gen<'a> {
    fn f(&self) -> &'a Function {
        &self.m.functions[self.cur]
    }

    fn label(&mut self) -> Label {
        self.labels += 1;
        self.labels - 1
    }

    fn place(&mut self, l: Label) {
        self.bsr = None;
        self.items.push(Item::Label(l));
    }

    fn i(&mut self, inst: Instr) {
        self.items.push(Item::Inst(inst));
    }

    fn goto(&mut self, l: Label) {
        self.items.push(Item::Goto(l));
    }

    fn call(&mut self, l: Label) {
        self.items.push(Item::Call(l));
        self.bsr = None;
    }

    fn branch(&mut self, cond: Cond, l: Label) {
        self.items.push(Item::Branch(cond, l));
    }

    fn bra(&mut self, l: Label) {
        self.items.push(Item::Bra(l));
    }

    /// Los operandos `f, a` de una dirección de datos, con el `MOVLB` delante si hace falta.
    fn mem(&mut self, addr: u16) -> (u8, Access) {
        if !(0x60..0xF60).contains(&addr) {
            return (addr as u8, Access::Common);
        }
        let bank = (addr >> 8) as u8;
        if self.bsr != Some(bank) {
            self.i(Instr::Movlb { bank });
            self.bsr = Some(bank);
        }
        (addr as u8, Access::Banked)
    }

    fn byte(&mut self, op: ByteOp, addr: u16, d: Dest) {
        let (f, a) = self.mem(addr);
        self.i(Instr::Byte { op, f, d, a });
    }

    fn file(&mut self, op: FileOp, addr: u16) {
        let (f, a) = self.mem(addr);
        self.i(Instr::File { op, f, a });
    }

    fn bit(&mut self, op: BitOp, addr: u16, b: u8) {
        let (f, a) = self.mem(addr);
        self.i(Instr::Bit { op, f, b, a });
    }

    fn lit(&mut self, op: LitOp, k: u8) {
        self.i(Instr::Lit { op, k });
    }

    fn movlw(&mut self, k: u8) {
        self.lit(LitOp::Movlw, k);
    }

    fn movff(&mut self, src: u16, dst: u16) {
        self.i(Instr::Movff { src, dst });
    }

    /// W = b (sin tocar C).
    fn ld(&mut self, b: B) {
        match b {
            B::Imm(k) => self.movlw(k),
            B::Reg(r) => self.byte(ByteOp::Movf, r, Dest::W),
        }
    }

    fn st(&mut self, r: u16) {
        self.file(FileOp::Movwf, r);
    }

    /// dst = b.
    fn mov(&mut self, b: B, dst: u16) {
        match b {
            B::Imm(0) => self.file(FileOp::Clrf, dst),
            B::Imm(k) => {
                self.movlw(k);
                self.st(dst);
            }
            B::Reg(r) if r != dst => self.movff(r, dst),
            B::Reg(_) => {}
        }
    }

    /// Una dirección con el valor de `b`: la suya, o `tmp` si es una constante (pisa W).
    fn as_reg(&mut self, b: B, tmp: u16) -> u16 {
        match b {
            B::Reg(r) => r,
            B::Imm(k) => {
                self.movlw(k);
                self.st(tmp);
                tmp
            }
        }
    }

    fn place_addr(&self, p: Place) -> u16 {
        match p {
            Place::Global(i) => self.globals[i as usize],
            Place::Local(i) => self.locals[&(self.cur, i)],
            Place::Temp(i) => self.temps[&(self.cur, i)],
        }
    }

    fn ty_of(&self, op: &Operand) -> Type {
        self.m.operand_ty(self.f(), op)
    }

    fn regs(&self, p: Place) -> Vec<u16> {
        let base = self.place_addr(p);
        (0..size(self.m.place_ty(self.f(), p)) as u16).map(|k| base + k).collect()
    }

    fn bytes(&self, op: &Operand) -> Vec<B> {
        match *op {
            Operand::Const { value, ty } => (0..size(ty)).map(|k| B::Imm((value >> (8 * k)) as u8)).collect(),
            Operand::Place(p) => self.regs(p).into_iter().map(B::Reg).collect(),
        }
    }

    /// d = 1 si la bandera (`C` o `Z`, según `when`) lo dice; 0 si no.
    fn flag_to(&mut self, d: u16, when: Cond) {
        let end = self.label();
        let not = match when {
            Cond::C => Cond::Nc,
            Cond::Nc => Cond::C,
            Cond::Z => Cond::Nz,
            _ => Cond::Z,
        };
        self.movlw(0);
        self.branch(not, end);
        self.movlw(1);
        self.place(end);
        self.st(d);
    }

    /// Z = 1 si todos los bytes son cero.
    fn test_zero(&mut self, v: &[B]) {
        self.ld(v[0]);
        if let B::Imm(k) = v[0] {
            self.lit(LitOp::Iorlw, k); // MOVLW no toca Z
        }
        for &b in &v[1..] {
            match b {
                B::Imm(k) => self.lit(LitOp::Iorlw, k),
                B::Reg(r) => self.byte(ByteOp::Iorwf, r, Dest::W),
            }
        }
    }

    fn add_sub(&mut self, add: bool, d: &[u16], l: &[B], r: &[B]) {
        for i in 0..d.len() {
            // MOVF y MOVLW no tocan C: el acarreo del byte anterior llega entero
            if add {
                let other = self.as_reg(r[i], SCRATCH);
                self.ld(l[i]);
                self.byte(if i == 0 { ByteOp::Addwf } else { ByteOp::Addwfc }, other, Dest::W);
            } else {
                let from = self.as_reg(l[i], SCRATCH);
                self.ld(r[i]);
                self.byte(if i == 0 { ByteOp::Subwf } else { ByteOp::Subwfb }, from, Dest::W);
            }
            self.st(d[i]);
        }
    }

    /// Un bit de desplazamiento sobre `d`.
    fn shift_step(&mut self, d: &[u16], left: bool, signed: bool) {
        if left {
            self.bit(BitOp::Bcf, STATUS, C);
            for &r in d {
                self.byte(ByteOp::Rlcf, r, Dest::F);
            }
        } else {
            if signed {
                self.byte(ByteOp::Rlcf, d[d.len() - 1], Dest::W); // C = el signo
            } else {
                self.bit(BitOp::Bcf, STATUS, C);
            }
            for &r in d.iter().rev() {
                self.byte(ByteOp::Rrcf, r, Dest::F);
            }
        }
    }

    fn shift(&mut self, dst: Place, op: BinOp, lhs: &Operand, rhs: &Operand) {
        let d = self.regs(dst);
        let (left, signed) = (op == BinOp::Shl, self.m.place_ty(self.f(), dst).is_signed());
        let width = 8 * d.len();
        let l = self.bytes(lhs);
        if let Operand::Const { value, .. } = *rhs {
            for (i, &r) in d.iter().enumerate() {
                self.mov(l[i], r);
            }
            for _ in 0..value.clamp(0, width as i128) {
                self.shift_step(&d, left, signed);
            }
            return;
        }
        // la cantidad se lee antes de escribir `dst`, que puede ser la misma variable
        let count = self.bytes(rhs);
        let n = SCRATCH;
        self.mov(count[0], n);
        if count.len() > 1 {
            let small = self.label();
            self.test_zero(&count[1..]);
            self.branch(Cond::Z, small);
            self.file(FileOp::Setf, n);
            self.place(small);
        }
        self.movlw(width as u8);
        self.file(FileOp::Cpfslt, n); // salta si n < ancho
        self.st(n);
        for (i, &r) in d.iter().enumerate() {
            self.mov(l[i], r);
        }
        let (top, done) = (self.label(), self.label());
        self.place(top);
        self.byte(ByteOp::Movf, n, Dest::F);
        self.branch(Cond::Z, done);
        self.shift_step(&d, left, signed);
        self.byte(ByteOp::Decf, n, Dest::F);
        self.bra(top);
        self.place(done);
    }

    /// Producto modular de `n` bytes con `MULWF`.
    fn multiply(&mut self, d: &[u16], l: &[B], r: &[B]) {
        let n = d.len();
        let (out, a, b) = (SCRATCH, SCRATCH + 4, SCRATCH + 8);
        for k in 0..n as u16 {
            self.file(FileOp::Clrf, out + k);
            self.mov(l[k as usize], a + k);
            self.mov(r[k as usize], b + k);
        }
        for i in 0..n {
            for j in 0..n - i {
                self.byte(ByteOp::Movf, a + i as u16, Dest::W);
                self.file(FileOp::Mulwf, b + j as u16);
                let k = (i + j) as u16;
                self.byte(ByteOp::Movf, PRODL, Dest::W);
                self.byte(ByteOp::Addwf, out + k, Dest::F);
                if i + j + 1 < n {
                    self.byte(ByteOp::Movf, PRODH, Dest::W);
                    self.byte(ByteOp::Addwfc, out + k + 1, Dest::F);
                    for up in k + 2..n as u16 {
                        self.movlw(0);
                        self.byte(ByteOp::Addwfc, out + up, Dest::F);
                    }
                }
            }
        }
        for (k, &r) in d.iter().enumerate() {
            self.movff(out + k as u16, r);
        }
    }

    fn divide(&mut self, d: &[u16], l: &[B], r: &[B], signed: bool, remainder: bool) {
        let n = d.len();
        for k in 0..n {
            self.mov(l[k], RT_A + k as u16);
            self.mov(r[k], RT_B + k as u16);
        }
        let routine = match self.divs.get(&(n, signed)) {
            Some(&l) => l,
            None => {
                let l = self.label();
                self.divs.insert((n, signed), l);
                l
            }
        };
        self.call(routine);
        let from = if remainder { RT_R } else { RT_A };
        for (k, &r) in d.iter().enumerate() {
            self.movff(from + k as u16, r);
        }
    }

    /// Cambia de signo `n` bytes en su sitio.
    fn negate(&mut self, x: u16, n: usize) {
        for k in 0..n as u16 {
            self.byte(ByteOp::Comf, x + k, Dest::F);
        }
        self.movlw(1);
        self.byte(ByteOp::Addwf, x, Dest::F);
        for k in 1..n as u16 {
            self.movlw(0);
            self.byte(ByteOp::Addwfc, x + k, Dest::F);
        }
    }

    /// División por restas y desplazamientos: `RT_A / RT_B`, cociente en `RT_A` y resto en `RT_R`. Con divisor 0 el cociente son todo
    /// unos y el resto el dividendo (como el intérprete de la IR).
    fn udivmod(&mut self, n: usize) {
        for k in 0..n as u16 {
            self.file(FileOp::Clrf, RT_R + k);
        }
        self.movlw(8 * n as u8);
        self.st(RT_CNT);
        let (top, subtract, next) = (self.label(), self.label(), self.label());
        self.place(top);
        self.bit(BitOp::Bcf, STATUS, C);
        for k in 0..n as u16 {
            self.byte(ByteOp::Rlcf, RT_A + k, Dest::F);
        }
        for k in 0..n as u16 {
            self.byte(ByteOp::Rlcf, RT_R + k, Dest::F);
        }
        self.branch(Cond::C, subtract); // el resto ya no cabe en n bytes: es mayor que el divisor
        for k in 0..n as u16 {
            self.byte(ByteOp::Movf, RT_B + k, Dest::W);
            self.byte(if k == 0 { ByteOp::Subwf } else { ByteOp::Subwfb }, RT_R + k, Dest::W);
        }
        self.branch(Cond::Nc, next);
        self.place(subtract);
        for k in 0..n as u16 {
            self.byte(ByteOp::Movf, RT_B + k, Dest::W);
            self.byte(if k == 0 { ByteOp::Subwf } else { ByteOp::Subwfb }, RT_R + k, Dest::F);
        }
        self.bit(BitOp::Bsf, RT_A, 0);
        self.place(next);
        self.byte(ByteOp::Decfsz, RT_CNT, Dest::F);
        self.bra(top);
    }

    fn emit_divs(&mut self) {
        for ((n, signed), entry) in std::mem::take(&mut self.divs) {
            self.place(entry);
            if !signed {
                self.udivmod(n);
                self.i(Instr::Return { fast: false });
                continue;
            }
            self.file(FileOp::Clrf, RT_SIGN);
            for (x, mask) in [(RT_A, 0b11), (RT_B, 0b01)] {
                let positive = self.label();
                self.bit_test_branch(x + n as u16 - 1, positive);
                self.negate(x, n);
                self.movlw(mask);
                self.byte(ByteOp::Xorwf, RT_SIGN, Dest::F);
                self.place(positive);
            }
            let nonzero = self.label();
            let b: Vec<B> = (0..n as u16).map(|k| B::Reg(RT_B + k)).collect();
            self.test_zero(&b);
            self.branch(Cond::Nz, nonzero);
            self.bit(BitOp::Bcf, RT_SIGN, 0); // x / 0 = -1 sea cual sea el signo de x
            self.place(nonzero);
            self.udivmod(n);
            for (bit, x) in [(0, RT_A), (1, RT_R)] {
                let keep = self.label();
                self.bit(BitOp::Btfss, RT_SIGN, bit);
                self.bra(keep);
                self.negate(x, n);
                self.place(keep);
            }
            self.i(Instr::Return { fast: false });
        }
    }

    /// Salta a `positive` si el bit 7 de `addr` es 0.
    fn bit_test_branch(&mut self, addr: u16, positive: Label) {
        self.byte(ByteOp::Movf, addr, Dest::F); // N = bit 7
        self.branch(Cond::Nn, positive);
    }

    fn binary(&mut self, dst: Place, op: BinOp, lhs: &Operand, rhs: &Operand) -> Result<(), CodegenError> {
        let d = self.regs(dst);
        if matches!(op, BinOp::Shl | BinOp::Shr) {
            self.shift(dst, op, lhs, rhs);
            return Ok(());
        }
        let signed = self.m.place_ty(self.f(), dst).is_signed();
        let (l, r) = (self.bytes(lhs), self.bytes(rhs));
        match op {
            BinOp::Add | BinOp::Sub => self.add_sub(op == BinOp::Add, &d, &l, &r),
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => {
                let (byte, lit) = match op {
                    BinOp::BitAnd => (ByteOp::Andwf, LitOp::Andlw),
                    BinOp::BitOr => (ByteOp::Iorwf, LitOp::Iorlw),
                    _ => (ByteOp::Xorwf, LitOp::Xorlw),
                };
                for i in 0..d.len() {
                    self.ld(l[i]);
                    match r[i] {
                        B::Imm(k) => self.lit(lit, k),
                        B::Reg(x) => self.byte(byte, x, Dest::W),
                    }
                    self.st(d[i]);
                }
            }
            BinOp::Mul => self.multiply(&d, &l, &r),
            BinOp::Div | BinOp::Mod => self.divide(&d, &l, &r, signed, op == BinOp::Mod),
            BinOp::Shl | BinOp::Shr => unreachable!(),
            BinOp::TrueDiv => return unsupported("'/' entre enteros"),
        }
        Ok(())
    }

    fn unary(&mut self, dst: Place, op: UnaryOp, src: &Operand) {
        let (d, s) = (self.regs(dst), self.bytes(src));
        for i in 0..d.len() {
            let x = self.as_reg(s[i], SCRATCH);
            match op {
                UnaryOp::Not => {
                    self.byte(ByteOp::Movf, x, Dest::W);
                    self.lit(LitOp::Xorlw, 1);
                    self.st(d[i]);
                }
                UnaryOp::Invert => {
                    self.byte(ByteOp::Comf, x, Dest::W);
                    self.st(d[i]);
                }
                // -x = ~x + 1
                UnaryOp::Neg => {
                    self.byte(ByteOp::Comf, x, Dest::W);
                    if i == 0 {
                        self.lit(LitOp::Addlw, 1);
                        self.st(d[i]);
                    } else {
                        self.st(d[i]);
                        self.movlw(0);
                        self.byte(ByteOp::Addwfc, d[i], Dest::F);
                    }
                }
            }
        }
    }

    fn compare(&mut self, dst: Place, op: CmpOp, lhs: &Operand, rhs: &Operand) {
        let d = self.regs(dst)[0];
        let signed = self.ty_of(lhs).is_signed();
        let (mut l, mut r) = (self.bytes(lhs), self.bytes(rhs));
        if matches!(op, CmpOp::Eq | CmpOp::Ne) {
            let acc = SCRATCH;
            for i in 0..l.len() {
                let x = self.as_reg(l[i], SCRATCH + 1);
                self.ld(r[i]);
                self.byte(ByteOp::Xorwf, x, Dest::W);
                if l.len() > 1 {
                    if i == 0 {
                        self.st(acc);
                    } else {
                        self.byte(ByteOp::Iorwf, acc, Dest::F);
                    }
                }
            }
            self.flag_to(d, if op == CmpOp::Eq { Cond::Z } else { Cond::Nz });
            return;
        }
        // a - b deja C = (a >= b); Gt y Le intercambian los operandos
        if matches!(op, CmpOp::Gt | CmpOp::Le) {
            std::mem::swap(&mut l, &mut r);
        }
        let hi = l.len() - 1;
        if signed {
            // invertir el bit de signo de los dos convierte la comparación en una sin signo
            for (v, tmp) in [(&mut l, SCRATCH), (&mut r, SCRATCH + 1)] {
                self.ld(v[hi]);
                self.lit(LitOp::Xorlw, 0x80);
                self.st(tmp);
                v[hi] = B::Reg(tmp);
            }
        }
        for i in 0..l.len() {
            let x = self.as_reg(l[i], SCRATCH + 2);
            self.ld(r[i]);
            self.byte(if i == 0 { ByteOp::Subwf } else { ByteOp::Subwfb }, x, Dest::W);
        }
        self.flag_to(d, if matches!(op, CmpOp::Lt | CmpOp::Gt) { Cond::Nc } else { Cond::C });
    }

    fn cast(&mut self, dst: Place, src: &Operand) {
        let (dty, d, s) = (self.m.place_ty(self.f(), dst), self.regs(dst), self.bytes(src));
        if dty == Type::Bool {
            self.test_zero(&s);
            self.flag_to(d[0], Cond::Nz);
            return;
        }
        let signed = self.ty_of(src).is_signed();
        for i in 0..d.len().min(s.len()) {
            self.mov(s[i], d[i]);
        }
        if d.len() <= s.len() {
            return;
        }
        if signed {
            // los bytes que faltan son 00h o FFh según el signo del último
            let end = self.label();
            let top = self.as_reg(s[s.len() - 1], SCRATCH);
            self.byte(ByteOp::Movf, top, Dest::F); // N = signo
            self.movlw(0);
            self.branch(Cond::Nn, end);
            self.movlw(0xFF);
            self.place(end);
            for &r in &d[s.len()..] {
                self.st(r);
            }
        } else {
            for &r in &d[s.len()..] {
                self.file(FileOp::Clrf, r);
            }
        }
    }

    fn call_inst(&mut self, dst: Option<Place>, func: usize, args: &[Operand]) {
        for (i, a) in args.iter().enumerate() {
            let slot = self.locals[&(func, i as u32)];
            let n = size(self.m.functions[func].locals[i].ty);
            for (k, b) in self.bytes(a).into_iter().enumerate().take(n) {
                self.mov(b, slot + k as u16);
            }
        }
        self.call(self.fn_labels[&func]);
        if let Some(d) = dst {
            for (k, r) in self.regs(d).into_iter().enumerate() {
                self.movff(RETV + k as u16, r);
            }
        }
    }

    // ---- puertos -----------------------------------------------------------------------------

    fn reg_addr(&self, name: &str) -> Result<u16, CodegenError> {
        let r = self.opts.registers.registers.iter().find(|r| r.name == name);
        r.map(|r| r.addresses[0].0 as u16).ok_or_else(|| CodegenError::Device(format!("el Device Pack de {} no tiene el registro {name}", self.opts.device)))
    }

    fn port_reg(&self, kind: &str, p: &Pin) -> Result<u16, CodegenError> {
        self.reg_addr(&format!("{kind}{}", p.port))
    }

    fn pin_set(&mut self, pin: &Pin, value: &Operand) -> Result<(), CodegenError> {
        let lat = self.port_reg("LAT", pin)?;
        match self.bytes(value)[0] {
            B::Imm(k) => self.bit(if k != 0 { BitOp::Bsf } else { BitOp::Bcf }, lat, pin.bit),
            B::Reg(r) => {
                // sin parpadeos intermedios: se decide antes de tocar el pin
                let (clear, end) = (self.label(), self.label());
                self.byte(ByteOp::Movf, r, Dest::W);
                self.branch(Cond::Z, clear);
                self.bit(BitOp::Bsf, lat, pin.bit);
                self.bra(end);
                self.place(clear);
                self.bit(BitOp::Bcf, lat, pin.bit);
                self.place(end);
            }
        }
        Ok(())
    }

    fn port_cfg(&mut self, pins: &[usize], output: bool) -> Result<(), CodegenError> {
        let m = self.m;
        let Some(&first) = pins.first() else { return Ok(()) };
        let tris = self.port_reg("TRIS", &m.pins[first])?;
        let mask = pins.iter().fold(0u8, |acc, &i| acc | 1 << m.pins[i].bit);
        if mask == 0xFF {
            self.file(if output { FileOp::Clrf } else { FileOp::Setf }, tris);
        } else {
            self.movlw(if output { !mask } else { mask });
            self.byte(if output { ByteOp::Andwf } else { ByteOp::Iorwf }, tris, Dest::F);
        }
        Ok(())
    }

    /// Tras el reset los pines con canal `ANn` son analógicos: `PCFG = 1111` los deja digitales. Los comparadores ya arrancan apagados
    /// (`CMCON = 07h`).
    fn digitize(&mut self) -> Result<(), CodegenError> {
        if self.m.pins.iter().all(|p| p.analog.is_none()) {
            return Ok(());
        }
        let adcon1 = self.opts.registers.registers.iter().find(|r| r.name == "ADCON1");
        if !adcon1.is_some_and(|r| r.bits.iter().take(4).enumerate().all(|(i, b)| b.as_deref() == Some(&format!("PCFG{i}")))) {
            return unsupported(format!("poner en digital los pines analógicos del {} (su ADCON1 no tiene PCFG3:PCFG0)", self.opts.device));
        }
        let addr = self.reg_addr("ADCON1")?;
        self.movlw(0x0F);
        self.byte(ByteOp::Iorwf, addr, Dest::F);
        Ok(())
    }

    // ---- esperas -----------------------------------------------------------------------------

    fn cycles_for(&self, unit: DelayUnit, n: u128) -> Result<u64, CodegenError> {
        let Some(fcy) = self.opts.fcy else {
            return Err(CodegenError::Device("falta el reloj: declara 'CLOCK' y 'FREQUENCY' para generar las esperas".into()));
        };
        let fcy = u128::from(fcy);
        let cycles = match unit {
            DelayUnit::Cycles => n,
            DelayUnit::Us => (n * fcy + 500_000) / 1_000_000,
            DelayUnit::Ms => (n * fcy + 500) / 1_000,
            DelayUnit::S => n * fcy,
        };
        u64::try_from(cycles).map_err(|_| CodegenError::Device("la espera pedida no cabe en 64 bits de ciclos".into()))
    }

    /// `p` ciclos sin efecto: `BRA` a la instrucción siguiente (2) y un `NOP` si sobra uno.
    fn pad(&mut self, mut p: u64) {
        while p >= 2 {
            let l = self.label();
            self.bra(l);
            self.place(l);
            p -= 2;
        }
        if p == 1 {
            self.i(Instr::Simple(Simple::Nop));
        }
    }

    /// Cuenta atrás con 1 a 3 contadores (valores 1..=256; el 0 vale 256), todos en el Access Bank.
    fn count_loops(&mut self, v: &[u64]) {
        for (i, &k) in v.iter().enumerate() {
            self.movlw((k & 0xFF) as u8);
            self.st(DELAY + i as u16);
        }
        let l = self.label();
        self.place(l);
        for i in 0..v.len() {
            self.byte(ByteOp::Decfsz, DELAY + i as u16, Dest::F);
            self.bra(l);
        }
    }

    /// Código que dura **exactamente** `n` ciclos, con las mismas fórmulas que PIC14 (`DECFSZ` y `BRA` cuestan lo mismo que allí
    /// `DECFSZ` y `GOTO`): un contador `3a+1`, dos `4+3a+770b-769`, tres `6+3a+770b+197122c-197889`, y relleno.
    fn exact_cycles(&mut self, mut n: u64) {
        const BLOCK: u64 = 50_000_000;
        while n > BLOCK {
            self.exact_block(BLOCK);
            n -= BLOCK;
        }
        self.exact_block(n);
    }

    fn exact_block(&mut self, n: u64) {
        if n <= 16 {
            return self.pad(n);
        }
        if n <= 3 * 256 + 1 + 6 {
            let a = ((n - 1) / 3).clamp(1, 256);
            self.count_loops(&[a]);
            return self.pad(n - (3 * a + 1));
        }
        if n <= 4 + (3 * 256 + 770 * 256 - 769) + 6 {
            let r = n + 769 - 4; // = 3a + 770b + relleno
            let b = ((r - 3) / 770).clamp(1, 256);
            let rem = r - 770 * b;
            let a = (rem / 3).clamp(1, 256);
            self.count_loops(&[a, b]);
            return self.pad(rem - 3 * a);
        }
        let r = n + 197_889 - 6; // = 3a + 770b + 197122c + relleno
        let c = ((r - 773) / 197_122).clamp(1, 256);
        let r2 = r - 197_122 * c;
        let b = ((r2 - 3) / 770).clamp(1, 256);
        let rem = r2 - 770 * b;
        let a = (rem / 3).clamp(1, 256);
        self.count_loops(&[a, b, c]);
        self.pad(rem - 3 * a);
    }

    fn delay(&mut self, unit: DelayUnit, amount: &Operand) -> Result<(), CodegenError> {
        if let Operand::Const { value, .. } = *amount {
            let cycles = self.cycles_for(unit, value as u128)?;
            self.exact_cycles(cycles);
            return Ok(());
        }
        // cantidad variable (u16): n vueltas de exactamente 1 unidad
        let per = self.cycles_for(unit, 1)?;
        if per < 7 {
            return unsupported(format!("esperas con cantidad variable a este reloj: una unidad dura {per} ciclos y el bucle necesita al menos 7; usa una constante"));
        }
        let v = self.bytes(amount);
        let (lo, hi) = (DELAY + 3, DELAY + 4);
        self.mov(v[0], lo);
        self.mov(v[1], hi);
        let (top, done) = (self.label(), self.label());
        self.test_zero(&[B::Reg(lo), B::Reg(hi)]);
        self.branch(Cond::Z, done);
        self.place(top);
        self.exact_cycles(per - 7);
        self.byte(ByteOp::Decf, lo, Dest::F); // C = 0 si hubo préstamo
        self.movlw(0);
        self.byte(ByteOp::Subwfb, hi, Dest::F);
        self.test_zero(&[B::Reg(lo), B::Reg(hi)]);
        self.branch(Cond::Nz, top);
        self.i(Instr::Simple(Simple::Nop)); // la última vuelta no salta y cuesta 1 ciclo menos
        self.place(done);
        Ok(())
    }

    // ---- registros, bits, tablas, arreglos y punteros ----------------------------------------

    fn reg(&mut self, call: &RegCall, dst: Option<Place>, arg: Option<&Operand>) {
        let (addr, bit) = (call.addr, call.bit.unwrap_or(0));
        match call.op {
            RegOp::Read => {
                let d = self.regs(dst.expect("Read lleva destino"))[0];
                self.movff(addr, d);
            }
            RegOp::Write => {
                let v = self.bytes(arg.expect("Write lleva valor"))[0];
                self.mov(v, addr);
            }
            RegOp::Set => self.bit(BitOp::Bsf, addr, bit),
            RegOp::Clear => self.bit(BitOp::Bcf, addr, bit),
            RegOp::Toggle => self.bit(BitOp::Btg, addr, bit),
            RegOp::Value => {
                let d = self.regs(dst.expect("Value lleva destino"))[0];
                self.movlw(0);
                self.bit(BitOp::Btfsc, addr, bit);
                self.movlw(1);
                self.st(d);
            }
        }
    }

    fn bits(&mut self, op: BitsOp, dst: Option<Place>, src: Option<&Operand>) {
        match op {
            BitsOp::ClearCarry => self.bit(BitOp::Bcf, STATUS, C),
            BitsOp::SetCarry => self.bit(BitOp::Bsf, STATUS, C),
            BitsOp::Carry => {
                let d = self.regs(dst.expect("Carry lleva destino"))[0];
                self.flag_to(d, Cond::C);
            }
            BitsOp::Swap => {
                let d = self.regs(dst.expect("Swap lleva destino"))[0];
                match self.bytes(src.expect("Swap lleva valor"))[0] {
                    B::Imm(k) => self.mov(B::Imm(k.rotate_left(4)), d),
                    B::Reg(r) if r == d => self.byte(ByteOp::Swapf, r, Dest::F),
                    B::Reg(r) => {
                        self.byte(ByteOp::Swapf, r, Dest::W);
                        self.st(d);
                    }
                }
            }
            BitsOp::RolC | BitsOp::RorC => {
                let B::Reg(r) = self.bytes(src.expect("la rotación lleva una variable"))[0] else { unreachable!("el verificador exige una variable") };
                let rot = if op == BitsOp::RolC { ByteOp::Rlcf } else { ByteOp::Rrcf };
                match dst.map(|d| self.regs(d)[0]) {
                    Some(d) if d != r => {
                        self.byte(rot, r, Dest::W);
                        self.st(d);
                    }
                    _ => self.byte(rot, r, Dest::F),
                }
            }
            BitsOp::BitSet(n) | BitsOp::BitClear(n) | BitsOp::BitTest(n) => {
                let regs = self.bytes(src.expect("el bit lleva una variable"));
                let B::Reg(r) = regs[(n / 8) as usize] else { unreachable!("el verificador exige una variable") };
                match op {
                    BitsOp::BitSet(_) => self.bit(BitOp::Bsf, r, n % 8),
                    BitsOp::BitClear(_) => self.bit(BitOp::Bcf, r, n % 8),
                    _ => {
                        let d = self.regs(dst.expect("BitTest lleva destino"))[0];
                        self.movlw(0);
                        self.bit(BitOp::Btfsc, r, n % 8);
                        self.movlw(1);
                        self.st(d);
                    }
                }
            }
        }
    }

    /// W = el índice, sin pasar de `last`.
    fn clamped(&mut self, index: B, last: usize) {
        match index {
            B::Imm(k) => self.movlw(k.min(last.min(255) as u8)),
            B::Reg(r) if last >= 255 => self.byte(ByteOp::Movf, r, Dest::W),
            B::Reg(r) => {
                let ok = self.label();
                self.byte(ByteOp::Movf, r, Dest::W);
                self.lit(LitOp::Sublw, last as u8); // C = (índice <= último)
                self.byte(ByteOp::Movf, r, Dest::W);
                self.branch(Cond::C, ok);
                self.movlw(last as u8);
                self.place(ok);
            }
        }
    }

    fn rom_get(&mut self, dst: Place, rom: usize, index: &Operand) {
        let d = self.regs(dst)[0];
        let n = self.m.roms[rom].1.len();
        let table = match self.roms.get(&rom) {
            Some(&l) => l,
            None => {
                let l = self.label();
                self.roms.insert(rom, l);
                l
            }
        };
        let index = self.bytes(index)[0];
        self.clamped(index, n - 1);
        // TBLPTR = tabla + W; MOVLW y MOVWF no tocan C
        self.st(SCRATCH);
        for k in 0..3u8 {
            self.items.push(Item::AddrByte(table, k));
            self.st(TBLPTRL + u16::from(k));
        }
        self.byte(ByteOp::Movf, SCRATCH, Dest::W);
        self.byte(ByteOp::Addwf, TBLPTRL, Dest::F);
        for k in 1..3 {
            self.movlw(0);
            self.byte(ByteOp::Addwfc, TBLPTRL + k, Dest::F);
        }
        self.i(Instr::Tblrd(TablePtr::Keep));
        self.movff(TABLAT, d);
    }

    /// FSR0 = primer elemento del arreglo más el índice saturado.
    fn point_array(&mut self, arr: usize, index: B) {
        let n = self.m.arrays[arr].1;
        let base = self.arrays[arr];
        if let B::Imm(k) = index {
            let at = base + (k as usize).min(n - 1) as u16;
            self.i(Instr::Lfsr { fsr: 0, k: at });
            return;
        }
        self.i(Instr::Lfsr { fsr: 0, k: base });
        self.clamped(index, n - 1);
        self.byte(ByteOp::Addwf, FSR0L, Dest::F);
        self.movlw(0);
        self.byte(ByteOp::Addwfc, FSR0H, Dest::F);
    }

    // ---- instrucciones de IR -----------------------------------------------------------------

    fn inst(&mut self, inst: &Inst) -> Result<(), CodegenError> {
        let m = self.m;
        match inst {
            Inst::Line { .. } => {}
            Inst::Copy { dst, src } => {
                let (d, s) = (self.regs(*dst), self.bytes(src));
                for (r, b) in d.into_iter().zip(s) {
                    self.mov(b, r);
                }
            }
            Inst::Unary { dst, op, src } => self.unary(*dst, *op, src),
            Inst::Binary { dst, op, lhs, rhs } => return self.binary(*dst, *op, lhs, rhs),
            Inst::Compare { dst, op, lhs, rhs } => self.compare(*dst, *op, lhs, rhs),
            Inst::Cast { dst, src } => self.cast(*dst, src),
            Inst::Call { dst, func, args } => self.call_inst(*dst, *func, args),
            Inst::PinCfg { pin, output } => self.port_cfg(&[*pin], *output)?,
            Inst::PortCfg { pins, output } => self.port_cfg(pins, *output)?,
            Inst::PinSet { pin, value } => self.pin_set(&m.pins[*pin], value)?,
            Inst::PinToggle { pin } => {
                let p = &m.pins[*pin];
                let lat = self.port_reg("LAT", p)?;
                self.bit(BitOp::Btg, lat, p.bit);
            }
            Inst::PinGet { dst, pin } => {
                let p = &m.pins[*pin];
                let port = self.port_reg("PORT", p)?;
                let d = self.regs(*dst)[0];
                self.movlw(0);
                self.bit(BitOp::Btfsc, port, p.bit);
                self.movlw(1);
                self.st(d);
            }
            Inst::Delay { unit, amount } => self.delay(*unit, amount)?,
            Inst::Reg { call, dst, arg } => self.reg(call, *dst, arg.as_ref()),
            Inst::Bits { op, dst, src } => self.bits(*op, *dst, src.as_ref()),
            Inst::RomGet { dst, rom, index } => self.rom_get(*dst, *rom, index),
            Inst::ArrGet { dst, arr, index } => {
                let index = self.bytes(index)[0];
                self.point_array(*arr, index);
                let d = self.regs(*dst)[0];
                self.movff(INDF0, d);
            }
            Inst::ArrSet { arr, index, value } => {
                let index = self.bytes(index)[0];
                self.point_array(*arr, index);
                let v = self.bytes(value)[0];
                self.mov(v, INDF0);
            }
            // los punteros solo salen del frontend de C, que no compila PIC18
            Inst::AddrOf { .. } | Inst::Load { .. } | Inst::Store { .. } => return unsupported("punteros"),
            Inst::FuncAddr { .. } | Inst::CallIndirect { .. } => return unsupported("un puntero a función sin resolver (falta indirect::resolve antes del backend)"),
            Inst::Timer { .. } => return unsupported("temporizadores"),
            Inst::Adc { .. } => return unsupported("ADC"),
            Inst::Pwm { .. } => return unsupported("PWM"),
            Inst::Eeprom { .. } => return unsupported("EEPROM"),
            Inst::I2c { .. } => return unsupported("I2C"),
            Inst::Spi { .. } => return unsupported("SPI"),
            Inst::Comp { .. } => return unsupported("comparadores"),
            Inst::Uart { .. } => return unsupported("UART"),
        }
        Ok(())
    }

    fn function(&mut self, fi: usize) -> Result<(), CodegenError> {
        self.cur = fi;
        let f = self.f();
        if f.is_interrupt {
            return unsupported("interrupciones");
        }
        if f.asm.is_some() {
            return unsupported("@asm_function (ensamblador en línea)");
        }
        let entry = self.fn_labels[&fi];
        self.place(entry);
        let blocks: Vec<Label> = (0..f.blocks.len()).map(|_| self.label()).collect();
        let live = reachable_blocks(f);
        let order: Vec<usize> = (0..f.blocks.len()).filter(|&b| live[b]).collect();
        for (pos, &b) in order.iter().enumerate() {
            let next = order.get(pos + 1).copied();
            self.place(blocks[b]);
            for inst in &f.blocks[b].insts {
                self.inst(inst)?;
            }
            match &f.blocks[b].term {
                Terminator::Jump(t) => {
                    if Some(*t) != next {
                        self.goto(blocks[*t]);
                    }
                }
                Terminator::Branch { cond, then_bb, else_bb } => match *cond {
                    Operand::Const { value, .. } => {
                        let t = if value != 0 { *then_bb } else { *else_bb };
                        if Some(t) != next {
                            self.goto(blocks[t]);
                        }
                    }
                    Operand::Place(_) => {
                        let c = self.bytes(cond)[0];
                        self.ld(c); // Z = 1 si es falsa
                                    // los saltos condicionales llegan a ±128 palabras: saltan por encima de un GOTO
                        let over = self.label();
                        if Some(*then_bb) == next {
                            self.branch(Cond::Nz, over);
                            self.goto(blocks[*else_bb]);
                            self.place(over);
                        } else {
                            self.branch(Cond::Z, over);
                            self.goto(blocks[*then_bb]);
                            self.place(over);
                            if Some(*else_bb) != next {
                                self.goto(blocks[*else_bb]);
                            }
                        }
                    }
                },
                Terminator::Return(v) => {
                    if let Some(v) = v {
                        for (k, b) in self.bytes(v).into_iter().enumerate() {
                            self.mov(b, RETV + k as u16);
                        }
                    }
                    self.i(Instr::Return { fast: false });
                }
                Terminator::Unreachable => self.i(Instr::Simple(Simple::Sleep)),
            }
        }
        Ok(())
    }

    fn startup(&mut self, main: usize) -> Result<(), CodegenError> {
        let m = self.m;
        // los latches quedan indefinidos tras el reset
        let mut ports: Vec<char> = m.pins.iter().map(|p| p.port).collect();
        ports.sort_unstable();
        ports.dedup();
        for port in ports {
            let lat = self.reg_addr(&format!("LAT{port}"))?;
            self.file(FileOp::Clrf, lat);
        }
        self.digitize()?;
        if let Some(value) = self.opts.osccon {
            let osccon = self.reg_addr("OSCCON")?;
            self.mov(B::Imm(value), osccon);
        }
        for (i, g) in m.globals.iter().enumerate() {
            if m.persistent.contains(&AddrTarget::Global(i as u32)) {
                continue;
            }
            for k in 0..size(g.ty) {
                self.mov(B::Imm((g.init >> (8 * k)) as u8), self.globals[i] + k as u16);
            }
        }
        for (i, &(_, n)) in m.arrays.iter().enumerate() {
            if m.persistent.contains(&AddrTarget::Array(i)) {
                continue;
            }
            let base = self.arrays[i];
            match m.array_inits.get(i).filter(|v| !v.is_empty()) {
                Some(init) => {
                    for (k, &byte) in init.iter().enumerate() {
                        self.mov(B::Imm(byte), base + k as u16);
                    }
                }
                None => {
                    let end = base + n as u16;
                    let top = self.label();
                    self.i(Instr::Lfsr { fsr: 0, k: base });
                    self.place(top);
                    self.file(FileOp::Clrf, POSTINC0);
                    for (reg, byte) in [(FSR0L, end as u8), (FSR0H, (end >> 8) as u8)] {
                        self.movlw(byte);
                        self.file(FileOp::Cpfseq, reg);
                        self.bra(top);
                    }
                }
            }
        }
        for i in (0..m.functions.len()).filter(|&i| m.functions[i].is_init) {
            self.call(self.fn_labels[&i]);
        }
        self.call(self.fn_labels[&main]);
        let halt = self.label();
        self.place(halt);
        self.i(Instr::Simple(Simple::Sleep));
        self.bra(halt);
        Ok(())
    }
}

fn reachable_blocks(f: &Function) -> Vec<bool> {
    let mut seen = vec![false; f.blocks.len()];
    let mut todo = vec![0];
    while let Some(b) = todo.pop() {
        if std::mem::replace(&mut seen[b], true) {
            continue;
        }
        match f.blocks[b].term {
            Terminator::Jump(t) => todo.push(t),
            Terminator::Branch { then_bb, else_bb, .. } => todo.extend([then_bb, else_bb]),
            Terminator::Return(_) | Terminator::Unreachable => {}
        }
    }
    seen
}

/// La profundidad de pila que pide llamar a `f`, y en `live` las funciones que se alcanzan.
fn depth(m: &Module, f: usize, path: &mut Vec<usize>, live: &mut BTreeMap<usize, usize>) -> Result<usize, CodegenError> {
    if let Some(&d) = live.get(&f) {
        return Ok(d);
    }
    if path.contains(&f) {
        return unsupported(format!("recursión (en la función '{}')", m.functions[f].name));
    }
    path.push(f);
    let mut deepest = 0;
    for i in m.functions[f].blocks.iter().flat_map(|b| &b.insts) {
        match i {
            Inst::Call { func, .. } => deepest = deepest.max(depth(m, *func, path, live)?),
            // la rutina de división
            Inst::Binary { op: BinOp::Div | BinOp::Mod, .. } => deepest = deepest.max(1),
            _ => {}
        }
    }
    path.pop();
    live.insert(f, deepest + 1);
    Ok(deepest + 1)
}

pub fn compile(m: &Module, opts: &Options) -> Result<Compiled, CodegenError> {
    if let Some(d) = &m.device {
        if !d.eq_ignore_ascii_case(&opts.device) {
            return Err(CodegenError::Device(format!("el programa declara '{d}' pero se compila para '{}'", opts.device)));
        }
    }
    if !m.absolute.is_empty() {
        return unsupported("variables en una dirección fija");
    }
    if !m.eeprom.is_empty() {
        return unsupported("datos iniciales de la EEPROM");
    }
    let main = m.functions.iter().position(|f| f.name == "main").ok_or(CodegenError::NoMain)?;
    let mut live = BTreeMap::new();
    let roots = (0..m.functions.len()).filter(|&i| i == main || m.functions[i].is_init || m.functions[i].is_interrupt);
    for root in roots {
        let levels = depth(m, root, &mut Vec::new(), &mut live)?;
        if levels > STACK_LEVELS {
            return unsupported(format!("{levels} llamadas anidadas: la pila tiene {STACK_LEVELS} niveles"));
        }
    }

    // ---- RAM ----
    let mut next = usize::from(DATA_START);
    let mut take = |n: usize| {
        let at = next as u16;
        next += n;
        at
    };
    let globals: Vec<u16> = m.globals.iter().map(|g| take(size(g.ty))).collect();
    let (mut locals, mut temps) = (HashMap::new(), HashMap::new());
    for &fi in live.keys() {
        let f = &m.functions[fi];
        for (i, l) in f.locals.iter().enumerate() {
            locals.insert((fi, i as u32), take(size(l.ty)));
        }
        for (i, &t) in f.temps.iter().enumerate() {
            temps.insert((fi, i as u32), take(size(t)));
        }
    }
    let arrays: Vec<u16> = m.arrays.iter().map(|&(_, n)| take(n)).collect();
    if next > usize::from(opts.ram_bytes) {
        return Err(CodegenError::NoRam { needed: next, available: opts.ram_bytes.into() });
    }

    // ---- código ----
    let mut g = Gen { m, opts, items: Vec::new(), labels: 0, bsr: None, globals, arrays, locals, temps, fn_labels: HashMap::new(), roms: BTreeMap::new(), divs: BTreeMap::new(), cur: main };
    for &fi in live.keys() {
        let l = g.label();
        g.fn_labels.insert(fi, l);
    }
    // vectores: reset en 0000h y las dos interrupciones (0008h y 0018h), que el programa no usa
    let start = g.label();
    g.goto(start);
    for vector in [4, 12] {
        g.items.push(Item::Org(vector));
        g.i(Instr::Retfie { fast: false });
    }
    g.place(start);
    g.startup(main)?;
    for &fi in live.keys() {
        g.function(fi)?;
    }
    g.emit_divs();
    for (rom, label) in std::mem::take(&mut g.roms) {
        g.place(label);
        g.items.push(Item::Data(m.roms[rom].1.clone()));
    }

    let program = assemble(&g.items, g.labels, opts.program_words)?;
    Ok(Compiled {
        program,
        globals: m.globals.iter().zip(&g.globals).map(|(x, &a)| (x.name.clone(), a, x.ty)).collect(),
        arrays: m.arrays.iter().zip(&g.arrays).map(|((n, len), &a)| (n.clone(), a, *len)).collect(),
        ram_bytes: next,
    })
}
