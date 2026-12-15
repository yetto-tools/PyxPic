//! Las instrucciones PIC18 y su codificación.

/// Banco del operando `f`: el Access Bank (`a = 0`) o el que elige `BSR` (`a = 1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Common,
    Banked,
}

/// Destino del resultado: `WREG` o el propio registro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dest {
    W,
    F,
}

/// Operaciones `f, d, a`; el valor es el código de operación de 6 bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByteOp {
    Addwf = 0b001001,
    Addwfc = 0b001000,
    Andwf = 0b000101,
    Comf = 0b000111,
    Decf = 0b000001,
    Decfsz = 0b001011,
    Dcfsnz = 0b010011,
    Incf = 0b001010,
    Incfsz = 0b001111,
    Infsnz = 0b010010,
    Iorwf = 0b000100,
    Movf = 0b010100,
    Rlcf = 0b001101,
    Rlncf = 0b010001,
    Rrcf = 0b001100,
    Rrncf = 0b010000,
    Subfwb = 0b010101,
    Subwf = 0b010111,
    Subwfb = 0b010110,
    Swapf = 0b001110,
    Xorwf = 0b000110,
}

/// Operaciones `f, a`; el valor es el código de operación de 7 bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileOp {
    Clrf = 0b0110101,
    Cpfseq = 0b0110001,
    Cpfsgt = 0b0110010,
    Cpfslt = 0b0110000,
    Movwf = 0b0110111,
    Mulwf = 0b0000001,
    Negf = 0b0110110,
    Setf = 0b0110100,
    Tstfsz = 0b0110011,
}

/// Operaciones de bit `f, b, a`; el valor es el código de operación de 4 bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitOp {
    Bcf = 0b1001,
    Bsf = 0b1000,
    Btfsc = 0b1011,
    Btfss = 0b1010,
    Btg = 0b0111,
}

/// Condición de un salto relativo corto; el valor son los bits 10:8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cond {
    Z = 0,
    Nz = 1,
    C = 2,
    Nc = 3,
    Ov = 4,
    Nov = 5,
    N = 6,
    Nn = 7,
}

/// Operaciones con un literal de 8 bits; el valor es el byte alto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LitOp {
    Addlw = 0x0F,
    Andlw = 0x0B,
    Iorlw = 0x09,
    Movlw = 0x0E,
    Mullw = 0x0D,
    Retlw = 0x0C,
    Sublw = 0x08,
    Xorlw = 0x0A,
}

/// Instrucciones sin operandos; el valor es la palabra completa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Simple {
    Nop = 0x0000,
    Sleep = 0x0003,
    Clrwdt = 0x0004,
    Push = 0x0005,
    Pop = 0x0006,
    Daw = 0x0007,
    Reset = 0x00FF,
}

/// Cómo mueve `TBLPTR` una lectura o escritura de tabla; el valor son los 2 bits bajos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TablePtr {
    /// `*`
    Keep = 0,
    /// `*+`
    PostInc = 1,
    /// `*-`
    PostDec = 2,
    /// `+*`
    PreInc = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Instr {
    Byte {
        op: ByteOp,
        f: u8,
        d: Dest,
        a: Access,
    },
    File {
        op: FileOp,
        f: u8,
        a: Access,
    },
    /// Direcciones de datos completas, de 12 bits.
    Movff {
        src: u16,
        dst: u16,
    },
    Bit {
        op: BitOp,
        f: u8,
        b: u8,
        a: Access,
    },
    Branch {
        cond: Cond,
        offset: i32,
    },
    Bra {
        offset: i32,
    },
    Rcall {
        offset: i32,
    },
    Goto {
        addr: u32,
    },
    /// `fast`: guarda `W`, `STATUS` y `BSR` en los registros sombra.
    Call {
        addr: u32,
        fast: bool,
    },
    Lit {
        op: LitOp,
        k: u8,
    },
    Movlb {
        bank: u8,
    },
    Lfsr {
        fsr: u8,
        k: u16,
    },
    Simple(Simple),
    Retfie {
        fast: bool,
    },
    Return {
        fast: bool,
    },
    Tblrd(TablePtr),
    Tblwt(TablePtr),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncodeError(pub &'static str);

impl std::fmt::Display for EncodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "operando fuera de rango: {}", self.0)
    }
}

impl std::error::Error for EncodeError {}

fn check(ok: bool, what: &'static str) -> Result<(), EncodeError> {
    ok.then_some(()).ok_or(EncodeError(what))
}

/// El desplazamiento en complemento a dos de `bits` bits.
fn relative(offset: i32, bits: u32) -> Result<u16, EncodeError> {
    let half = 1i32 << (bits - 1);
    check((-half..half).contains(&offset), "salto relativo")?;
    Ok((offset & ((1 << bits) - 1)) as u16)
}

impl Instr {
    /// Las palabras de la instrucción: una o dos.
    pub fn encode(&self) -> Result<Vec<u16>, EncodeError> {
        let a = |x: Access| (x == Access::Banked) as u16;
        let one = |w: u16| Ok(vec![w]);
        // la segunda palabra de una instrucción doble empieza por 1111: ejecutada sola es un NOP
        let two = |first: u16, second: u16| Ok(vec![first, 0xF000 | second]);
        match *self {
            Instr::Byte { op, f, d, a: x } => one((op as u16) << 10 | ((d == Dest::F) as u16) << 9 | a(x) << 8 | f as u16),
            Instr::File { op, f, a: x } => one((op as u16) << 9 | a(x) << 8 | f as u16),
            Instr::Movff { src, dst } => {
                check(src < 0x1000 && dst < 0x1000, "dirección de datos de MOVFF")?;
                two(0xC000 | src, dst)
            }
            Instr::Bit { op, f, b, a: x } => {
                check(b < 8, "número de bit")?;
                one((op as u16) << 12 | (b as u16) << 9 | a(x) << 8 | f as u16)
            }
            Instr::Branch { cond, offset } => one(0xE000 | (cond as u16) << 8 | relative(offset, 8)?),
            Instr::Bra { offset } => one(0xD000 | relative(offset, 11)?),
            Instr::Rcall { offset } => one(0xD800 | relative(offset, 11)?),
            Instr::Goto { addr } => {
                check(addr < 1 << 20, "dirección de programa")?;
                two(0xEF00 | (addr & 0xFF) as u16, (addr >> 8) as u16)
            }
            Instr::Call { addr, fast } => {
                check(addr < 1 << 20, "dirección de programa")?;
                two(0xEC00 | (fast as u16) << 8 | (addr & 0xFF) as u16, (addr >> 8) as u16)
            }
            Instr::Lit { op, k } => one((op as u16) << 8 | k as u16),
            Instr::Movlb { bank } => {
                check(bank < 16, "banco")?;
                one(0x0100 | bank as u16)
            }
            Instr::Lfsr { fsr, k } => {
                check(fsr < 3 && k < 0x1000, "LFSR")?;
                two(0xEE00 | (fsr as u16) << 4 | k >> 8, k & 0xFF)
            }
            Instr::Simple(s) => one(s as u16),
            Instr::Retfie { fast } => one(0x0010 | fast as u16),
            Instr::Return { fast } => one(0x0012 | fast as u16),
            Instr::Tblrd(p) => one(0x0008 | p as u16),
            Instr::Tblwt(p) => one(0x000C | p as u16),
        }
    }
}
