//! El modo de chip entero del simulador (`Sim::device`): interrupciones automaticas, pines, SLEEP, perro guardian, CCP y pila.
//! Con `PYXPIC_TEST_MDB` (ruta de `mdb.bat` de MPLAB X) los mismos programas se comparan ademas con el simulador de MPLAB.

use std::path::PathBuf;
use std::process::Command;

use pyxpic_device::DevicePack;
use pyxpic_pic14::sim::Sim;
use pyxpic_pic14::{assemble_with, AsmEnv, Assembled};

fn assemble(body: &str) -> Assembled {
    let pack = DevicePack::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887")).unwrap();
    let mut env = AsmEnv::from_pack(&pack);
    let mut links = vec!["-presetVec=0h".to_string()];
    if body.contains("PSECT intVec") {
        links.push("-pintVec=4h".to_string());
    }
    env.add_link_options(&links).unwrap();
    let source = format!("PROCESSOR 16F887\n#include <xc.inc>\n{body}\n    END\n");
    assemble_with(&source, &env).unwrap_or_else(|e| panic!("{e:?}\n{source}"))
}

/// CONFIG sin perro guardian (salvo que se pida), vectores, y `isr`/`main` del programa; `main` acaba en `fin`.
fn program(wdt: bool, isr: &str, main: &str) -> Assembled {
    let wdte = if wdt { "ON" } else { "OFF" };
    assemble(&format!(
        "CONFIG FOSC=INTRC_NOCLKOUT, WDTE={wdte}, MCLRE=ON, LVP=OFF, PWRTE=OFF, BOREN=OFF\nPSECT udata_shr\nwsave: DS 1\nssave: DS 1\nn: DS 1\nm: DS 1\nPSECT resetVec,class=CODE,delta=2\n    goto main\nPSECT intVec,class=CODE,delta=2\n    movwf wsave\n    swapf STATUS,w\n    movwf ssave\n    clrf STATUS\n{isr}\n    swapf ssave,w\n    movwf STATUS\n    swapf wsave,f\n    swapf wsave,w\n    retfie\nPSECT code,class=CODE,delta=2\nmain:\n    clrf n\n    clrf m\n{main}\nfin:\n    goto fin\n"
    ))
}

const N: usize = 0x72;
const M: usize = 0x73;

/// Corre hasta `fin` (y unos ciclos mas) o falla.
fn run(a: &Assembled, cycles: u64) -> Sim {
    let mut s = Sim::device(&a.image);
    let end = a.symbols["fin"] as u16;
    assert!(s.run_until(cycles, |s| s.pc == end), "no llego a 'fin' (pc={:#x}, n={})", s.pc, s.read(N));
    s
}

const TIMER0: (&str, &str) = (
    "    bcf T0IF\n    incf n,f",
    // Timer0 con preescalador 1:2: desborda cada 512 ciclos
    "    BANKSEL OPTION_REG\n    movlw 0\n    movwf BANKMASK(OPTION_REG)\n    BANKSEL INTCON\n    clrf TMR0\n    bsf T0IE\n    bsf GIE\nespera:\n    movlw 5\n    subwf n,w\n    btfss CARRY\n    goto espera\n    bcf GIE",
);

const TIMER2: (&str, &str) = (
    "    BANKSEL PIR1\n    bcf TMR2IF\n    incf n,f",
    "    BANKSEL PR2\n    movlw 99\n    movwf BANKMASK(PR2)\n    bsf TMR2IE\n    BANKSEL T2CON\n    movlw 0x04\n    movwf T2CON\n    bsf PEIE\n    bsf GIE\nespera:\n    movlw 4\n    subwf n,w\n    btfss CARRY\n    goto espera\n    bcf GIE",
);

#[test]
fn timer_interrupts_arrive_on_their_own() {
    for (isr, main) in [TIMER0, TIMER2] {
        let a = program(false, isr, main);
        let s = run(&a, 100_000);
        assert!(s.read(N) >= 4, "{}", s.read(N));
        assert!(s.board().unwrap().warnings.is_empty(), "{:?}", s.board().unwrap().warnings);
        // sin el modo completo nadie atiende la bandera: el programa no avanza
        let mut plain = Sim::new(&a.image);
        assert!(!plain.run_until(100_000, |s| s.pc == a.symbols["fin"] as u16));
    }
}

