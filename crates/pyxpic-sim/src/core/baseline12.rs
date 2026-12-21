//! Núcleo baseline (PIC10F20x, PIC12F5xx: 33 instrucciones de 12 bits), DS40001239 (PIC10F200/202/204/206) sección 8 «Instruction set summary».
//!
//! Comparte con [`super::midrange14`] la estructura `Cpu` (flash, hora, ciclos); lo que cambia es el repertorio y las reglas del PC:
//! - **Palabra de 12 bits**, operando `f` de 5 bits (32 direcciones, sin bancos en el 10F20x), `GOTO` de 9 bits y `CALL` de 8 bits (a la mitad baja de la página: `PC<8>` = 0).
//! - **Sin interrupciones**, sin `ADDLW`, `SUBLW`, `RETURN` ni `RETFIE`; sí `OPTION` y `TRIS f` (cargan W en OPTION y en el TRIS): se ven en direcciones ocultas del bus
//!   (`TRIS f` -> `0x40 + f`, `OPTION` -> `0x42`), que el programa no puede nombrar.
//! - **Pila de 2 niveles** que desborda en silencio (la llamada tercera pierde la dirección más vieja).
//! - **Reset** en la última palabra de la memoria (lleva el `MOVLW` de calibración del OSCCAL); al ejecutarla el PC se envuelve a 0.
//! - Escribir `PCL` salta con `PC<8>` = 0 (dos ciclos). `INDF` usa `FSR<4:0>`.
//! - `SLEEP`: TO = 1 y PD = 0; despertar es un **reset** (lo decide `System`).

use super::midrange14::{affects_flags, Cpu, Cx, Dest, Op, C, DC, PD, TO, Z};
use crate::bus::{Bus, Path, Peripherals};

const PCL: u16 = 0x02;
const STATUS: u16 = 0x03;
const FSR: u16 = 0x04;
const OPTION_ADDR: u16 = 0x42;
const TRIS_BASE: u16 = 0x40;

/// Decodifica una palabra de 12 bits (DS40001239 tabla 8-2). Lo que no es instrucción se ejecuta como NOP.
pub fn decode(w: u16) -> Op {
    if w > 0xFFF {
        return Op::Invalid;
    }
    let f = (w & 0x1F) as u8;
    let d = if w & 0x20 != 0 { Dest::F } else { Dest::W };
    let k = (w & 0xFF) as u8;
    let b = ((w >> 5) & 7) as u8;
    match w >> 8 {
        0x0 => match w {
            0x000 => Op::Nop,
            0x002 => Op::Option,
            0x003 => Op::Sleep,
            0x004 => Op::Clrwdt,
            0x005..=0x007 => Op::Tris((w & 7) as u8),
            0x001 => Op::Invalid,
            _ if w & 0xFE0 == 0x020 => Op::Movwf(f),
            0x040 => Op::Clrw,
            _ if w & 0xFE0 == 0x060 => Op::Clrf(f),
            _ if w & 0xFC0 == 0x040 => Op::Invalid, // 0x041..0x05F: reservadas (CLRW lleva f = 0)
            _ => match w >> 6 {
                0x02 => Op::Subwf(f, d),
                0x03 => Op::Decf(f, d),
                _ => Op::Invalid,
            },
        },
        0x1 => match w >> 6 {
            0x04 => Op::Iorwf(f, d),
            0x05 => Op::Andwf(f, d),
            0x06 => Op::Xorwf(f, d),
            _ => Op::Addwf(f, d),
        },
        0x2 => match w >> 6 {
            0x08 => Op::Movf(f, d),
            0x09 => Op::Comf(f, d),
            0x0A => Op::Incf(f, d),
            _ => Op::Decfsz(f, d),
        },
        0x3 => match w >> 6 {
            0x0C => Op::Rrf(f, d),
            0x0D => Op::Rlf(f, d),
            0x0E => Op::Swapf(f, d),
            _ => Op::Incfsz(f, d),
        },
        0x4..=0x7 => match (w >> 8) & 3 {
            0 => Op::Bcf(f, b),
            1 => Op::Bsf(f, b),
            2 => Op::Btfsc(f, b),
            _ => Op::Btfss(f, b),
        },
        0x8 => Op::Retlw(k),
        0x9 => Op::Call(k as u16),
        0xA | 0xB => Op::Goto(w & 0x1FF),
        0xC => Op::Movlw(k),
        0xD => Op::Iorlw(k),
        0xE => Op::Andlw(k),
        _ => Op::Xorlw(k),
    }
}

