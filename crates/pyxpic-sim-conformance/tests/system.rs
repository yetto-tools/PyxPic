//! El chip entero (`pyxpic_sim::System`: núcleo + bus + Timer0/1/2 + interrupciones) contra el modo dispositivo del simulador viejo (`Sim::device`),
//! cuyos tiempos de interrupción y de los temporizadores están medidos contra el simulador de MPLAB.

use std::path::PathBuf;

use pyxpic_device::{DevicePack, SimRegisters};
use pyxpic_pic14::hex::Image;
use pyxpic_pic14::isa::Inst;
use pyxpic_pic14::sim::Sim;
use pyxpic_pic14::{assemble_with, AsmEnv, Assembled};
use pyxpic_sim::core::midrange14::{decode, Op, STATUS};
use pyxpic_sim::{Fill, System};

fn devices() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices")
}

fn pack() -> (DevicePack, SimRegisters) {
    let dir = devices().join("pic16f887");
    (DevicePack::load(&dir).unwrap_or_else(|e| panic!("{e}")), SimRegisters::load(&dir).unwrap_or_else(|e| panic!("{e}")))
}

fn assemble(body: &str) -> Assembled {
    let (pack, _) = pack();
    let mut env = AsmEnv::from_pack(&pack);
    let mut links = vec!["-presetVec=0h".to_string()];
    if body.contains("PSECT intVec") {
        links.push("-pintVec=4h".to_string());
    }
    env.add_link_options(&links).unwrap();
    let source = format!("PROCESSOR 16F887\n#include <xc.inc>\n{body}\n    END\n");
    assemble_with(&source, &env).unwrap_or_else(|e| panic!("{e:?}\n{source}"))
}

/// El mismo marco que `pyxpic-pic14/tests/board.rs`: CONFIG sin perro guardian, vectores, `isr` y `main`; `main` acaba en `fin`.
fn program(isr: &str, main: &str) -> Assembled {
    assemble(&format!(
        "CONFIG FOSC=INTRC_NOCLKOUT, WDTE=OFF, MCLRE=ON, LVP=OFF, PWRTE=OFF, BOREN=OFF\nPSECT udata_shr\nwsave: DS 1\nssave: DS 1\nn: DS 1\nm: DS 1\nPSECT resetVec,class=CODE,delta=2\n    goto main\nPSECT intVec,class=CODE,delta=2\n    movwf wsave\n    swapf STATUS,w\n    movwf ssave\n    clrf STATUS\n{isr}\n    swapf ssave,w\n    movwf STATUS\n    swapf wsave,f\n    swapf wsave,w\n    retfie\nPSECT code,class=CODE,delta=2\nmain:\n    clrf n\n    clrf m\n{main}\nfin:\n    goto fin\n"
    ))
}

const N: u16 = 0x72;
const M: u16 = 0x73;

fn new_system(img: &Image) -> System {
    let (pack, sim) = pack();
    let mut sys = System::new(&pack, &sim, Fill::Zero).unwrap_or_else(|e| panic!("{e}"));
    let words: Vec<(u32, u16)> = img.iter().filter(|(a, _)| *a < 0x2000).collect();
    for (a, w) in words {
        sys.cpu.load(a as usize, &[w]);
    }
    sys
}

/// Corre los dos hasta `fin` y devuelve (viejo, nuevo).
fn run_both(a: &Assembled, max_cycles: u64) -> (Sim, System) {
    let end = a.symbols["fin"] as u16;
    let mut old = Sim::device(&a.image);
    assert!(old.run_until(max_cycles, |s| s.pc == end), "el viejo no llegó a 'fin'");
    let mut new = new_system(&a.image);
    while new.cpu.pc != end {
        assert!(new.cpu.cycles < max_cycles, "el nuevo no llegó a 'fin' (pc={:#x})", new.cpu.pc);
        new.step();
    }
    (old, new)
}

const TIMER0: (&str, &str) = (
    "    bcf T0IF\n    incf n,f",
    "    BANKSEL OPTION_REG\n    movlw 0\n    movwf BANKMASK(OPTION_REG)\n    BANKSEL INTCON\n    clrf TMR0\n    bsf T0IE\n    bsf GIE\nespera:\n    movlw 5\n    subwf n,w\n    btfss CARRY\n    goto espera\n    bcf GIE",
);