#[test]
fn a_button_raises_the_int_and_the_change_interrupts() {
    // INT (RB0) por flanco de subida e interrupcion por cambio en RB4: n cuenta los INT y m los cambios
    let isr = "    btfss INTF\n    goto cambio\n    bcf INTF\n    incf n,f\ncambio:\n    btfss RBIF\n    goto salir\n    movf PORTB,w\n    bcf RBIF\n    incf m,f\nsalir:";
    let main = "    BANKSEL ANSELH\n    clrf BANKMASK(ANSELH)\n    BANKSEL IOCB\n    movlw 0x10\n    movwf BANKMASK(IOCB)\n    bsf BANKMASK(OPTION_REG),6\n    BANKSEL PORTB\n    movf PORTB,w\n    bsf INTE\n    bsf RBIE\n    bsf GIE\nespera:\n    movlw 2\n    subwf m,w\n    btfss CARRY\n    goto espera";
    let a = program(false, isr, main);
    let mut s = Sim::device(&a.image);
    s.set_input('B', 0, Some(false));
    s.set_input('B', 4, Some(false));
    s.schedule_input(500, 'B', 0, Some(true));
    s.schedule_input(700, 'B', 0, Some(false)); // el flanco de bajada no cuenta
    s.schedule_input(900, 'B', 4, Some(true));
    s.schedule_input(1100, 'B', 0, Some(true));
    s.schedule_input(1300, 'B', 4, Some(false));
    assert!(s.run_until(100_000, |s| s.pc == a.symbols["fin"] as u16));
    assert_eq!((s.read(N), s.read(M)), (2, 2));
}

#[test]
fn pins_show_the_latch_the_outside_level_and_the_weak_pull_ups() {
    let a = program(false, "", "    BANKSEL ANSEL\n    clrf BANKMASK(ANSEL)\n    clrf BANKMASK(ANSELH)\n    BANKSEL TRISD\n    movlw 0x0F\n    movwf BANKMASK(TRISD)\n    movlw 0xFF\n    movwf BANKMASK(WPUB)\n    bcf BANKMASK(OPTION_REG),7\n    BANKSEL PORTD\n    movlw 0xA5\n    movwf PORTD\n    movf PORTD,w\n    movwf n\n    movf PORTB,w\n    movwf m");
    let mut s = Sim::device(&a.image);
    s.set_input('D', 1, Some(true));
    s.set_input('B', 3, Some(false)); // un boton que lleva RB3 a tierra
    assert!(s.run_until(1000, |s| s.pc == a.symbols["fin"] as u16));
    // RD7..4 son salida (0xA_), RD3..0 entrada: solo RD1 tiene algo fuera
    assert_eq!(s.read(N), 0xA2);
    // PORTB con pull-ups: todo en 1 menos el pulsado
    assert_eq!(s.read(M), 0xF7);
    assert!(s.pin_level('D', 7) && !s.pin_level('D', 6) && s.pin_level('D', 1));
    // un pin analogico lee 0 aunque haya señal
    let analog = program(false, "", "    BANKSEL PORTB\n    movf PORTB,w\n    movwf n");
    let mut s = Sim::device(&analog.image);
    s.set_input('B', 0, Some(true));
    assert!(s.run_until(1000, |s| s.pc == analog.symbols["fin"] as u16));
    assert_eq!(s.read(N), 0, "RB0 es AN12 tras el reset");
}

#[test]
fn sleep_wakes_on_an_enabled_flag_with_or_without_gie() {
    for gie in [false, true] {
        let main = format!("    BANKSEL ANSELH\n    clrf BANKMASK(ANSELH)\n    BANKSEL PORTB\n    bsf INTE\n{}    sleep\n    nop\n    incf m,f", if gie { "    bsf GIE\n" } else { "" });
        let a = program(false, "    bcf INTF\n    incf n,f", &main);
        let mut s = Sim::device(&a.image);
        s.set_input('B', 0, Some(false));
        s.schedule_input(5_000, 'B', 0, Some(true));
        assert!(s.run_until(100_000, |s| s.pc == a.symbols["fin"] as u16), "gie={gie}");
        assert!(s.cycles >= 5_000);
        assert_eq!((s.read(N), s.read(M)), (u8::from(gie), 1), "gie={gie}");
    }
}