impl Cpu {
    fn b_push(&mut self, a: u16) {
        // dos niveles: el más reciente en [0]; una tercera llamada pierde la dirección más vieja
        self.stack[1] = self.stack[0];
        self.stack[0] = a;
    }

    fn b_pop(&mut self) -> u16 {
        let a = self.stack[0];
        self.stack[0] = self.stack[1];
        a
    }

    /// La dirección que alcanza `f` y por qué ruta (`f` = 0 es INDF: la dirección sale de `FSR<4:0>`).
    fn b_eff(bus: &Bus, f: u8) -> (u16, Path) {
        if f == 0 {
            ((bus.peek(FSR) & 0x1F) as u16, Path::Indirect)
        } else {
            (f as u16, Path::Direct)
        }
    }

    fn b_read(&self, cx: &mut Cx, f: u8) -> u8 {
        let (a, path) = Self::b_eff(cx.bus, f);
        if path == Path::Indirect && a == 0 {
            return 0; // INDF apuntando a INDF
        }
        if a == PCL {
            return ((self.pc + 1) & 0xFF) as u8;
        }
        cx.bus.read(a, path, cx.t_read, cx.per)
    }

    fn b_write(&mut self, cx: &mut Cx, f: u8, v: u8, alu: bool) {
        let (a, path) = Self::b_eff(cx.bus, f);
        if path == Path::Indirect && a == 0 {
            return;
        }
        match a {
            PCL => self.pcl_write = Some(v as u16), // PC<8> = 0
            STATUS if alu => {
                let old = cx.bus.peek(STATUS);
                cx.bus.write(a, (v & !(C | DC | Z)) | (old & (C | DC | Z)), path, cx.t_write, cx.per);
            }
            _ => cx.bus.write(a, v, path, cx.t_write, cx.per),
        }
    }

    fn b_store(&mut self, cx: &mut Cx, f: u8, d: Dest, r: u8, alu: bool) {
        match d {
            Dest::W => self.w = r,
            Dest::F => self.b_write(cx, f, r, alu),
        }
    }