const TIMER2: (&str, &str) = (
    "    BANKSEL PIR1\n    bcf TMR2IF\n    incf n,f",
    "    BANKSEL PR2\n    movlw 99\n    movwf BANKMASK(PR2)\n    bsf TMR2IE\n    BANKSEL T2CON\n    movlw 0x04\n    movwf T2CON\n    bsf PEIE\n    bsf GIE\nespera:\n    movlw 4\n    subwf n,w\n    btfss CARRY\n    goto espera\n    bcf GIE",
);

const TIMER1: (&str, &str) = (
    "    BANKSEL PIR1\n    bcf TMR1IF\n    incf n,f",
    "    BANKSEL PIE1\n    bsf TMR1IE\n    BANKSEL T1CON\n    movlw 0x31\n    movwf T1CON\n    bsf PEIE\n    bsf GIE\nespera:\n    movlw 3\n    subwf n,w\n    btfss CARRY\n    goto espera\n    bcf GIE",
);

#[test]
fn timer_interrupt_programs_match_the_old_device_mode_cycle_for_cycle() {
    for (name, (isr, main)) in [("Timer0", TIMER0), ("Timer2", TIMER2), ("Timer1", TIMER1)] {
        let a = program(isr, main);
        let (old, new) = run_both(&a, 2_000_000);
        assert_eq!(new.bus.peek(N), old.read(N as usize), "{name}: n");
        assert_eq!(new.bus.peek(M), old.read(M as usize), "{name}: m");
        assert_eq!(new.cpu.cycles, old.cycles, "{name}: ciclos al llegar a fin");
        // cada bandera de temporizador en el mismo ciclo
        assert_eq!(new.events, old.timer_events, "{name}: ciclo de cada bandera");
        assert!(new.bus.peek(N) >= 3, "{name}: el programa tenía que atender interrupciones ({})", new.bus.peek(N));
    }
}

/// Escribe 0xF0 en TMR0 (con el preescalador a 1:1, cuenta en cada ciclo) y lee TMR0 cinco ciclos después. `indirect`: la escritura va por INDF.
fn tmr0_after_write(indirect: bool) -> (u8, u8) {
    // BSF RP0 ; MOVLW 0xDF ; MOVWF OPTION_REG (T0CS = 0, PSA = 1: TMR0 cuenta cada ciclo) ; BCF RP0 ;
    // MOVLW 1 ; MOVWF FSR (o NOP) ; MOVLW 0xF0 ; MOVWF INDF|TMR0 ; NOP x4 ; MOVF TMR0,W ; MOVWF 0x20 ; GOTO $
    let words: Vec<u16> = vec![0x1683, 0x30DF, 0x0081, 0x1283, 0x3001, if indirect { 0x0084 } else { 0x0000 }, 0x30F0, if indirect { 0x0080 } else { 0x0081 }, 0, 0, 0, 0, 0x0801, 0x00A0, 0x280E];
    let mut img = Image::new();
    img.extend(0, &words).unwrap();
    img.set(0x2007, 0x2FE4).unwrap();
    let mut old = Sim::device(&img);
    assert!(old.run_until(1000, |s| s.pc == 14));
    let (pack, sim) = pack();
    let mut sys = System::new(&pack, &sim, Fill::Zero).unwrap();
    sys.cpu.load(0, &words);
    while sys.cpu.pc != 14 {
        sys.step();
    }
    (old.read(0x20), sys.bus.peek(0x20))
}

#[test]
fn writing_tmr0_through_indf_has_the_same_effect_as_writing_it_directly_which_the_old_simulator_got_wrong() {
    let (old_direct, new_direct) = tmr0_after_write(false);
    let (old_indirect, new_indirect) = tmr0_after_write(true);
    // el silicio: la escritura de TMR0 pone a cero el preescalador y salta los incrementos siguientes, por la ruta que sea
    assert_eq!(new_direct, new_indirect, "TMR0 tras la escritura: directa {new_direct:#04x}, por INDF {new_indirect:#04x}");
    // y el nuevo coincide con el viejo cuando la ruta es directa (el caso que el viejo sí modela)
    assert_eq!(new_direct, old_direct);
    // el viejo no ve la escritura por INDF: no inhibe el conteo y TMR0 queda más adelantado
    assert_ne!(old_indirect, old_direct, "si el viejo se corrige, esta diferencia deliberada deja de existir y la prueba debe actualizarse");
}