#[test]
fn the_watchdog_resets_a_stuck_program_and_clrwdt_prevents_it() {
    // tras el reinicio, TO = 0 y el programa va directo a `fin`
    let stuck = assemble("CONFIG FOSC=INTRC_NOCLKOUT, WDTE=ON, MCLRE=ON, LVP=OFF\nPSECT udata_shr\nn: DS 1\nPSECT resetVec,class=CODE,delta=2\n    goto main\nPSECT code,class=CODE,delta=2\nmain:\n    btfss STATUS,4\n    goto fin\n    clrf n\nlazo:\n    goto lazo\nfin:\n    goto fin\n");
    let mut s = Sim::device(&stuck.image);
    assert!(s.run_until(3_000_000, |s| s.pc == stuck.symbols["fin"] as u16));
    assert_eq!(s.board().unwrap().wdt_resets, 1);
    // a 4 MHz, WDTCON 1:512 y el preescalador de OPTION 1:128 (tras el reset): 512 * 128 / 31 kHz = 2,11 s
    assert!((2_100_000..2_130_000).contains(&s.cycles), "{}", s.cycles);

    let fed = assemble("CONFIG FOSC=INTRC_NOCLKOUT, WDTE=ON, MCLRE=ON, LVP=OFF\nPSECT resetVec,class=CODE,delta=2\n    goto main\nPSECT code,class=CODE,delta=2\nmain:\n    clrwdt\n    goto main\n");
    let mut s = Sim::device(&fed.image);
    s.run_until(5_000_000, |_| false);
    assert_eq!(s.board().unwrap().wdt_resets, 0);
}

#[test]
fn the_watchdog_wakes_from_sleep() {
    let a = program(true, "", "    BANKSEL OPTION_REG\n    movlw 0\n    movwf BANKMASK(OPTION_REG)\n    BANKSEL PORTB\n    sleep\n    nop\n    incf m,f");
    let s = run(&a, 100_000);
    // 512 / 31 kHz = 16,5 ms
    assert!((16_000..17_500).contains(&s.cycles), "{}", s.cycles);
    assert_eq!((s.read(M), s.board().unwrap().wdt_resets), (1, 0));
    assert_eq!(s.read(0x03) & 0x10, 0, "TO = 0");
}

#[test]
fn compare_and_capture_modules() {
    // comparacion: CCP1 en modo "set" sube RC2 cuando TMR1 llega a 1000, y CCP1IF queda puesto
    let a = program(false, "", "    BANKSEL TRISC\n    bcf BANKMASK(TRISC),2\n    BANKSEL CCPR1L\n    movlw LOW 1000\n    movwf CCPR1L\n    movlw HIGH 1000\n    movwf CCPR1H\n    movlw 0x08\n    movwf CCP1CON\n    movlw 0x01\n    movwf T1CON\nespera:\n    btfss CCP1IF\n    goto espera\n    movf TMR1H,w\n    movwf n");
    let s = run(&a, 10_000);
    assert!(s.pin_level('C', 2), "RC2 sube en la coincidencia");
    assert_eq!(s.read(N), 3, "TMR1 ronda 1000 (0x03E8) al verlo");
    // captura: en cada flanco de subida de RC2 se copia TMR1
    let b = program(false, "", "    BANKSEL CCPR1L\n    movlw 0x05\n    movwf CCP1CON\n    movlw 0x01\n    movwf T1CON\nespera:\n    btfss CCP1IF\n    goto espera");
    let mut s = Sim::device(&b.image);
    s.set_input('C', 2, Some(false));
    s.schedule_input(2_000, 'C', 2, Some(true));
    assert!(s.run_until(10_000, |s| s.pc == b.symbols["fin"] as u16));
    let captured = u16::from(s.read(0x15)) | u16::from(s.read(0x16)) << 8;
    assert!((1970..2005).contains(&captured), "{captured}");
}

