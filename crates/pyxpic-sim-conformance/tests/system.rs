//! El chip entero (`pyxpic_sim::System`: núcleo + bus + Timer0/1/2 + interrupciones) contra el modo dispositivo del simulador viejo (`Sim::device`),
//! cuyos tiempos de interrupción y de los temporizadores están medidos contra el simulador de MPLAB.

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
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
    program_wdt(false, isr, main)
}

fn program_wdt(wdt: bool, isr: &str, main: &str) -> Assembled {
    let wdte = if wdt { "ON" } else { "OFF" };
    assemble(&format!(
        "CONFIG FOSC=INTRC_NOCLKOUT, WDTE={wdte}, MCLRE=ON, LVP=OFF, PWRTE=OFF, BOREN=OFF\nPSECT udata_shr\nwsave: DS 1\nssave: DS 1\nn: DS 1\nm: DS 1\nPSECT resetVec,class=CODE,delta=2\n    goto main\nPSECT intVec,class=CODE,delta=2\n    movwf wsave\n    swapf STATUS,w\n    movwf ssave\n    clrf STATUS\n{isr}\n    swapf ssave,w\n    movwf STATUS\n    swapf wsave,f\n    swapf wsave,w\n    retfie\nPSECT code,class=CODE,delta=2\nmain:\n    clrf n\n    clrf m\n{main}\nfin:\n    goto fin\n"
    ))
}

const N: u16 = 0x72;
const M: u16 = 0x73;

fn new_system(img: &Image) -> System {
    let (pack, sim) = pack();
    let electrical = ElectricalSpec::load(&devices().join("pic16f887")).unwrap_or_else(|e| panic!("{e}"));
    let mut sys = System::new_with(&pack, &sim, Some(&electrical), Fill::Zero).unwrap_or_else(|e| panic!("{e}"));
    // el simulador viejo no modela el arranque del oscilador al despertar ni el PWRT: para compararlos se apaga
    sys.realistic_startup = false;
    let words: Vec<(u32, u16)> = img.iter().collect();
    sys.load_words(words);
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
    random_word_with(rng, false)
}