// ------------------------------------------------------------------------------------------- fuzz en modo dispositivo
struct SplitMix(u64);
impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Registros que los dos simuladores modelan igual: núcleo, temporizadores, banderas de interrupción y RAM de usuario.
const KNOWN: &[(u16, &str)] = &[
    (0x01, "TMR0"),
    (0x0A, "PCLATH"),
    (0x0B, "INTCON"),
    (0x0C, "PIR1"),
    (0x0E, "TMR1L"),
    (0x0F, "TMR1H"),
    (0x10, "T1CON"),
    (0x11, "TMR2"),
    (0x12, "T2CON"),
    (0x81, "OPTION_REG"),
    (0x8C, "PIE1"),
    (0x92, "PR2"),
];

fn random_word(rng: &mut SplitMix) -> u16 {
    loop {
        let mut w = rng.below(0x4000) as u16;
        if rng.below(100) < 80 {
            let f = match rng.below(14) {
                0 => 0x00,
                1 => 0x01,
                2 => 0x0A,
                3 => 0x0B,
                4 => 0x0C,
                5 => 0x0E,
                6 => 0x0F,
                7 => 0x10,
                8 => 0x11,
                9 => 0x12,
                10 => 0x03,
                _ => 0x20 + rng.below(0x50) as u16,
            };
            w = (w & !0x7F) | f;
        }
        // sin SLEEP ni CLRWDT (el despertar y el perro guardián llegan después), y sin llegar a registros fuera de la lista
        if matches!(decode(w), Op::Sleep | Op::Clrwdt | Op::Invalid) || Inst::decode(w).is_none() {
            continue;
        }
        return w;
    }
}

fn target(old: &Sim, op: Op) -> Option<u16> {
    use Op::*;
    let f = match op {
        Addwf(f, _)
        | Andwf(f, _)
        | Comf(f, _)
        | Decf(f, _)
        | Decfsz(f, _)
        | Incf(f, _)
        | Incfsz(f, _)
        | Iorwf(f, _)
        | Movf(f, _)
        | Rlf(f, _)
        | Rrf(f, _)
        | Subwf(f, _)
        | Swapf(f, _)
        | Xorwf(f, _)
        | Clrf(f)
        | Movwf(f)
        | Bcf(f, _)
        | Bsf(f, _)
        | Btfsc(f, _)
        | Btfss(f, _) => f,
        _ => return None,
    };
    let st = old.read(STATUS as usize);
    Some(if f == 0 { ((st as u16 >> 7) & 1) << 8 | old.read(4) as u16 } else { ((st as u16 >> 5) & 3) << 7 | f as u16 })
}

fn op_is_indirect(op: Op) -> bool {
    use Op::*;
    matches!(
        op,
        Addwf(0, _)
            | Andwf(0, _)
            | Comf(0, _)
            | Decf(0, _)
            | Decfsz(0, _)
            | Incf(0, _)
            | Incfsz(0, _)
            | Iorwf(0, _)
            | Movf(0, _)
            | Rlf(0, _)
            | Rrf(0, _)
            | Subwf(0, _)
            | Swapf(0, _)
            | Xorwf(0, _)
            | Clrf(0)
            | Movwf(0)
            | Bcf(0, _)
            | Bsf(0, _)
            | Btfsc(0, _)
            | Btfss(0, _)
    )
}

fn known_target(sys: &System, a: u16) -> bool {
    if a & 0x7F == 0 {
        return true;
    }
    let low = a & 0x7F;
    let c = sys.bus.canonical(a);
    let name = sys.bus.name_of(a);
    if matches!(name, Some("GPR" | "PCL" | "PCLATH" | "INTCON")) {
        return true;
    }
    // el resto solo en el banco que el viejo y el nuevo ven igual
    c.is_some_and(|c| KNOWN.iter().any(|&(k, _)| k == c)) && low != 0x03
}

fn resync(old: &Sim, sys: &mut System) {
    sys.cpu.w = old.w;
    sys.cpu.pc = old.pc;
    sys.cpu.set_cycles(old.cycles);
    for a in 0..sys.bus.size() as u16 {
        if a & 0x7F == 0x0A {
            continue; // PCLATH: el `read` del viejo está atrasado; el nuevo conserva el suyo
        }
        sys.bus.poke(a, old.read(a as usize));
    }
}

