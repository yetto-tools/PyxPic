//! De palabras a [`Instr`]: la inversa de [`Instr::encode`].

use crate::isa::*;

const BYTE: [ByteOp; 21] = {
    use ByteOp::*;
    [Addwf, Addwfc, Andwf, Comf, Decf, Decfsz, Dcfsnz, Incf, Incfsz, Infsnz, Iorwf, Movf, Rlcf, Rlncf, Rrcf, Rrncf, Subfwb, Subwf, Subwfb, Swapf, Xorwf]
};
const FILE: [FileOp; 9] = {
    use FileOp::*;
    [Clrf, Cpfseq, Cpfsgt, Cpfslt, Movwf, Mulwf, Negf, Setf, Tstfsz]
};
const LIT: [LitOp; 8] = {
    use LitOp::*;
    [Addlw, Andlw, Iorlw, Movlw, Mullw, Retlw, Sublw, Xorlw]
};

/// La instrucción que empieza en `first` y cuántas palabras ocupa; `second` es la palabra siguiente. `None` si no es una instrucción
/// del juego clásico (o le falta su segunda palabra). Una palabra `1111 ....` suelta es un `NOP`.
pub fn decode(first: u16, second: u16) -> Option<(Instr, u32)> {
    let w = first;
    let f = w as u8;
    let a = if w & 0x100 != 0 { Access::Banked } else { Access::Common };
    let fast = w & 1 != 0;
    let one = |i| Some((i, 1));
    let two = |i| (second >> 12 == 0xF).then_some((i, 2));
    let ptr = [TablePtr::Keep, TablePtr::PostInc, TablePtr::PostDec, TablePtr::PreInc][(w & 3) as usize];
    let simple = |s| one(Instr::Simple(s));
    match w {
        0x0000 => return simple(Simple::Nop),
        0x0003 => return simple(Simple::Sleep),
        0x0004 => return simple(Simple::Clrwdt),
        0x0005 => return simple(Simple::Push),
        0x0006 => return simple(Simple::Pop),
        0x0007 => return simple(Simple::Daw),
        0x00FF => return simple(Simple::Reset),
        0x0008..=0x000B => return one(Instr::Tblrd(ptr)),
        0x000C..=0x000F => return one(Instr::Tblwt(ptr)),
        0x0010 | 0x0011 => return one(Instr::Retfie { fast }),
        0x0012 | 0x0013 => return one(Instr::Return { fast }),
        0x0100..=0x010F => return one(Instr::Movlb { bank: f }),
        _ => {}
    }
    let high = (w >> 8) as u8;
    if let Some(op) = LIT.into_iter().find(|op| *op as u8 == high) {
        return one(Instr::Lit { op, k: f });
    }
    let relative = |bits: u32| ((w as i32) << (32 - bits)) >> (32 - bits);
    let long = ((second & 0xFFF) as u32) << 8 | f as u32;
    match w >> 12 {
        0xC => return two(Instr::Movff { src: w & 0xFFF, dst: second & 0xFFF }),
        0xD => return one(if w & 0x800 == 0 { Instr::Bra { offset: relative(11) } } else { Instr::Rcall { offset: relative(11) } }),
        0xE => {
            return match high & 0x0F {
                c @ 0..=7 => {
                    use Cond::*;
                    one(Instr::Branch { cond: [Z, Nz, C, Nc, Ov, Nov, N, Nn][c as usize], offset: relative(8) })
                }
                0xC | 0xD => two(Instr::Call { addr: long, fast: w & 0x100 != 0 }),
                0xE if w & 0xC0 == 0 && f >> 4 < 3 => two(Instr::Lfsr { fsr: f >> 4, k: (f as u16 & 0xF) << 8 | (second & 0xFF) }),
                0xF => two(Instr::Goto { addr: long }),
                _ => None,
            };
        }
        0xF => return simple(Simple::Nop),
        0x7..=0xB => {
            let op = [BitOp::Btg, BitOp::Bsf, BitOp::Bcf, BitOp::Btfss, BitOp::Btfsc][(w >> 12) as usize - 7];
            return one(Instr::Bit { op, f, b: ((w >> 9) & 7) as u8, a });
        }
        _ => {}
    }
    if let Some(op) = FILE.into_iter().find(|op| *op as u16 == w >> 9) {
        return one(Instr::File { op, f, a });
    }
    let d = if w & 0x200 != 0 { Dest::F } else { Dest::W };
    BYTE.into_iter().find(|op| *op as u16 == w >> 10).and_then(|op| one(Instr::Byte { op, f, d, a }))
}