fn random_word_with(rng: &mut SplitMix, allow_sleep: bool) -> u16 {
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
        if matches!(decode(w), Op::Invalid) || (!allow_sleep && matches!(decode(w), Op::Sleep | Op::Clrwdt)) || Inst::decode(w).is_none() {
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
        sys.realistic_startup = false;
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
            // con T0CS = 1 el motor nuevo cuenta los flancos de RA4 (también los del latch si es salida, como el silicio) y el viejo no: diferencia deliberada
            let t0_external = sys.bus.peek(0x81) >> 5 & 1 != 0 && (sys.bus.peek(0x01) != old.read(0x01) || sys.bus.peek(0x0B) & 4 != old.read(0x0B) & 4);
            // con TMR1GE = 1 el motor nuevo aplica la compuerta de Timer1 (T1G flotante lee 0) y el viejo no la tiene: diferencia deliberada
            let t1_gated = sys.bus.peek(0x10) >> 6 & 1 != 0 && (sys.bus.peek(0x0E) != old.read(0x0E) || sys.bus.peek(0x0F) != old.read(0x0F) || sys.bus.peek(0x0C) & 1 != old.read(0x0C) & 1);
            if to_status || odd || t0_external || t1_gated {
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

// ------------------------------------------------------------------------------------------- SLEEP y perro guardián
/// Corre el nuevo hasta que `stop` sea cierto (con un tope de ciclos).
fn run_new(sys: &mut System, max_cycles: u64, mut stop: impl FnMut(&System) -> bool) -> bool {
    while sys.cpu.cycles < max_cycles {
        if stop(sys) {
            return true;
        }
        sys.step();
    }
    stop(sys)
}

const TO: u8 = 0x10;
const PD: u8 = 0x08;

#[test]
fn the_watchdog_resets_a_stuck_program_and_clrwdt_prevents_it_like_the_old_simulator() {
    // tras el reinicio, TO = 0 y el programa va directo a `fin`
    let stuck = assemble(
        "CONFIG FOSC=INTRC_NOCLKOUT, WDTE=ON, MCLRE=ON, LVP=OFF
PSECT udata_shr
n: DS 1
PSECT resetVec,class=CODE,delta=2
    goto main
PSECT code,class=CODE,delta=2
main:
    btfss STATUS,4
    goto fin
    clrf n
lazo:
    goto lazo
fin:
    goto fin
",
    );
    let end = stuck.symbols["fin"] as u16;
    let mut old = Sim::device(&stuck.image);
    assert!(old.run_until(3_000_000, |s| s.pc == end));
    let mut new = new_system(&stuck.image);
    assert!(run_new(&mut new, 3_000_000, |s| s.cpu.pc == end));
    assert_eq!((new.wdt_resets, old.board().unwrap().wdt_resets), (1, 1));
    // 512 * 128 / 31 kHz = 2,11 s a 4 MHz: el mismo ciclo en los dos
    assert_eq!(new.cpu.cycles, old.cycles, "ciclo en que el programa llega a fin tras el reinicio");
    assert!((2_100_000..2_130_000).contains(&new.cpu.cycles), "{}", new.cpu.cycles);
    // TO = 0 (el programa lo vio) y PD = 1
    assert_eq!(new.bus.peek(0x03) & (TO | PD), PD);
    // el reinicio deja los registros como el viejo (que lo hace a mano): el nuevo lo saca de la columna MCLR/WDT de simregs.json
    for (a, name) in [
        (0x81, "OPTION_REG"),
        (0x85, "TRISA"),
        (0x86, "TRISB"),
        (0x87, "TRISC"),
        (0x88, "TRISD"),
        (0x89, "TRISE"),
        (0x0B, "INTCON"),
        (0x8C, "PIE1"),
        (0x8D, "PIE2"),
        (0x188, "ANSEL"),
        (0x189, "ANSELH"),
    ] {
        // solo los bits que existen: TRISE<7:4> no está implementado y el viejo lo guarda en 1
        let m = new.bus.implemented(a);
        assert_eq!(new.bus.peek(a) & m, old.read(a as usize) & m, "{name} tras el reinicio por el perro guardián");
    }
    assert!(new.warnings.iter().any(|w| w.contains("perro guardián")), "{:?}", new.warnings);

    let fed = assemble(
        "CONFIG FOSC=INTRC_NOCLKOUT, WDTE=ON, MCLRE=ON, LVP=OFF
PSECT resetVec,class=CODE,delta=2
    goto main
PSECT code,class=CODE,delta=2
main:
    clrwdt
    goto main
",
    );
    let mut new = new_system(&fed.image);
    run_new(&mut new, 5_000_000, |_| false);
    assert_eq!(new.wdt_resets, 0);
}

#[test]
fn the_watchdog_wakes_from_sleep_with_to_clear_like_the_old_simulator() {
    let a = program_wdt(
        true,
        "",
        "    BANKSEL OPTION_REG
    movlw 0
    movwf BANKMASK(OPTION_REG)
    BANKSEL PORTB
    sleep
    nop
    incf m,f",
    );
    let (old, new) = run_both(&a, 100_000);
    // 512 / 31 kHz = 16,5 ms
    assert!((16_000..17_500).contains(&new.cpu.cycles), "{}", new.cpu.cycles);
    assert_eq!(new.cpu.cycles, old.cycles, "ciclos al llegar a fin");
    assert_eq!((new.bus.peek(M), new.wdt_resets), (1, 0));
    assert_eq!((old.read(M as usize), old.board().unwrap().wdt_resets), (1, 0));
    // TO = 0 (despertó el perro guardián), PD = 0 (venía de dormir): lo que el programa ve en STATUS
    assert_eq!(new.bus.peek(0x03) & (TO | PD), 0);
    assert_eq!(old.read(0x03) & TO, 0);
}

#[test]
fn sleep_wakes_on_an_enabled_flag_with_or_without_gie_and_keeps_to_set() {
    for gie in [false, true] {
        let main = format!(
            "    BANKSEL ANSELH
    clrf BANKMASK(ANSELH)
    BANKSEL PORTB
    bsf INTE
{}    sleep
    nop
    incf m,f",
            if gie {
                "    bsf GIE
"
            } else {
                ""
            }
        );
        let a = program_wdt(
            false,
            "    bcf INTF
    incf n,f",
            &main,
        );
        let end = a.symbols["fin"] as u16;
        let mut new = new_system(&a.image);
        // el mundo exterior levanta INTF (el pin INT llegará con el modelo de pines): a los 5000 ciclos, estando dormido
        assert!(run_new(&mut new, 5_000, |s| s.cpu.halted && s.cpu.cycles >= 5_000), "gie={gie}: no se durmió");
        assert!(new.cpu.halted);
        let (a_flag, b_flag) = new.bus.bit_of("INTF").unwrap();
        new.bus.hw_set(a_flag, 1 << b_flag, 1 << b_flag);
        assert!(run_new(&mut new, 100_000, |s| s.cpu.pc == end), "gie={gie}");
        assert_eq!((new.bus.peek(N), new.bus.peek(M)), (u8::from(gie), 1), "gie={gie}");
        // despertó una interrupción, no el perro guardián: TO sigue en 1 y PD en 0
        assert_eq!(new.bus.peek(0x03) & (TO | PD), TO, "gie={gie}");
    }
}

#[test]
fn timers_stop_in_sleep_but_the_watchdog_keeps_counting() {
    // WDTE = ON, OPTION_REG = 0xD0: T0CS = 0 (reloj interno), PSA = 0 (el preescalador es de TMR0, 1:2) y el perro guardián sin preescalador
    // (512 / 31 kHz = 16 516 ciclos); TMR0 se pone a 0, se duerme, y al despertar se lee TMR0
    let words: Vec<u16> = vec![
        0x1683, 0x30D0, 0x0081, 0x1283, // BSF RP0 ; MOVLW 0xD0 ; MOVWF OPTION_REG ; BCF RP0
        0x0181, // CLRF TMR0
        0x0063, // SLEEP
        0x0000, 0x0801, 0x00A0, 0x280A, // NOP ; MOVF TMR0,W ; MOVWF 0x20 ; GOTO $
    ];
    let mut img = Image::new();
    img.extend(0, &words).unwrap();
    img.set(0x2007, 0x3FFF).unwrap(); // WDTE = 1
    let mut new = new_system(&img);
    assert!(run_new(&mut new, 100_000, |s| s.cpu.pc == 9));
    assert_eq!(new.wdt_resets, 0, "durmiendo vence el perro guardián y despierta; no reinicia");
    assert!((16_000..17_500).contains(&new.cpu.cycles), "{}", new.cpu.cycles);
    // si TMR0 hubiese seguido contando dormido valdría ~8000; despertó con el valor que tenía al dormirse (más lo de las instrucciones previas)
    // CLRF TMR0 salta los tres siguientes incrementos (el de su ciclo, el de SLEEP y el primero tras despertar): TMR0 sigue en 0
    assert_eq!(new.bus.peek(0x20), 0, "TMR0 = {}", new.bus.peek(0x20));
}

/// Programas al azar con SLEEP y CLRWDT y el perro guardián encendido, comparados ciclo a ciclo con el modo dispositivo del viejo. Cada semilla acaba en su primer
/// reinicio por el perro guardián (el viejo no restablece todo lo que el silicio restablece: banderas de PIR1, estado interno de los temporizadores).
#[test]
fn random_programs_with_sleep_clrwdt_and_the_watchdog_run_in_lockstep() {
    let (pack, sim) = pack();
    let electrical = ElectricalSpec::load(&devices().join("pic16f887")).unwrap();
    let (mut compared, mut asleep, mut wakes, mut sleeps) = (0u64, 0u64, 0u64, 0u64);
    for seed in 100..130u64 {
        let mut rng = SplitMix(seed);
        // SLEEP y CLRWDT entre muchas instrucciones al azar (la palabra de SLEEP es 1 entre 16 384: sin inyectarla casi nunca saldría)
        let words: Vec<u16> = (0..8192)
            .map(|_| match rng.below(100) {
                0..=1 => 0x0063, // SLEEP
                2..=3 => 0x0064, // CLRWDT
                _ => random_word_with(&mut rng, false),
            })
            .collect();
        let mut img = Image::new();
        img.extend(0, &words).unwrap();
        img.set(0x2007, 0x3FFF).unwrap(); // WDTE = 1
        let mut old = Sim::device(&img);
        let mut sys = System::new_with(&pack, &sim, Some(&electrical), Fill::Zero).unwrap();
        sys.realistic_startup = false;
        sys.load_words(img.iter());
        // OPTION_REG = 0xD0: TMR0 con su preescalador y el perro guardián sin preescalador (16 516 ciclos), y FSR en la RAM de usuario
        for (a, v) in [(0x81, 0xD0u8), (4, 0x20)] {
            old.write(a, v);
            sys.bus.poke(a as u16, v);
        }
        while old.cycles < 120_000 {
            let was_halted = old.halted;
            if was_halted != sys.cpu.halted {
                panic!("semilla {seed}: dormido nuevo={} viejo={} en el ciclo {}", sys.cpu.halted, was_halted, old.cycles);
            }
            let op = decode(sys.cpu.fetch_word(old.pc));
            let t = if was_halted { None } else { target(&old, op) };
            if !was_halted && op_is_indirect(op) && t.is_some_and(|a| matches!(sys.bus.canonical(a), Some(0x02 | 0x0A))) {
                break;
            }
            let to_status = t.is_some_and(|a| sys.bus.canonical(a) == Some(STATUS) && !matches!(op, Op::Btfsc(..) | Op::Btfss(..)));
            let odd = t.is_some_and(|a| (!known_target(&sys, a) || sys.bus.implemented(a) != 0xFF) && sys.bus.canonical(a) != Some(STATUS));
            let resets_before = old.board().unwrap().wdt_resets;
            old.step();
            sys.step();
            // El perro guardián corre con su propio oscilador: cuenta también los ciclos de entrada a la interrupción. El viejo solo cuenta los de las
            // instrucciones (diferencia deliberada, el viejo se atrasa 2 o 3 ciclos por interrupción): la comparación acaba en la primera.
            if sys.interrupts > 0 {
                break;
            }
            // OSCCON cambia el reloj: el viejo lo aplica al instante y el nuevo tras el tiempo de sincronización del conmutador (DS40001291H 4.5.5),
            // de modo que los ciclos del perro guardián pueden diferir en uno o dos; la comparación acaba ahí (los directos están en pyxpic-sim)
            if old.fosc_hz != 4_000_000 {
                break;
            }
            if old.board().unwrap().wdt_resets != resets_before || sys.wdt_resets > 0 {
                assert_eq!(
                    (sys.wdt_resets, old.board().unwrap().wdt_resets),
                    (1, resets_before + 1),
                    "semilla {seed}: el reinicio por el perro guardián no coincide (ciclos nuevo={} viejo={}, dormido antes={was_halted}, op={op:?}, OPTION nuevo={:#04x} viejo={:#04x}, WDTCON viejo={:#04x}, fosc viejo={}, sleeps={sleeps})",
                    sys.cpu.cycles,
                    old.cycles,
                    sys.bus.peek(0x81),
                    old.read(0x81),
                    old.read(0x105),
                    old.fosc_hz
                );
                assert_eq!(sys.cpu.cycles, old.cycles, "semilla {seed}: ciclo del reinicio");
                break;
            }
            if was_halted {
                asleep += 1;
                if old.halted {
                    // sigue dormido: no cambia nada salvo el reloj y el contador del perro guardián; el estado completo se compara al despertar
                    assert_eq!((sys.cpu.cycles, sys.cpu.halted), (old.cycles, true), "semilla {seed}: durmiendo");
                    continue;
                }
                wakes += 1;
            } else if op == Op::Sleep {
                sleeps += 1;
            }
            let t1_gated = sys.bus.peek(0x10) >> 6 & 1 != 0 && (sys.bus.peek(0x0E) != old.read(0x0E) || sys.bus.peek(0x0F) != old.read(0x0F) || sys.bus.peek(0x0C) & 1 != old.read(0x0C) & 1);
            if to_status || odd || t1_gated {
                resync(&old, &mut sys);
                continue;
            }
            if let Some(m) = compare(&old, &sys) {
                panic!("semilla {seed} (PC antes {:#06x}, {op:?}, dormido={was_halted}): {m}", sys.cpu.pc);
            }
            compared += 1;
        }
    }
    println!("{compared} pasos comparados, {asleep} ciclos dormido, {sleeps} SLEEP ejecutados, {wakes} despertares");
    assert!(sleeps >= 10 && wakes >= 5, "la prueba no durmió ni despertó lo bastante: {sleeps} SLEEP, {wakes} despertares");
}

#[test]
fn the_watchdog_period_follows_the_internal_oscillator_after_osccon_changes_like_the_old_simulator() {
    // OSCCON = 0x70 (8 MHz) y luego dormir con el perro guardián sin preescalador: 512 / 31 kHz = 16,5 ms = 33 032 ciclos de 0,5 µs
    let a = program_wdt(
        true,
        "",
        "    BANKSEL OSCCON
    movlw 0x70
    movwf BANKMASK(OSCCON)
    BANKSEL OPTION_REG
    movlw 0
    movwf BANKMASK(OPTION_REG)
    BANKSEL PORTB
    nop
    nop
    nop
    sleep
    nop
    incf m,f",
    );
    let (old, new) = run_both(&a, 200_000);
    assert_eq!(old.fosc_hz, 8_000_000);
    assert_eq!(1_000_000_000_000 / new.cpu.tosc_ps, 8_000_000, "el reloj del sistema pasó a 8 MHz");
    assert!((33_000..33_200).contains(&new.cpu.cycles), "{}", new.cpu.cycles);
    // el viejo aplica el cambio al instante y el nuevo tras la sincronización del conmutador: mismo ciclo o a lo sumo unos pocos de diferencia
    let diff = new.cpu.cycles.abs_diff(old.cycles);
    assert!(diff <= 3, "ciclos nuevo={} viejo={}", new.cpu.cycles, old.cycles);
    assert_eq!(new.bus.peek(M), 1);
    // HTS = 1 (HFINTOSC estable) y, con el perro guardián habilitado, LTS = 1 también
    assert_eq!(new.bus.peek(0x8F) & 0x06, 0x06);
}
