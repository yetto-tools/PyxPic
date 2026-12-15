//! Cada instrucción, codificada igual que `pic-as`. `isa.golden` guarda los bytes de `pic-as` para comparar sin XC8; con
//! `PYXPIC_TEST_PIC_AS` y `PYXPIC_TEST_XC8_DFP_PIC18` (carpeta `xc8` del DFP `PIC18Fxxxx`) se comparan también con `pic-as`.
//! La variable es distinta de `PYXPIC_TEST_XC8_DFP`, que apunta al DFP de PIC16.

use pyxpic_pic18::isa::*;

fn hex(value: u32) -> String {
    format!("0x{value:X}")
}

/// Todas las formas, con su texto en PIC-AS. `at` es la dirección (en palabras) donde queda la instrucción.
fn cases() -> Vec<(String, Instr)> {
    use Access::{Banked, Common};
    let mut out: Vec<(String, Instr)> = Vec::new();
    let mut at = 0u32;
    let mut push = |text: String, i: Instr, at: &mut u32| {
        *at += i.encode().unwrap().len() as u32;
        out.push((text, i));
    };
    let acc = |a: Access| if a == Common { "c" } else { "b" };
    let dst = |d: Dest| if d == Dest::W { "w" } else { "f" };
    use ByteOp::*;
    for op in [Addwf, Addwfc, Andwf, Comf, Decf, Decfsz, Dcfsnz, Incf, Incfsz, Infsnz, Iorwf, Movf, Rlcf, Rlncf, Rrcf, Rrncf, Subfwb, Subwf, Subwfb, Swapf, Xorwf] {
        for (f, d, a) in [(0x00, Dest::W, Common), (0x5A, Dest::F, Common), (0xFF, Dest::W, Banked), (0x80, Dest::F, Banked)] {
            push(format!("{op:?} {},{},{}", hex(f as u32), dst(d), acc(a)), Instr::Byte { op, f, d, a }, &mut at);
        }
    }
    use FileOp::*;
    for op in [Clrf, Cpfseq, Cpfsgt, Cpfslt, Movwf, Mulwf, Negf, Setf, Tstfsz] {
        for (f, a) in [(0x00, Common), (0xA5, Banked)] {
            push(format!("{op:?} {},{}", hex(f as u32), acc(a)), Instr::File { op, f, a }, &mut at);
        }
    }
    for (src, dst) in [(0x000, 0x001), (0x123, 0xABC), (0x7FF, 0xF80), (0xFFF, 0xFFF)] {
        push(format!("MOVFF {},{}", hex(src as u32), hex(dst as u32)), Instr::Movff { src, dst }, &mut at);
    }
    use BitOp::*;
    for op in [Bcf, Bsf, Btfsc, Btfss, Btg] {
        for (f, b, a) in [(0x00, 0, Common), (0x81, 5, Banked), (0xFF, 7, Common)] {
            push(format!("{op:?} {},{b},{}", hex(f as u32), acc(a)), Instr::Bit { op, f, b, a }, &mut at);
        }
    }
    // el destino de un salto relativo, en bytes desde el principio de la sección
    let target = |at: u32, offset: i32| format!("start+{}", (at as i32 + 1 + offset) * 2);
    // NOPs de relleno: los saltos hacia atrás necesitan sitio
    for _ in 0..1100 {
        push("NOP".into(), Instr::Simple(Simple::Nop), &mut at);
    }
    use Cond::*;
    for (name, cond) in [("BZ", Z), ("BNZ", Nz), ("BC", C), ("BNC", Nc), ("BOV", Ov), ("BNOV", Nov), ("BN", N), ("BNN", Nn)] {
        for offset in [-128, -1, 0, 127] {
            push(format!("{name} {}", target(at, offset)), Instr::Branch { cond, offset }, &mut at);
        }
    }
    for offset in [-1024, -1, 0, 1023] {
        push(format!("BRA {}", target(at, offset)), Instr::Bra { offset }, &mut at);
        push(format!("RCALL {}", target(at, offset)), Instr::Rcall { offset }, &mut at);
    }
    for addr in [0, 0x123, 0x3FFF] {
        push(format!("GOTO {}", hex(addr * 2)), Instr::Goto { addr }, &mut at);
        push(format!("CALL {}", hex(addr * 2)), Instr::Call { addr, fast: false }, &mut at);
        push(format!("CALL {},1", hex(addr * 2)), Instr::Call { addr, fast: true }, &mut at);
    }
    use LitOp::*;
    for op in [Addlw, Andlw, Iorlw, Movlw, Mullw, Retlw, Sublw, Xorlw] {
        for k in [0x00, 0x5A, 0xFF] {
            push(format!("{op:?} {}", hex(k as u32)), Instr::Lit { op, k }, &mut at);
        }
    }
    for bank in [0, 7, 15] {
        push(format!("MOVLB {bank}"), Instr::Movlb { bank }, &mut at);
    }
    for (fsr, k) in [(0, 0x000), (1, 0x123), (2, 0x7FF), (2, 0xFFF)] {
        push(format!("LFSR {fsr},{}", hex(k as u32)), Instr::Lfsr { fsr, k }, &mut at);
    }
    for s in [Simple::Nop, Simple::Sleep, Simple::Clrwdt, Simple::Push, Simple::Pop, Simple::Daw, Simple::Reset] {
        push(format!("{s:?}"), Instr::Simple(s), &mut at);
    }
    for fast in [false, true] {
        push(format!("RETFIE {}", fast as u8), Instr::Retfie { fast }, &mut at);
        push(format!("RETURN {}", fast as u8), Instr::Return { fast }, &mut at);
    }
    for (suffix, p) in [("*", TablePtr::Keep), ("*+", TablePtr::PostInc), ("*-", TablePtr::PostDec), ("+*", TablePtr::PreInc)] {
        push(format!("TBLRD{suffix}"), Instr::Tblrd(p), &mut at);
        push(format!("TBLWT{suffix}"), Instr::Tblwt(p), &mut at);
    }
    out
}

