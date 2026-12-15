//! El simulador contra programas compilados por XC8 (`cases.hex`, desde `cases.c`; `blink.hex`, desde `examples/c/pic18f2550`).

use pyxpic_pic18::sim::{sfr, Sim};

/// Bytes de programa de un Intel HEX (sin configuración ni EEPROM).
fn program(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut high = 0usize;
    for line in text.lines() {
        let b: Vec<u8> = (1..line.trim().len()).step_by(2).map(|i| u8::from_str_radix(&line[i..i + 2], 16).unwrap()).collect();
        let (n, addr) = (b[0] as usize, (b[1] as usize) << 8 | b[2] as usize);
        if b[3] == 4 {
            high = (b[4] as usize) << 8 | b[5] as usize;
        } else if b[3] == 0 && high == 0 {
            if out.len() < addr + n {
                out.resize(addr + n, 0xFF);
            }
            out[addr..addr + n].copy_from_slice(&b[4..4 + n]);
        }
    }
    out
}

#[test]
fn a_program_compiled_by_xc8_computes_the_right_values() {
    let mut s = Sim::new(&program(include_str!("cases.hex")));
    while s.read(0x2FF) != 0xA5 && s.stopped.is_none() && s.cycles < 2_000_000 {
        s.step();
    }
    assert_eq!((s.stopped.as_deref(), s.read(0x2FF)), (None, 0xA5), "en {:#06x}", s.pc * 2);
    let out = |i: u16| u32::from_le_bytes([0, 1, 2, 3].map(|b| s.read(0x300 + i * 4 + b)));

    // los mismos cálculos, en Rust
    let (s16, u16_, u32_, s32) = (-1234i16, 50000u16, 3_000_000_000u32, -100_000i32);
    let pick = |k: u32| [11, 22, 33, 44, 55, 99, 99][k as usize];
    let mut acc = (0..7).fold(0u32, |a, i| a.wrapping_mul(10).wrapping_add(pick(i)));
    let before = acc;
    for c in b"PyxPic PIC18" {
        acc = (acc << 1) ^ *c as u32;
    }
    let expected: [u32; 19] = [
        44,
        20000,
        (s16 as i32 * 7) as i16 as i32 as u32,
        (u16_ / 7) as u32,
        (u16_ % 7) as u32,
        u32_ / 12345,
        (s32 / 37) as u32,
        (s32 % 37) as u32,
        u32_.wrapping_mul(3),
        u32_ >> 5,
        (s32 >> 3) as u32,
        u16_.wrapping_shl(3) as u32,
        39,
        6765,
        before,
        12,
        acc,
        1 + 2 + 8,
        1234,
    ];
    for (i, want) in expected.into_iter().enumerate() {
        assert_eq!(out(i as u16), want, "out[{i}]");
    }
}

#[test]
fn the_blink_example_toggles_rb0_and_ra5_every_500_ms() {
    let mut s = Sim::new(&program(include_str!("blink.hex")));
    let mut edges = Vec::new();
    let mut last = false;
    while edges.len() < 3 && s.cycles < 10_000_000 {
        s.step();
        let level = s.read(sfr::LATB) & 1 != 0;
        if level != last {
            edges.push(s.cycles);
            last = level;
            // RA5 cambia en la instrucción siguiente
            s.step();
            assert_eq!(s.read(sfr::LATA) & 0x20 != 0, level, "RA5 no sigue a RB0");
        }
    }
    assert_eq!(edges.len(), 3, "{:?}", s.stopped);
    // 20 MHz: 5 millones de ciclos de instrucción por segundo
    for half in edges.windows(2).map(|p| p[1] - p[0]) {
        assert!((2_500_000..2_500_100).contains(&half), "{half} ciclos");
    }
}

/// Lo que XC8 no llega a usar en esos programas, con los ejemplos y reglas de la hoja DS39632E.
mod instructions {
    use pyxpic_pic18::isa::{Access::*, ByteOp::*, Dest::*, *};
    use pyxpic_pic18::sim::{sfr, Sim, C, DC, N, OV, Z};

    fn run(code: &[Instr], setup: &[(u16, u8)], steps: usize) -> Sim {
        let bytes: Vec<u8> = code.iter().flat_map(|i| i.encode().unwrap()).flat_map(u16::to_le_bytes).collect();
        let mut s = Sim::new(&bytes);
        for &(a, v) in setup {
            s.write(a, v);
        }
        for _ in 0..steps {
            s.step();
        }
        s
    }