fn compare(old: &Sim, sys: &System) -> Option<String> {
    if sys.cpu.w != old.w {
        return Some(format!("W: nuevo {:#04x}, viejo {:#04x}", sys.cpu.w, old.w));
    }
    if sys.cpu.pc != old.pc {
        return Some(format!("PC: nuevo {:#06x}, viejo {:#06x}", sys.cpu.pc, old.pc));
    }
    if sys.cpu.cycles != old.cycles {
        return Some(format!("ciclos: nuevo {}, viejo {}", sys.cpu.cycles, old.cycles));
    }
    let mut addrs: Vec<u16> = (0x20..0x80).chain(0xA0..0xF0).chain(0x110..0x170).chain(0x190..0x1F0).collect();
    addrs.extend(KNOWN.iter().map(|&(a, _)| a));
    addrs.extend([0x03, 0x04]);
    addrs.retain(|&a| a != 0x0A); // PCLATH: el viejo lo guarda en un campo privado y `read` queda atrasado; sus efectos se ven en el PC
    for a in addrs {
        // un bit que no existe en el silicio lee 0; el viejo lo guarda (diferencia deliberada): solo se comparan los bits implementados
        let m = sys.bus.implemented(a);
        let (n, o) = (sys.bus.peek(a) & m, old.read(a as usize) & m);
        if n != o {
            return Some(format!("{} @{a:#05x}: nuevo {n:#04x}, viejo {o:#04x}", sys.bus.name_of(a).unwrap_or("?")));
        }
    }
    None
}

fn fuzz(seeds: std::ops::Range<u64>, steps: usize) -> (u64, u64, u64) {
    let (pack, sim) = pack();
    let (mut compared, mut synced, mut interrupts) = (0u64, 0u64, 0u64);
    for seed in seeds {
        let mut rng = SplitMix(seed);
        let words: Vec<u16> = (0..8192).map(|_| random_word(&mut rng)).collect();
        let mut img = Image::new();
        img.extend(0, &words).unwrap();
        img.set(0x2007, 0x2FE4).unwrap(); // sin perro guardián
        let mut old = Sim::device(&img);
        let mut sys = System::new(&pack, &sim, Fill::Zero).unwrap();
        sys.cpu.load(0, &words);
        old.write(4, 0x20);
        sys.bus.poke(4, 0x20);
        for step in 0..steps {
            let op = decode(sys.cpu.fetch_word(old.pc));
            let t = target(&old, op);
            if op_is_indirect(op) && t.is_some_and(|a| matches!(sys.bus.canonical(a), Some(0x02 | 0x0A))) {
                break; // INDF sobre PCL/PCLATH: diferencia deliberada (ver lockstep.rs)
            }
            let to_status = t.is_some_and(|a| sys.bus.canonical(a) == Some(STATUS) && !matches!(op, Op::Btfsc(..) | Op::Btfss(..)));
            // un registro con bits que no existen (T2CON bit 7, PIR1 bit 7...) lee esos bits como 0 en el silicio y como lo escrito en el viejo: puede cambiar
            // el resultado de una instrucción (DECFSZ, BTFSC...) y con él el flujo, así que el paso se sincroniza
            let odd = t.is_some_and(|a| (!known_target(&sys, a) || sys.bus.implemented(a) != 0xFF) && sys.bus.canonical(a) != Some(STATUS));
            let was = (old.cycles, old.pc);
            old.step();
            sys.step();
            if sys.cpu.pc == 4 && old.pc == 4 && was.1 != 3 {
                interrupts += 1;
            }
            if to_status || odd {
                resync(&old, &mut sys);
                synced += 1;
                continue;
            }
            if let Some(m) = compare(&old, &sys) {
                panic!("semilla {seed} paso {step}: {op:?} (PC antes {:#06x}): {m}", was.1);
            }
            compared += 1;
        }
    }
    (compared, synced, interrupts)
}

#[test]
fn random_programs_with_timers_and_interrupts_run_in_lockstep() {
    let (compared, synced, interrupts) = fuzz(0..80, 1500);
    println!("{compared} pasos comparados, {synced} sincronizados, {interrupts} interrupciones atendidas");
    assert!(compared > 40_000, "{compared}");
}