#[test]
fn the_call_stack_is_visible_and_overflow_is_reported() {
    let a = program(false, "", "    call uno\n    goto fin\nuno:\n    call dos\n    return\ndos:\n    incf n,f\n    return");
    let mut s = Sim::device(&a.image);
    assert!(s.run_until(1000, |s| s.pc == a.symbols["dos"] as u16));
    let stack = s.call_stack();
    assert_eq!(stack.len(), 2);
    assert_eq!(stack[1], a.symbols["main"] as u16 + 3, "la llamada mas antigua, al final");
    // recursion sin fin: la novena llamada desborda
    let b = program(false, "", "sin_fin:\n    call sin_fin");
    let mut s = Sim::device(&b.image);
    s.run_until(200, |_| false);
    assert!(s.board().unwrap().warnings.iter().any(|w| w.contains("desbordamiento")), "{:?}", s.board().unwrap().warnings);
}

/// Los programas que no necesitan señales de fuera, comparados con el simulador de MPLAB: W, STATUS, la RAM usada y los ciclos hasta `fin`.
#[test]
fn matches_the_mplab_simulator() {
    let Ok(mdb) = std::env::var("PYXPIC_TEST_MDB") else {
        eprintln!("omitida: indica PYXPIC_TEST_MDB (ruta de mdb.bat)");
        return;
    };
    let cases: Vec<(&str, Assembled)> = vec![
        ("interrupcion de Timer0", program(false, TIMER0.0, TIMER0.1)),
        ("interrupcion de Timer2", program(false, TIMER2.0, TIMER2.1)),
        ("pines", program(false, "", "    BANKSEL ANSEL\n    clrf BANKMASK(ANSEL)\n    clrf BANKMASK(ANSELH)\n    BANKSEL TRISD\n    movlw 0x0F\n    movwf BANKMASK(TRISD)\n    BANKSEL PORTD\n    movlw 0xA5\n    movwf PORTD\n    movf PORTD,w\n    andlw 0xF0\n    movwf n")),
        ("pila y aritmetica", program(false, "", "    movlw 200\n    movwf n\n    call suma\n    goto fin\nsuma:\n    addlw 100\n    movwf m\n    call resta\n    return\nresta:\n    sublw 10\n    return")),
        ("comparacion CCP1", program(false, "", "    BANKSEL CCPR1L\n    movlw 200\n    movwf CCPR1L\n    clrf CCPR1H\n    movlw 0x0A\n    movwf CCP1CON\n    movlw 0x01\n    movwf T1CON\nespera:\n    btfss CCP1IF\n    goto espera\n    incf n,f")),
    ];
    let dir = std::env::temp_dir().join(format!("pyxpic-mdb-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut differences = Vec::new();
    for (k, (name, a)) in cases.iter().enumerate() {
        let hex = dir.join(format!("c{k}.hex"));
        std::fs::write(&hex, a.image.to_intel_hex(16)).unwrap();
        let end = a.symbols["fin"];
        let script = dir.join(format!("c{k}.mdb"));
        let hex_path = hex.to_string_lossy().replace('\\', "/");
        std::fs::write(&script, format!("device PIC16F887\nhwtool sim\nprogram \"{hex_path}\"\nbreak *0x{end:X}\nrun\nwait 120000\nprint /x WREG\nprint /x STATUS\nx /2xb 0x72\nstopwatch\nquit\n"))
            .unwrap();
        let o = Command::new("cmd").args(["/c", &mdb]).arg(&script).output().unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        let after = |key: &str| text.lines().find_map(|l| l.trim().strip_prefix(key)).map(str::to_string);
        let hex_value = |s: Option<String>| s.and_then(|v| u64::from_str_radix(v.trim(), 16).ok());
        let w = hex_value(after("WREG="));
        let status = hex_value(after("STATUS="));
        let cycles = text.lines().find_map(|l| l.trim().strip_prefix("Stopwatch cycle count = ")).and_then(|l| l.split_whitespace().next()).and_then(|v| v.parse::<u64>().ok());
        // `x /2xb` imprime los dos bytes (n y m) en una linea
        let bytes: Vec<u64> = text
            .lines()
            .filter(|l| l.split_whitespace().count() == 2 && l.split_whitespace().all(|w| w.len() == 2))
            .find_map(|l| l.split_whitespace().map(|w| u64::from_str_radix(w, 16).ok()).collect())
            .unwrap_or_default();
        let s = run(a, 1_000_000);
        let ours = (u64::from(s.w), u64::from(s.read(0x03)), u64::from(s.read(N)), u64::from(s.read(M)), s.cycles);
        let theirs = match (w, status, cycles, bytes.as_slice()) {
            (Some(w), Some(st), Some(c), [n, m]) => (w, st, *n, *m, c),
            _ => panic!("{name}: no se entendio la salida de mdb:\n{text}"),
        };
        // STATUS: se comparan Z, DC, C y los bits de banco
        let mask = |t: (u64, u64, u64, u64, u64)| (t.0, t.1 & 0xE7, t.2, t.3, t.4);
        if mask(ours) != mask(theirs) {
            differences.push(format!("{name}: (W, STATUS, n, m, ciclos)\n  MPLAB  {theirs:?}\n  PyxPic {ours:?}"));
        } else {
            eprintln!("{name}: igual que MPLAB {ours:?}");
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// Cuantas instrucciones se ejecutan y cuantos ciclos pasan desde que se enciende el temporizador hasta la interrupcion: valores
/// medidos en el simulador de MPLAB X 6.35 (inhibicion de TMR0 tras escribirlo, preescalador, arranque de Timer2 y latencia).
#[test]
fn interrupt_timing_is_the_one_measured_in_mplab() {
    let timer0 =
        |value: u8, option: u8| format!("    BANKSEL OPTION_REG\n    movlw {option}\n    movwf BANKMASK(OPTION_REG)\n    BANKSEL TMR0\n    movlw {value}\n    movwf TMR0\n    bsf T0IE\n    bsf GIE\n");
    let timer2 =
        |pr2: u8, t2con: u8| format!("    BANKSEL PR2\n    movlw {pr2}\n    movwf BANKMASK(PR2)\n    bsf TMR2IE\n    BANKSEL T2CON\n    movlw {t2con}\n    movwf T2CON\n    bsf PEIE\n    bsf GIE\n");
    // (preparacion, instrucciones `incf` antes de saltar, ciclos hasta `fin`)
    let cases = [
        (timer0(0xF8, 0xC8), 0x09, 26),
        (timer0(0xF9, 0xC8), 0x08, 25),
        (timer0(0xF8, 0xC0), 0x11, 34),
        (timer0(0xF4, 0xC0), 0x19, 42),
        (timer2(20, 4), 0x14, 38),
        (timer2(21, 4), 0x15, 39),
        (timer2(6, 5), 0x1B, 45),
    ];
    for (setup, count, cycles) in cases {
        let source = format!(
            "CONFIG FOSC=INTRC_NOCLKOUT, WDTE=OFF, MCLRE=ON, LVP=OFF\nPSECT udata_shr\nn: DS 1\nm: DS 1\nPSECT resetVec,class=CODE,delta=2\n    goto main\nPSECT intVec,class=CODE,delta=2\n    movf m,w\n    movwf n\nfin:\n    goto fin\nPSECT code,class=CODE,delta=2\nmain:\n    clrf m\n{setup}{}    goto fin\n",
            "    incf m,f\n".repeat(80)
        );
        let a = assemble(&source);
        let s = run(&a, 10_000);
        assert_eq!((s.read(0x70), s.cycles), (count, cycles), "{setup}");
    }
}

#[test]
fn the_adc_with_its_own_clock_wakes_the_chip() {
    // ADCS = 11 (FRC): se pone GO y se duerme; la interrupcion del ADC lo despierta con el resultado listo
    let a = program(false, "    BANKSEL PIR1\n    bcf ADIF\n    incf n,f", "    BANKSEL PIE1\n    bsf ADIE\n    BANKSEL ADCON0\n    movlw 0xC1\n    movwf ADCON0\n    bsf PEIE\n    bsf GIE\n    call esperar\n    bsf GO_nDONE\n    sleep\n    nop\n    movf ADRESH,w\n    movwf m\n    goto fin\nesperar:\n    return");
    let mut s = Sim::device(&a.image);
    s.adc_inputs[0] = 0x3FF;
    assert!(s.run_until(10_000, |s| s.pc == a.symbols["fin"] as u16));
    assert_eq!(s.read(N), 1);
    assert_ne!(s.read(M), 0, "ADRESH con la conversion de AN0");
}