    fn lit(op: LitOp, k: u8) -> Instr {
        Instr::Lit { op, k }
    }

    fn byte(op: ByteOp, f: u8, d: Dest) -> Instr {
        Instr::Byte { op, f, d, a: Common }
    }

    /// `W = w`, registro 0x10 = `f`, banderas `status`; devuelve (registro, W, STATUS) tras la instrucción.
    fn one(i: Instr, w: u8, f: u8, status: u8) -> (u8, u8, u8) {
        let s = run(&[i], &[(sfr::WREG, w), (0x10, f), (sfr::STATUS, status)], 1);
        assert_eq!(s.stopped, None);
        (s.read(0x10), s.w(), s.status())
    }

    #[test]
    fn arithmetic_flags() {
        assert_eq!(one(byte(Addwf, 0x10, W), 0x7F, 0x01, 0), (0x01, 0x80, DC | OV | N));
        // resta: C y DC son «sin préstamo»
        assert_eq!(one(byte(Subwf, 0x10, F), 2, 3, 0), (1, 2, C | DC));
        assert_eq!(one(byte(Subwf, 0x10, F), 2, 2, 0), (0, 2, C | DC | Z));
        assert_eq!(one(byte(Subwf, 0x10, F), 2, 1, 0), (0xFF, 2, N));
        // W - f - préstamo
        assert_eq!(one(byte(Subfwb, 0x10, F), 6, 3, C), (3, 6, C | DC));
        assert_eq!(one(byte(Subfwb, 0x10, F), 6, 3, 0), (2, 6, C | DC));
        assert_eq!(one(lit(LitOp::Sublw, 2), 3, 0, 0).1, 0xFF);
        assert_eq!(one(byte(Rlncf, 0x10, F), 0, 0x81, 0).0, 0x03);
        assert_eq!(one(byte(Rrncf, 0x10, F), 0, 0x81, 0).0, 0xC0);
        assert_eq!(one(byte(Swapf, 0x10, F), 0, 0xA5, C | Z), (0x5A, 0, C | Z));
        assert_eq!(one(byte(Andwf, 0x10, F), 0x0F, 0xF0, C), (0, 0x0F, C | Z));
        assert_eq!(one(lit(LitOp::Andlw, 0x0F), 0x35, 0, 0).1, 0x05);
        assert_eq!(one(lit(LitOp::Iorlw, 0x0F), 0x35, 0, 0).1, 0x3F);
        assert_eq!(one(Instr::File { op: FileOp::Setf, f: 0x10, a: Common }, 0, 0, 0).0, 0xFF);
        // DAW: 0x99 + 0x99 en BCD = 198
        let s = run(&[lit(LitOp::Movlw, 0x99), lit(LitOp::Addlw, 0x99), Instr::Simple(Simple::Daw)], &[], 3);
        assert_eq!((s.w(), s.status() & C), (0x98, C));
        let s = run(&[lit(LitOp::Movlw, 0x40), lit(LitOp::Mullw, 0x40)], &[], 2);
        assert_eq!((s.read(sfr::PRODH), s.read(sfr::PRODL)), (0x10, 0x00));
    }

    #[test]
    fn skips_and_branches() {
        let marker = lit(LitOp::Movlw, 1);
        let skips = |i: Instr, w: u8, f: u8| run(&[i, marker], &[(sfr::WREG, w), (0x10, f)], 1).pc == 2;
        let cp = |op| Instr::File { op, f: 0x10, a: Common };
        assert!(skips(cp(FileOp::Cpfseq), 5, 5) && !skips(cp(FileOp::Cpfseq), 5, 6));
        assert!(skips(cp(FileOp::Cpfslt), 5, 4) && !skips(cp(FileOp::Cpfslt), 5, 5));
        assert!(skips(byte(Incfsz, 0x10, F), 0, 0xFF) && !skips(byte(Incfsz, 0x10, F), 0, 1));
        assert!(skips(byte(Dcfsnz, 0x10, F), 0, 2) && !skips(byte(Dcfsnz, 0x10, F), 0, 1));
        // saltar una instrucción de dos palabras salta las dos
        let s = run(&[cp(FileOp::Tstfsz), Instr::Goto { addr: 0 }], &[], 1);
        assert_eq!((s.pc, s.cycles), (3, 3));
        use Cond::*;
        for (cond, status, taken) in [(Z, pyxpic_pic18::sim::Z, true), (C, 0, false), (Nc, 0, true), (Ov, OV, true), (Nov, OV, false), (N, pyxpic_pic18::sim::N, true), (Nn, 0, true)] {
            let s = run(&[Instr::Branch { cond, offset: 4 }], &[(sfr::STATUS, status)], 1);
            assert_eq!(s.pc == 5, taken, "{cond:?}");
        }
    }