#[test]
fn datasheet_examples_and_ranges() {
    let words = |i: Instr| i.encode().unwrap();
    assert_eq!(words(Instr::Goto { addr: 0x1234 }), [0xEF34, 0xF012]);
    assert_eq!(words(Instr::Lit { op: LitOp::Movlw, k: 0x5A }), [0x0E5A]);
    assert_eq!(words(Instr::Bit { op: BitOp::Btg, f: 0x8A, b: 0, a: Access::Common }), [0x708A]);
    assert_eq!(words(Instr::Bra { offset: -1 }), [0xD7FF]);
    for bad in [Instr::Branch { cond: Cond::Z, offset: 128 }, Instr::Bra { offset: -1025 }, Instr::Movlb { bank: 16 }, Instr::Movff { src: 0x1000, dst: 0 }] {
        assert!(bad.encode().is_err(), "{bad:?}");
    }
    assert!(cases().len() > 200);
}

/// Bytes de programa de un Intel HEX (sin los registros de configuración).
fn program(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut high = 0usize;
    for line in text.lines() {
        let bytes: Vec<u8> = (1..line.trim().len()).step_by(2).map(|i| u8::from_str_radix(&line[i..i + 2], 16).unwrap()).collect();
        let (n, addr, kind) = (bytes[0] as usize, (bytes[1] as usize) << 8 | bytes[2] as usize, bytes[3]);
        if kind == 4 {
            high = ((bytes[4] as usize) << 8 | bytes[5] as usize) << 16;
        } else if kind == 0 && high == 0 {
            if out.len() < addr + n {
                out.resize(addr + n, 0xFF);
            }
            out[addr..addr + n].copy_from_slice(&bytes[4..4 + n]);
        }
    }
    out
}

#[test]
fn pic_as_encodes_every_instruction_the_same() {
    let (Ok(pic_as), Ok(dfp)) = (std::env::var("PYXPIC_TEST_PIC_AS"), std::env::var("PYXPIC_TEST_XC8_DFP_PIC18")) else {
        eprintln!("comparación XC8 omitida: configurar PYXPIC_TEST_PIC_AS y PYXPIC_TEST_XC8_DFP_PIC18");
        return;
    };
    let cases = cases();
    let dir = std::env::temp_dir().join(format!("pyxpic-pic18-isa-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut source = String::from("PROCESSOR 18F2550\nPSECT resetVec,class=CODE,reloc=2,abs\nORG 0\nstart:\n");
    for (text, _) in &cases {
        source.push_str(&format!("    {text}\n"));
    }
    source.push_str("END start\n");
    std::fs::write(dir.join("isa.s"), source).unwrap();
    let run = std::process::Command::new(pic_as).current_dir(&dir).arg("-mcpu=18F2550").arg(format!("-mdfp={dfp}")).args(["isa.s", "-o", "isa.hex"]).output().unwrap();
    assert!(run.status.success(), "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
    let official = program(&std::fs::read_to_string(dir.join("isa.hex")).unwrap());
    let mut at = 0;
    for (text, instr) in &cases {
        let ours: Vec<u8> = instr.encode().unwrap().iter().flat_map(|w| w.to_le_bytes()).collect();
        let theirs = official.get(at..at + ours.len()).unwrap_or(&[]);
        assert_eq!(theirs, ours, "{text} (byte {at:#x})");
        at += ours.len();
    }
}

/// Una línea por forma: las palabras en hexadecimal y su texto en PIC-AS.
fn golden() -> String {
    cases().iter().map(|(text, i)| format!("{} ; {text}\n", i.encode().unwrap().iter().map(|w| format!("{w:04X}")).collect::<Vec<_>>().join(" "))).collect()
}

#[test]
fn encodings_match_the_ones_verified_with_pic_as() {
    let saved = include_str!("isa.golden").replace("\r\n", "\n");
    for (line, (ours, theirs)) in golden().lines().zip(saved.lines()).enumerate() {
        assert_eq!(ours, theirs, "línea {}", line + 1);
    }
    assert_eq!(golden().lines().count(), saved.lines().count());
}

/// `cargo test -p pyxpic-pic18 -- --ignored` reescribe `isa.golden`; solo después de que la comparación con `pic-as` pase.
#[test]
#[ignore]
fn write_golden() {
    std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/isa.golden"), golden()).unwrap();
}

/// Las 65536 palabras: la que se decodifica vuelve a codificarse igual (salvo el `NOP` que es una segunda palabra suelta).
#[test]
fn decoding_is_the_inverse_of_encoding() {
    for w in 0..=u16::MAX {
        for second in [0xF000, 0xF0AB, 0xFFFF] {
            let Some((i, words)) = pyxpic_pic18::decode(w, second) else { continue };
            let back = i.encode().unwrap();
            assert_eq!(back.len(), words as usize, "{w:04X}");
            if w >> 12 != 0xF {
                // en LFSR la segunda palabra solo usa 8 bits
                let expected = if matches!(i, Instr::Lfsr { .. }) { second & 0xF0FF } else { second };
                assert_eq!(back, &[w, expected][..words as usize], "{i:?}");
            }
        }
    }
}