    /// Ejecuta una instrucción baseline y devuelve los ciclos que duró.
    pub(super) fn step_baseline(&mut self, bus: &mut Bus, per: &mut dyn Peripherals) -> u32 {
        let tosc = self.tosc_ps;
        let word = self.flash[(self.pc & self.pc_mask) as usize];
        let op = decode(word);
        let mut cx = Cx { bus, per, t_read: self.time.plus_ps(tosc), t_write: self.time.plus_ps(3 * tosc) };
        let alu = affects_flags(op);
        self.pcl_write = None;
        let mut cyc = 1u32;
        let mut skip = false;
        let mut next = (self.pc + 1) & self.pc_mask;
        use Op::*;
        match op {
            Addwf(f, d) => {
                let (a, b) = (self.w, self.b_read(&mut cx, f));
                self.b_store(&mut cx, f, d, a.wrapping_add(b), alu);
                Self::add_flags(&mut cx, a, b);
            }
            Andwf(f, d) => {
                let r = self.w & self.b_read(&mut cx, f);
                self.b_store(&mut cx, f, d, r, alu);
                Self::zflag(&mut cx, r);
            }
            Clrf(f) => {
                self.b_write(&mut cx, f, 0, alu);
                Self::flags(&mut cx, Z, Z);
            }
            Clrw => {
                self.w = 0;
                Self::flags(&mut cx, Z, Z);
            }
            Comf(f, d) => {
                let r = !self.b_read(&mut cx, f);
                self.b_store(&mut cx, f, d, r, alu);
                Self::zflag(&mut cx, r);
            }
            Decf(f, d) => {
                let r = self.b_read(&mut cx, f).wrapping_sub(1);
                self.b_store(&mut cx, f, d, r, alu);
                Self::zflag(&mut cx, r);
            }
            Decfsz(f, d) => {
                let r = self.b_read(&mut cx, f).wrapping_sub(1);
                self.b_store(&mut cx, f, d, r, alu);
                skip = r == 0;
            }
            Incf(f, d) => {
                let r = self.b_read(&mut cx, f).wrapping_add(1);
                self.b_store(&mut cx, f, d, r, alu);
                Self::zflag(&mut cx, r);
            }
            Incfsz(f, d) => {
                let r = self.b_read(&mut cx, f).wrapping_add(1);
                self.b_store(&mut cx, f, d, r, alu);
                skip = r == 0;
            }
            Iorwf(f, d) => {
                let r = self.w | self.b_read(&mut cx, f);
                self.b_store(&mut cx, f, d, r, alu);
                Self::zflag(&mut cx, r);
            }
            Movf(f, d) => {
                let r = self.b_read(&mut cx, f);
                self.b_store(&mut cx, f, d, r, alu);
                Self::zflag(&mut cx, r);
            }
            Movwf(f) => {
                let w = self.w;
                self.b_write(&mut cx, f, w, alu);
            }
            Rlf(f, d) => {
                let v = self.b_read(&mut cx, f);
                let carry_in = cx.bus.peek(STATUS) & C;
                self.b_store(&mut cx, f, d, v << 1 | carry_in, alu);
                Self::flags(&mut cx, C, if v & 0x80 != 0 { C } else { 0 });
            }
            Rrf(f, d) => {
                let v = self.b_read(&mut cx, f);
                let carry_in = cx.bus.peek(STATUS) & C;
                self.b_store(&mut cx, f, d, v >> 1 | carry_in << 7, alu);
                Self::flags(&mut cx, C, if v & 1 != 0 { C } else { 0 });
            }
            Subwf(f, d) => {
                let (a, b) = (self.b_read(&mut cx, f), self.w);
                self.b_store(&mut cx, f, d, a.wrapping_sub(b), alu);
                Self::sub_flags(&mut cx, a, b);
            }
            Swapf(f, d) => {
                let v = self.b_read(&mut cx, f);
                self.b_store(&mut cx, f, d, v.rotate_left(4), alu);
            }
            Xorwf(f, d) => {
                let r = self.w ^ self.b_read(&mut cx, f);
                self.b_store(&mut cx, f, d, r, alu);
                Self::zflag(&mut cx, r);
            }
            Bcf(f, b) => {
                let v = self.b_read(&mut cx, f) & !(1 << b);
                self.b_write(&mut cx, f, v, alu);
            }
            Bsf(f, b) => {
                let v = self.b_read(&mut cx, f) | 1 << b;
                self.b_write(&mut cx, f, v, alu);
            }
            Btfsc(f, b) => skip = self.b_read(&mut cx, f) >> b & 1 == 0,
            Btfss(f, b) => skip = self.b_read(&mut cx, f) >> b & 1 == 1,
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
            Call(k) => {
                self.b_push((self.pc + 1) & self.pc_mask);
                next = (k & 0xFF) & self.pc_mask; // PC<8> = 0
                cyc = 2;
            }
            Goto(k) => {
                next = k & self.pc_mask;
                cyc = 2;
            }
            Retlw(k) => {
                self.w = k;
                next = self.b_pop();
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
            Option => {
                let w = self.w;
                cx.bus.write(OPTION_ADDR, w, Path::Direct, cx.t_write, cx.per);
            }
            Tris(f) => {
                let w = self.w;
                cx.bus.write(TRIS_BASE + f as u16, w, Path::Direct, cx.t_write, cx.per);
            }
            // sin ADDLW, SUBLW, RETURN ni RETFIE en el baseline
            Nop | Invalid | Addlw(_) | Sublw(_) | Return | Retfie => {}
        }
        if skip {
            next = (next + 1) & self.pc_mask;
            cyc = 2;
        }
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
    use crate::bus::{Fill, NoPeripherals, ResetKind};
    use pyxpic_device::{DevicePack, SimRegisters};
    use std::path::PathBuf;

    fn chip(name: &str) -> (Cpu, Bus) {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices").join(name);
        let pack = DevicePack::load(&dir).unwrap_or_else(|e| panic!("{e}"));
        let sim = SimRegisters::load(&dir).unwrap_or_else(|e| panic!("{e}"));
        let mut bus = Bus::build(&pack, &sim).unwrap_or_else(|e| panic!("{e}"));
        let mut cpu = Cpu::new_baseline(pack.memory.program.words as usize);
        cpu.reset(&mut bus, ResetKind::Por, Fill::Zero);
        (cpu, bus)
    }

    fn run(cpu: &mut Cpu, bus: &mut Bus, steps: usize) {
        for _ in 0..steps {
            cpu.step(bus, &mut NoPeripherals);
        }
    }

    // codificación baseline
    fn movlw(k: u8) -> u16 {
        0xC00 | k as u16
    }
    fn movwf(f: u8) -> u16 {
        0x020 | f as u16
    }
    fn addwf(f: u8, d: u16) -> u16 {
        0x1C0 | d << 5 | f as u16
    }
    fn subwf(f: u8, d: u16) -> u16 {
        0x080 | d << 5 | f as u16
    }
    fn movf(f: u8, d: u16) -> u16 {
        0x200 | d << 5 | f as u16
    }
    fn decfsz(f: u8, d: u16) -> u16 {
        0x2C0 | d << 5 | f as u16
    }
    fn bsf(f: u8, b: u16) -> u16 {
        0x500 | b << 5 | f as u16
    }
    fn btfss(f: u8, b: u16) -> u16 {
        0x700 | b << 5 | f as u16
    }
    fn goto(k: u16) -> u16 {
        0xA00 | k
    }
    fn call(k: u16) -> u16 {
        0x900 | k
    }
    fn retlw(k: u8) -> u16 {
        0x800 | k as u16
    }
    const NOP: u16 = 0x000;
    const OPTION: u16 = 0x002;
    const SLEEP: u16 = 0x003;
    const CLRWDT: u16 = 0x004;
    fn tris(f: u16) -> u16 {
        f
    }

    #[test]
    fn the_decoder_matches_the_opcode_map() {
        assert_eq!(decode(0x000), Op::Nop);
        assert_eq!(decode(0x002), Op::Option);
        assert_eq!(decode(0x003), Op::Sleep);
        assert_eq!(decode(0x004), Op::Clrwdt);
        assert_eq!(decode(0x005), Op::Tris(5));
        assert_eq!(decode(0x006), Op::Tris(6));
        assert_eq!(decode(0x007), Op::Tris(7));
        assert_eq!(decode(0x025), Op::Movwf(5));
        assert_eq!(decode(0x040), Op::Clrw);
        assert_eq!(decode(0x07F), Op::Clrf(0x1F));
        assert_eq!(decode(0x0A3), Op::Subwf(3, Dest::F));
        assert_eq!(decode(0x0C3), Op::Decf(3, Dest::W));
        assert_eq!(decode(0x1C7), Op::Addwf(7, Dest::W));
        assert_eq!(decode(0x3E1), Op::Incfsz(1, Dest::F));
        assert_eq!(decode(0x4A5), Op::Bcf(5, 5));
        assert_eq!(decode(0x7FF), Op::Btfss(0x1F, 7));
        assert_eq!(decode(0x8AB), Op::Retlw(0xAB));
        assert_eq!(decode(0x9FF), Op::Call(0xFF));
        assert_eq!(decode(0xBFF), Op::Goto(0x1FF));
        assert_eq!(decode(0xFAA), Op::Xorlw(0xAA));
        // sin ADDLW ni SUBLW ni RETURN: las palabras reservadas son NOP
        for w in [0x001, 0x008, 0x041, 0x05F, 0x010] {
            assert_eq!(decode(w), Op::Invalid, "{w:#x}");
        }
    }

    #[test]
    fn reset_starts_at_the_last_word_and_wraps_to_zero() {
        let (mut cpu, mut bus) = chip("pic10f200");
        assert_eq!(cpu.pc, 0xFF);
        cpu.load(0xFF, &[movlw(0x5A)]); // el MOVLW del OSCCAL
        cpu.load(0, &[movlw(0x11)]);
        run(&mut cpu, &mut bus, 1);
        assert_eq!((cpu.pc, cpu.w), (0, 0x5A));
        run(&mut cpu, &mut bus, 1);
        assert_eq!((cpu.pc, cpu.w), (1, 0x11));
        let (cpu, _) = chip("pic10f202");
        assert_eq!(cpu.pc, 0x1FF);
    }

    #[test]
    fn the_erased_flash_reads_0xfff_which_is_xorlw_ff() {
        let (mut cpu, mut bus) = chip("pic10f200");
        assert_eq!(cpu.fetch_word(0x10), 0xFFF);
        cpu.pc = 0;
        cpu.w = 0x0F;
        run(&mut cpu, &mut bus, 1);
        assert_eq!(cpu.w, 0xF0);
    }

    #[test]
    fn add_and_subtract_set_c_dc_and_z() {
        let (mut cpu, mut bus) = chip("pic10f200");
        cpu.pc = 0;
        // 0x1F + 0x01 = 0x20: DC = 1; 0xFF + 0x01 = 0x00: C, DC, Z; 0x10 - 0x20: sin acarreo (C = 0)
        cpu.load(0, &[movlw(0x1F), movwf(0x10), movlw(0x01), addwf(0x10, 0), movlw(0xFF), movwf(0x11), movlw(0x01), addwf(0x11, 0), movlw(0x20), movwf(0x12), movlw(0x10), subwf(0x12, 0)]);
        run(&mut cpu, &mut bus, 4);
        assert_eq!((cpu.w, bus.peek(STATUS) & (C | DC | Z)), (0x20, DC));
        run(&mut cpu, &mut bus, 4);
        assert_eq!((cpu.w, bus.peek(STATUS) & (C | DC | Z)), (0x00, C | DC | Z));
        run(&mut cpu, &mut bus, 4);
        // 0x20 - 0x10 = 0x10 (f - W): C = 1 (sin préstamo), DC = 1
        assert_eq!((cpu.w, bus.peek(STATUS) & (C | DC | Z)), (0x10, C | DC));
    }

    #[test]
    fn goto_call_retlw_and_skips_take_two_cycles() {
        let (mut cpu, mut bus) = chip("pic10f200");
        cpu.pc = 0;
        cpu.load(0, &[call(0x10), movlw(0x77), goto(0x20)]);
        cpu.load(0x10, &[retlw(0x42)]);
        assert_eq!(cpu.step(&mut bus, &mut NoPeripherals), 2, "CALL");
        assert_eq!(cpu.pc, 0x10);
        assert_eq!(cpu.step(&mut bus, &mut NoPeripherals), 2, "RETLW");
        assert_eq!((cpu.pc, cpu.w), (1, 0x42));
        assert_eq!(cpu.step(&mut bus, &mut NoPeripherals), 1, "MOVLW");
        assert_eq!(cpu.step(&mut bus, &mut NoPeripherals), 2, "GOTO");
        assert_eq!(cpu.pc, 0x20);
        // DECFSZ que salta cuesta 2 ciclos, y BTFSS que no salta, 1
        cpu.pc = 0x30;
        cpu.load(0x30, &[movlw(1), movwf(0x10), decfsz(0x10, 1), NOP, btfss(0x10, 0), NOP]);
        run(&mut cpu, &mut bus, 2);
        assert_eq!(cpu.step(&mut bus, &mut NoPeripherals), 2, "DECFSZ con resultado 0 salta");
        assert_eq!(cpu.pc, 0x34);
        assert_eq!(cpu.step(&mut bus, &mut NoPeripherals), 1, "BTFSS con el bit en 0 no salta");
    }

    #[test]
    fn the_stack_has_two_levels_and_the_oldest_return_is_lost_on_overflow() {
        let (mut cpu, mut bus) = chip("pic10f200");
        cpu.pc = 0;
        cpu.load(0, &[call(0x10)]); // 0 -> 0x10
        cpu.load(0x10, &[call(0x20)]); // 0x10 -> 0x20
        cpu.load(0x20, &[call(0x30)]); // 0x20 -> 0x30: la tercera llamada pierde el retorno a 1
        cpu.load(0x30, &[retlw(1), retlw(2), retlw(3)]);
        run(&mut cpu, &mut bus, 3);
        assert_eq!(cpu.pc, 0x30);
        cpu.step(&mut bus, &mut NoPeripherals);
        assert_eq!(cpu.pc, 0x21, "primer retorno: a la llamada más reciente");
        cpu.load(0x21, &[retlw(2)]);
        cpu.step(&mut bus, &mut NoPeripherals);
        assert_eq!(cpu.pc, 0x11);
        cpu.load(0x11, &[retlw(3)]);
        cpu.step(&mut bus, &mut NoPeripherals);
        assert_eq!(cpu.pc, 0x11, "el tercer retorno repite el segundo: la dirección más vieja se perdió");
    }

    #[test]
    fn writing_pcl_jumps_within_the_first_256_words() {
        let (mut cpu, mut bus) = chip("pic10f202");
        cpu.pc = 0x1F0;
        cpu.load(0x1F0, &[movlw(0x40), movwf(0x02)]); // MOVWF PCL desde la mitad alta: PC<8> = 0
        run(&mut cpu, &mut bus, 1);
        assert_eq!(cpu.step(&mut bus, &mut NoPeripherals), 2);
        assert_eq!(cpu.pc, 0x40);
    }

    #[test]
    fn reading_pcl_gives_the_next_address_and_indf_uses_fsr() {
        let (mut cpu, mut bus) = chip("pic10f200");
        cpu.pc = 0x10;
        cpu.load(0x10, &[movf(0x02, 0)]);
        run(&mut cpu, &mut bus, 1);
        assert_eq!(cpu.w, 0x11);
        // FSR = 0x15; MOVWF INDF escribe en 0x15; FSR lee con los bits altos en 1 (111xxxxx)
        cpu.load(0x11, &[movlw(0x15), movwf(0x04), movlw(0x9C), movwf(0x00), movf(0x15, 0), movf(0x04, 0)]);
        run(&mut cpu, &mut bus, 5);
        assert_eq!(cpu.w, 0x9C);
        assert_eq!(bus.peek(0x15), 0x9C);
        run(&mut cpu, &mut bus, 1);
        assert_eq!(cpu.w & 0xE0, 0xE0, "FSR<7:5> leen 1");
    }

    #[test]
    fn option_and_tris_load_w_into_the_hidden_registers() {
        let (mut cpu, mut bus) = chip("pic10f200");
        cpu.pc = 0;
        cpu.load(0, &[movlw(0x37), OPTION, movlw(0xFD), tris(6)]);
        run(&mut cpu, &mut bus, 2);
        assert_eq!(bus.peek(0x42), 0x37, "OPTION_REG");
        run(&mut cpu, &mut bus, 2);
        assert_eq!(bus.peek(0x46), 0x0D, "TRISIO: solo los cuatro bits bajos existen");
        // y el programa no puede nombrar esas direcciones: f es de 5 bits
        assert_eq!(bus.peek(0x06 + 0x40), 0x0D);
    }

    #[test]
    fn sleep_and_clrwdt_set_to_and_pd_as_the_datasheet_says() {
        let (mut cpu, mut bus) = chip("pic10f200");
        cpu.pc = 0;
        bus.poke(STATUS, 0);
        cpu.load(0, &[CLRWDT, SLEEP]);
        run(&mut cpu, &mut bus, 1);
        assert_eq!(bus.peek(STATUS) & (TO | PD), TO | PD, "CLRWDT: TO = PD = 1");
        run(&mut cpu, &mut bus, 1);
        assert_eq!(bus.peek(STATUS) & (TO | PD), TO, "SLEEP: TO = 1, PD = 0");
        assert!(cpu.halted);
        assert_eq!(cpu.step(&mut bus, &mut NoPeripherals), 0);
    }

    #[test]
    fn a_result_written_to_status_does_not_overwrite_the_flags() {
        let (mut cpu, mut bus) = chip("pic10f200");
        cpu.pc = 0;
        // W = 0xFF; ADDWF STATUS,F con STATUS = 0x18: 0xFF + 0x18 = 0x117 -> C = 1, DC = 1, Z = 0 y el resultado 0x17 no pisa las banderas
        bus.poke(STATUS, 0x18);
        cpu.load(0, &[movlw(0xFF), addwf(3, 1)]);
        run(&mut cpu, &mut bus, 2);
        assert_eq!(bus.peek(STATUS) & (C | DC | Z), C | DC);
        assert_eq!(bus.peek(STATUS) & (TO | PD), TO | PD);
    }

    #[test]
    fn bsf_on_a_gpr_works_and_the_unimplemented_file_register_reads_zero() {
        let (mut cpu, mut bus) = chip("pic10f200");
        cpu.pc = 0;
        // el 10F200 tiene RAM en 0x10..0x1F; 0x08 no existe
        cpu.load(0, &[bsf(0x10, 3), bsf(0x08, 1), movf(0x08, 0), movf(0x10, 0)]);
        run(&mut cpu, &mut bus, 3);
        assert_eq!(cpu.w, 0);
        run(&mut cpu, &mut bus, 1);
        assert_eq!(cpu.w, 0x08);
    }

    #[test]
    fn call_from_the_upper_page_lands_in_the_lower_half_and_returns_above() {
        let (mut cpu, mut bus) = chip("pic10f202");
        cpu.pc = 0x1F0;
        cpu.load(0x1F0, &[call(0x10)]);
        cpu.load(0x10, &[retlw(9)]);
        run(&mut cpu, &mut bus, 1);
        assert_eq!(cpu.pc, 0x10, "CALL: PC<8> = 0");
        run(&mut cpu, &mut bus, 1);
        assert_eq!((cpu.pc, cpu.w), (0x1F1, 9), "el retorno guarda los 9 bits");
    }

    #[test]
    fn rotates_go_through_the_carry() {
        let (mut cpu, mut bus) = chip("pic10f200");
        cpu.pc = 0;
        // RLF 0x81 con C = 0 -> 0x02, C = 1; RRF 0x02 con C = 1 -> 0x81, C = 0
        cpu.load(0, &[movlw(0x81), movwf(0x10), 0x340 | 0x20 | 0x10, 0x300 | 0x20 | 0x10]);
        bus.poke(STATUS, 0x18);
        run(&mut cpu, &mut bus, 3);
        assert_eq!((bus.peek(0x10), bus.peek(STATUS) & C), (0x02, C));
        run(&mut cpu, &mut bus, 1);
        assert_eq!((bus.peek(0x10), bus.peek(STATUS) & C), (0x81, 0));
    }
}