    #[test]
    fn calls_stack_and_reset() {
        // 0: CALL 4,fast   2: MOVLW 7   3: SLEEP   4: MOVLW 9   5: RETURN 1
        let code = [Instr::Call { addr: 4, fast: true }, lit(LitOp::Movlw, 7), Instr::Simple(Simple::Sleep), lit(LitOp::Movlw, 9), Instr::Return { fast: true }];
        let s = run(&code, &[(sfr::WREG, 0x42)], 3);
        assert_eq!((s.pc, s.w(), s.read(sfr::STKPTR)), (2, 0x42, 0));
        // RCALL + RETLW; TOSL es la dirección de vuelta en bytes
        let code = [Instr::Rcall { offset: 1 }, Instr::Simple(Simple::Nop), lit(LitOp::Retlw, 0x33)];
        let s = run(&code, &[], 1);
        assert_eq!((s.read(sfr::TOSL), s.read(sfr::STKPTR)), (2, 1));
        let s = run(&code, &[], 2);
        assert_eq!((s.w(), s.pc, s.cycles), (0x33, 1, 4));
        let s = run(&[Instr::Simple(Simple::Push), Instr::Simple(Simple::Pop), Instr::Retfie { fast: false }], &[], 3);
        assert_eq!(s.stopped.as_deref(), Some("retorno con la pila vacía"));
        let s = run(&[Instr::Rcall { offset: -1 }], &[], 40);
        assert_eq!(s.stopped.as_deref(), Some("desbordamiento de la pila"));
        let s = run(&[Instr::Simple(Simple::Reset)], &[(sfr::TRISA, 0), (sfr::BSR, 3)], 1);
        assert_eq!((s.pc, s.read(sfr::TRISA), s.read(sfr::BSR)), (0, 0xFF, 0));
    }

    #[test]
    fn indirect_addressing_tables_and_ports() {
        // FSR0 = 0x120: POSTINC0, PREINC0, POSTDEC0 y PLUSW0 (con W negativo)
        let mov = |src, dst| Instr::Movff { src, dst };
        let code = [Instr::Lfsr { fsr: 0, k: 0x120 }, mov(0x10, 0xFEE), mov(0x10, 0xFEC), mov(0x10, 0xFED), mov(0x10, 0xFEB)];
        let s = run(&code, &[(0x10, 0x55), (sfr::WREG, 0xFF)], 4);
        assert_eq!((s.read(0x120), s.read(0x122), s.read(sfr::FSR0L)), (0x55, 0x55, 0x21));
        let s = run(&code, &[(0x10, 0x55), (sfr::WREG, 0xFE)], 5);
        assert_eq!(s.read(0x11F), 0x55);
        // banco por BSR
        let s = run(&[Instr::Movlb { bank: 2 }, Instr::File { op: FileOp::Setf, f: 0x70, a: Banked }], &[], 2);
        assert_eq!((s.read(0x270), s.read(0xF70)), (0xFF, 0));
        // TBLRD*+ y TBLRD+*: el segundo lee el byte 2 del programa, su propio código (0x0B)
        let s = run(&[Instr::Tblrd(TablePtr::PostInc), Instr::Tblrd(TablePtr::PreInc)], &[], 2);
        assert_eq!((s.read(sfr::TABLAT), s.read(sfr::TBLPTRL)), (0x0B, 2));
        // PORTB: salidas por el latch, entradas por el nivel externo
        let mut s = run(&[], &[(sfr::TRISA + 1, 0x0F), (sfr::PORTB, 0xF0)], 0);
        s.inputs[1] = 0x05;
        assert_eq!((s.read(sfr::LATB), s.read(sfr::PORTB)), (0xF0, 0xF5));
        // GOTO calculado: ADDWF PCL
        let s = run(&[lit(LitOp::Movlw, 4), byte(Addwf, 0xF9, F)], &[], 2);
        assert_eq!(s.pc, 4);
    }
}
