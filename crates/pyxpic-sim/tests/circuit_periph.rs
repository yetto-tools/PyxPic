//! M3k: los periféricos sobre la red física: buffers TTL/Schmitt por pin, lectura de pines que maneja un periférico, UART, PWM, SPI, ADC con impedancia de fuente.
use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::circuit::{CircuitBuilder, CircuitSim, DiagKind, NetId, Part, GND};
use pyxpic_sim::stress::StressKind;

const US: u64 = 1_000_000;
const MS: u64 = 1_000_000_000;

struct Chip {
    pack: DevicePack,
    sim: SimRegisters,
    el: ElectricalSpec,
}

fn chip() -> Chip {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    Chip { pack: DevicePack::load(&dir).unwrap(), sim: SimRegisters::load(&dir).unwrap(), el: ElectricalSpec::load(&dir).unwrap() }
}

fn words(p: &[u16]) -> Vec<(u32, u16)> {
    p.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x3FD4), (0x2008, 0x3FFF)]).collect()
}

fn base(ch: &Chip) -> (CircuitBuilder<'_>, NetId) {
    let mut b = CircuitBuilder::new(&ch.pack, &ch.sim, &ch.el, 1);
    let vdd = b.net("VDD");
    b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.2, ramp: None });
    b.pic_power(vdd, 0.003, 1.0e6);
    (b, vdd)
}

fn r(name: &str, a: NetId, b: NetId, ohms: f64) -> Part {
    Part::Resistor { name: name.into(), a, b, ohms, tol: 0.0 }
}

fn cap(name: &str, a: NetId, farads: f64) -> Part {
    Part::Capacitor { name: name.into(), a, b: GND, farads, esr: 0.0 }
}

fn kinds(c: &CircuitSim) -> Vec<DiagKind> {
    c.diagnostics.iter().map(|d| d.kind).collect()
}

/// BSF RP0; BSF RP1; CLRF ANSELH; BCF RP1; BCF RP0; (5) MOVF PORTB,W; MOVWF 0x20; GOTO 5.
const READ_PORTB: [u16; 8] = [0x1683, 0x1703, 0x0189, 0x1303, 0x1283, 0x0806, 0x00A0, 0x2805];

fn int_pin_at(ch: &Chip, r_top: f64, r_bot: f64) -> CircuitSim {
    let (mut b, vdd) = base(ch);
    let mid = b.net("MID");
    b.add(r("R1", vdd, mid, r_top)).add(r("R2", mid, GND, r_bot));
    b.pic_pin("RB1", mid).unwrap().pic_pin("RB0", mid).unwrap().program(words(&READ_PORTB));
    let mut c = b.build().unwrap();
    c.run_until(300 * US);
    c
}

#[test]
fn rb0_reads_as_ttl_on_the_port_and_as_schmitt_for_int_according_to_the_manufacturer_table() {
    // 2,5 V: por encima del VIH TTL (0,25·VDD + 0,8 = 2,05 V) y por debajo del del Schmitt (0,8·VDD = 4 V)
    let ch = chip();
    let c = int_pin_at(&ch, 10_000.0, 10_000.0);
    let v = c.sys.bus.peek(0x20);
    assert_eq!(v & 3, 3, "RB0 y RB1 como puerto son TTL (tabla 1-2 del DS40001291H): leen 1");
    assert_eq!(c.sys.bus.peek(0x0B) & 2, 0, "pero INT es Schmitt: a 2,5 V no ve un flanco de subida");
    assert!(!kinds(&c).contains(&DiagKind::BufferUnknown));
    // 4,5 V: el Schmitt también lo ve y INTF sube
    let hi = int_pin_at(&ch, 1_000.0, 9_000.0);
    assert_eq!(hi.sys.bus.peek(0x0B) & 2, 2, "a 4,5 V INT sí detecta el flanco");
}

#[test]
fn a_pin_the_chip_has_no_buffer_table_for_is_read_as_ttl_and_flagged_as_unknown() {
    let ch = chip();
    let mut pack = ch.pack.clone();
    for pin in pack.pins.packages[0].pins.iter_mut() {
        pin.buffers = None;
    }
    let (mut b, vdd) = {
        let mut b = CircuitBuilder::new(&pack, &ch.sim, &ch.el, 1);
        let vdd = b.net("VDD");
        b.add(Part::Supply { name: "V1".into(), net: vdd, volts: 5.0, ohms: 0.2, ramp: None });
        b.pic_power(vdd, 0.003, 1.0e6);
        (b, vdd)
    };
    let mid = b.net("MID");
    b.add(r("R1", vdd, mid, 10_000.0)).add(r("R2", mid, GND, 10_000.0));
    b.pic_pin("RB1", mid).unwrap().program(words(&READ_PORTB));
    let mut c = b.build().unwrap();
    c.run_until(300 * US);
    assert!(kinds(&c).contains(&DiagKind::BufferUnknown), "{:?}", c.diagnostics);
    assert_eq!(c.sys.bus.peek(0x20) & 2, 2);
}

/// BSF RP0; MOVLW 0x24; MOVWF TXSTA; BCF RP0; MOVLW 0x80; MOVWF RCSTA; (6) MOVF PORTC,W; MOVWF 0x20; GOTO 6.
const READ_TX_PIN: [u16; 9] = [0x1683, 0x3024, 0x0098, 0x1283, 0x3080, 0x0098, 0x0807, 0x00A0, 0x2806];

fn tx_pin_read(ch: &Chip, load_ohms: f64) -> CircuitSim {
    let (mut b, _) = base(ch);
    let tx = b.net("TX_NET");
    b.add(r("RLOAD", tx, GND, load_ohms)).pic_pin("RC6", tx).unwrap().program(words(&READ_TX_PIN));
    let mut c = b.build().unwrap();
    c.run_until(300 * US);
    c
}

#[test]
fn a_pin_taken_by_the_uart_reads_the_voltage_the_net_leaves_it() {
    let ch = chip();
    let free = tx_pin_read(&ch, 100_000.0);
    assert_eq!(free.sys.bus.peek(0x20) >> 6 & 1, 1, "la línea TX en reposo está en alto");
    let loaded = tx_pin_read(&ch, 10.0);
    assert_eq!(loaded.sys.bus.peek(0x20) >> 6 & 1, 0, "con 10 Ω a masa TX en reposo lee 0 aunque el EUSART la mande a 1");
    assert!(loaded.diagnostics.iter().any(|d| d.component == "PIC RC6"), "{:?}", loaded.diagnostics);
}

/// Configura el EUSART asíncrono a 9615 baudios, envía 0x55 y espera un carácter: RCREG en 0x20, 0x21 = 1 al recibirlo, FERR en 0x22.
fn uart_loopback_program() -> Vec<u16> {
    // SPEN primero y, tras unos microsegundos para que la línea TX se asiente en alto, CREN: el receptor no arranca con la línea en bajo
    let mut p = vec![
        0x1683, 0x3024, 0x0098, 0x3019, 0x0099, 0x1283, // TXSTA = TXEN|BRGH, SPBRG = 25
        0x3080, 0x0098, // RCSTA = SPEN
        0x300A, 0x00B0, 0x0BB0, 0x2800 | 10, // MOVLW 10; MOVWF 0x30; DECFSZ 0x30,F; GOTO 10
        0x3090, 0x0098, // RCSTA = SPEN|CREN
        0x3055, 0x0099, // MOVLW 0x55; MOVWF TXREG
    ];
    let here = p.len() as u16;
    p.extend([0x1E8C, 0x2800 | here]); // BTFSS PIR1,RCIF; GOTO here
    p.extend([0x0818, 0x00A2, 0x081A, 0x00A0, 0x3001, 0x00A1]); // MOVF RCSTA,W; MOVWF 0x22 (FERR/OERR); MOVF RCREG,W; MOVWF 0x20; MOVLW 1; MOVWF 0x21
    let h = p.len() as u16;
    p.push(0x2800 | h);
    p
}

fn uart_loop(ch: &Chip, ohms: f64, farads: f64) -> CircuitSim {
    let (mut b, _) = base(ch);
    let (t, rx) = (b.net("TX_NET"), b.net("RX_NET"));
    b.add(r("R_SER", t, rx, ohms));
    if farads > 0.0 {
        b.add(cap("C_RX", rx, farads));
    }
    b.pic_pin("RC6", t).unwrap().pic_pin("RC7", rx).unwrap().program(words(&uart_loopback_program()));
    let mut c = b.build().unwrap();
    c.run_until(5 * MS);
    c
}

#[test]
fn a_uart_loopback_through_an_rc_that_flattens_the_bits_never_receives_the_character() {
    let ch = chip();
    let ok = uart_loop(&ch, 100.0, 0.0);
    assert_eq!(ok.sys.bus.peek(0x21), 1, "recibido");
    assert_eq!(ok.sys.bus.peek(0x20), 0x55);
    assert!(ok.diagnostics.is_empty(), "{:?}", ok.diagnostics);
    // 10 kΩ · 100 nF = 1 ms: la línea no llega a VIH (4 V) ni a VIL (1 V) con bits de 104 µs
    let flat = uart_loop(&ch, 10_000.0, 100e-9);
    assert_eq!(flat.sys.bus.peek(0x21), 0, "nada llega");
    // 4,7 kΩ · 4,7 nF = 22 µs: los flancos se retrasan y el nivel que ve el receptor ya no coincide con los bits: llega un carácter equivocado sin error de trama
    let skewed = uart_loop(&ch, 4700.0, 4.7e-9);
    assert_eq!(skewed.sys.bus.peek(0x21), 1);
    assert_ne!(skewed.sys.bus.peek(0x20), 0x55, "el byte llega corrupto");
    assert_eq!(skewed.sys.bus.peek(0x22) & 0x06, 0, "y sin FERR ni OERR: el firmware no se entera");
    // 1 kΩ · 1 nF = 1 µs: no se nota
    let fine = uart_loop(&ch, 1000.0, 1e-9);
    assert_eq!(fine.sys.bus.peek(0x20), 0x55);
}

/// PWM de 250 Hz al 25 % en CCP1 (RC2) y Timer1 contando flancos de subida de T1CKI (RC0): TMR1L en 0x0E.
fn pwm_to_t1cki() -> Vec<u16> {
    vec![
        0x1683, 0x30F9, 0x0092, // BSF RP0; MOVLW 249; MOVWF PR2
        0x1107, 0x1283, // BCF TRISC,2; BCF RP0
        0x303E, 0x0095, // MOVLW 62 (25 %); MOVWF CCPR1L
        0x300C, 0x0097, // MOVLW 0x0C; MOVWF CCP1CON
        0x3006, 0x0092, // MOVLW 0x06 (TMR2ON, 1:16); MOVWF T2CON
        0x3003, 0x0090, // MOVLW 0x03 (TMR1ON, reloj externo); MOVWF T1CON
        0x280E,         // GOTO 14
    ]
}

fn pwm_through(ch: &Chip, ohms: f64, farads: f64) -> CircuitSim {
    let (mut b, _) = base(ch);
    let (p, q) = (b.net("PWM"), b.net("T1CKI_NET"));
    b.add(r("R_F", p, q, ohms));
    if farads > 0.0 {
        b.add(cap("C_F", q, farads));
    }
    b.pic_pin("RC2", p).unwrap().pic_pin("RC0", q).unwrap().program(words(&pwm_to_t1cki()));
    let mut c = b.build().unwrap();
    c.run_until(41 * MS);
    c
}

/// La fracción de un periodo de PWM (4 ms, entre 20 y 24 ms) que el pin T1CKI ve en alto.
fn high_fraction(c: &CircuitSim) -> f64 {
    let t = |us: u64| pyxpic_sim::time::SimTime::ZERO.plus_ps(us * US);
    let n = (20_000..24_000).step_by(10).filter(|&u| c.sys.lines.pin_ext_at('C', 0, t(u)) == Some(true)).count();
    n as f64 / 400.0
}

#[test]
fn a_capacitive_load_on_the_pwm_output_changes_the_effective_duty_and_can_hide_the_pulses_from_a_timer() {
    let ch = chip();
    let direct = pwm_through(&ch, 100.0, 0.0);
    assert!((9..=10).contains(&direct.sys.bus.peek(0x0E)), "10 periodos en 41 ms: {}", direct.sys.bus.peek(0x0E));
    assert!((high_fraction(&direct) - 0.25).abs() < 0.02, "{}", high_fraction(&direct));
    assert!(direct.diagnostics.is_empty(), "{:?}", direct.diagnostics);
    // 10 kΩ · 56 nF = 0,56 ms: el pulso de 1 ms apenas llega a 4,2 V (VIH del Schmitt = 4 V) y el pin lo ve más estrecho que lo programado
    let rc = pwm_through(&ch, 10_000.0, 56e-9);
    let f = high_fraction(&rc);
    assert!((0.15..0.24).contains(&f), "ciclo efectivo {f} contra 0,25 programado");
    // 10 kΩ · 1 µF = 10 ms: la tensión se queda en torno a 2,5 V y nunca cruza VIH: Timer1 no cuenta nada
    let flat = pwm_through(&ch, 10_000.0, 1e-6);
    assert_eq!(flat.sys.bus.peek(0x0E), 0);
    assert_eq!(high_fraction(&flat), 0.0);
}

/// MSSP maestro SPI a Fosc/4 (SSPEN) enviando 0xAA una y otra vez por SDO (RC5) con SCK (RC3) de salida.
fn spi_program() -> Vec<u16> {
    vec![
        0x1683, 0x1187, 0x1287, 0x1283, // BSF RP0; BCF TRISC,3; BCF TRISC,5; BCF RP0
        0x3020, 0x0094, // MOVLW 0x20; MOVWF SSPCON
        0x30AA, 0x0093, // (6) MOVLW 0xAA; MOVWF SSPBUF
        0x1D8C, 0x2808, // (8) BTFSS PIR1,SSPIF; GOTO 8
        0x118C, 0x2806, // BCF PIR1,SSPIF; GOTO 6
    ]
}

fn spi_with(ch: &Chip, other_ohms: Option<f64>) -> CircuitSim {
    let (mut b, _) = base(ch);
    let (sdo, sck) = (b.net("MISO_NET"), b.net("SCK_NET"));
    match other_ohms {
        // otro esclavo seleccionado que mantiene la línea a 0 V a través de la resistencia de su salida
        Some(o) => b.add(Part::Supply { name: "SLAVE2".into(), net: sdo, volts: 0.0, ohms: o, ramp: None }),
        None => b.add(r("R_PD", sdo, GND, 100_000.0)),
    };
    b.add(r("R_SCK", sck, GND, 100_000.0));
    b.pic_pin("RC5", sdo).unwrap().pic_pin("RC3", sck).unwrap().program(words(&spi_program()));
    let mut c = b.build().unwrap();
    c.run_until(2 * MS);
    c
}

#[test]
fn two_outputs_fighting_over_a_spi_line_are_a_contention_even_though_the_transfer_completes() {
    let ch = chip();
    let ok = spi_with(&ch, None);
    assert!(ok.diagnostics.is_empty(), "{:?}", ok.diagnostics);
    assert!(ok.sys.lines.spi_sdo_out.len() > 20, "el MSSP transmite");
    let bad = spi_with(&ch, Some(100.0));
    // el programa sigue terminando cada byte (el SPI no lo detecta), pero la red avisa
    assert!(bad.sys.lines.spi_sdo_out.len() > 20);
    let d = bad.diagnostics.iter().find(|d| d.kind == DiagKind::Stress(StressKind::Contention)).expect("contienda");
    assert_eq!(d.component, "red MISO_NET");
    assert!(!kinds(&bad).contains(&DiagKind::ReversePower), "no es un módulo apagado: {:?}", bad.diagnostics);
    // con el nivel alto el pin entrega unos 15 mA (por debajo de los 25 mA del máximo) pero la línea no llega a nivel alto
    assert!(!kinds(&bad).contains(&DiagKind::Stress(StressKind::PinSource)));
}

/// Lee AN0 con `n` pasadas del bucle de espera (3 µs cada una) entre encender el ADC y GO: el resultado (ADRESH) queda en 0x20.
fn adc_program(n: u16) -> Vec<u16> {
    vec![
        0x1683, 0x1703, 0x3001, 0x0088, 0x1303, 0x019F, 0x1283, // ANSEL = 1; ADCON1 = 0
        0x3041, 0x009F, // ADCON0 = Fosc/8, canal 0, ADON
        0x3000 | n, 0x00B0, 0x0BB0, 0x280B, // espera
        0x149F, 0x189F, 0x280E, // GO; BTFSC GO; GOTO
        0x081E, 0x00A0, 0x2812, // MOVF ADRESH,W; MOVWF 0x20; GOTO fin
    ]
}

fn adc_with(ch: &Chip, source_ohms: f64, n: u16) -> u8 {
    let (mut b, vdd) = base(ch);
    let (src, an) = (b.net("SRC"), b.net("AN0_NET"));
    b.add(Part::Supply { name: "VS".into(), net: src, volts: 4.0, ohms: 0.5, ramp: None }).add(r("R_SRC", src, an, source_ohms));
    let _ = vdd;
    b.pic_pin("RA0", an).unwrap().program(words(&adc_program(n)));
    let mut c = b.build().unwrap();
    c.run_until(3 * MS);
    c.sys.bus.peek(0x20)
}

#[test]
fn a_high_impedance_source_gives_a_wrong_adc_reading_unless_the_acquisition_time_is_long_enough() {
    let ch = chip();
    // 4 V sobre 5 V a 8 bits: 204
    let low_z = adc_with(&ch, 1_000.0, 1);
    assert!((200..=208).contains(&low_z), "{low_z}");
    // 1 MΩ con 5 µs de adquisición: el condensador de muestreo (unos 10 µs de constante con esa fuente) se queda en un 40 %
    let high_z_short = adc_with(&ch, 1_000_000.0, 1);
    assert!(high_z_short < 150, "{high_z_short}");
    // la misma fuente con 750 µs de espera da el valor bueno
    let high_z_long = adc_with(&ch, 1_000_000.0, 250);
    assert!((200..=208).contains(&high_z_long), "{high_z_long}");
}

/// RB0/INT (flanco de subida) contado por sondeo de INTF: cada flanco que cruza el Schmitt suma uno en 0x20.
fn int_counter() -> Vec<u16> {
    vec![0x1683, 0x1703, 0x0189, 0x1303, 0x1283, 0x1C8B, 0x2805, 0x108B, 0x0AA0, 0x2805]
}

fn bounce_test(ch: &Chip, farads: f64, bouncing: bool) -> u8 {
    let (mut b, vdd) = base(ch);
    let sw = b.net("SW_NET");
    b.add(r("R_UP", sw, vdd, 10_000.0)).add(Part::Button { name: "SW1".into(), a: sw, b: GND, on_ohms: 0.1 });
    if farads > 0.0 {
        b.add(cap("C_DEB", sw, farads));
    }
    b.pic_pin("RB0", sw).unwrap().program(words(&int_counter()));
    let mut c = b.build().unwrap();
    c.press("SW1", true);
    c.run_until(5 * MS);
    let base_count = c.sys.bus.peek(0x20);
    if bouncing {
        c.press_bouncing("SW1", false, 7, 300);
    } else {
        c.press("SW1", false);
    }
    c.run_until(15 * MS);
    c.sys.bus.peek(0x20) - base_count
}

#[test]
fn a_bouncing_contact_triggers_int_several_times_unless_the_rc_filters_it() {
    let ch = chip();
    assert_eq!(bounce_test(&ch, 0.0, false), 1, "un flanco limpio, una interrupción");
    let n = bounce_test(&ch, 0.0, true);
    assert!(n >= 2, "el rebote cuenta {n} flancos de subida");
    // 10 kΩ · 100 nF = 1 ms: los rebotes de 300 µs no llegan a bajar de VIL ni a subir a VIH más de una vez
    assert_eq!(bounce_test(&ch, 100e-9, true), 1, "con el filtro RC solo llega un flanco");
}

#[test]
fn the_bounce_schedule_is_reproducible_with_the_seed() {
    let ch = chip();
    assert_eq!(bounce_test(&ch, 0.0, true), bounce_test(&ch, 0.0, true));
}

// ---------------------------------------------------------------------------------------------------- UART: niveles y sobrecargas

#[test]
fn a_3v3_uart_output_on_a_5v_chip_input_is_an_undefined_level_and_nothing_arrives() {
    let ch = chip();
    let (mut b, _) = base(&ch);
    let rx = b.net("RX_NET");
    let rail = b.net("RAIL33");
    b.add(Part::Supply { name: "V33".into(), net: rail, volts: 3.3, ohms: 0.5, ramp: None }).add(r("R_SER", rail, rx, 100.0));
    let tx_free = b.net("TX_FREE");
    b.pic_pin("RC7", rx).unwrap().pic_pin("RC6", tx_free).unwrap().program(words(&uart_loopback_program()));
    let mut c = b.build().unwrap();
    c.run_until(5 * MS);
    assert_eq!(c.sys.bus.peek(0x21), 0, "un 3,3 V en reposo no es un nivel alto para un Schmitt de 5 V (VIH = 4 V)");
    let d = c.diagnostics.iter().find(|d| d.kind == DiagKind::IndeterminateInput).expect("nivel indeterminado");
    assert_eq!(d.component, "PIC RC7");
}

#[test]
fn a_correct_5v_line_never_reports_an_undefined_level() {
    let ch = chip();
    let c = uart_loop(&ch, 100.0, 0.0);
    assert!(!kinds(&c).contains(&DiagKind::IndeterminateInput), "{:?}", c.diagnostics);
}

#[test]
fn two_transmitters_wired_together_are_a_contention_and_overload_the_pin_even_if_the_other_side_still_hears_something() {
    let ch = chip();
    let (mut b, vdd) = base(&ch);
    let line = b.net("LINE");
    // otro transmisor que mantiene la línea en reposo (alto) con 100 Ω: durante el bit de inicio el chip la tira a masa
    b.add(r("R_OTHER", vdd, line, 100.0));
    b.pic_pin("RC6", line).unwrap().program(words(&uart_loopback_program()));
    let mut c = b.build().unwrap();
    c.run_until(5 * MS);
    let k = kinds(&c);
    assert!(k.contains(&DiagKind::Stress(StressKind::PinSink)), "{:?}", c.diagnostics);
    assert!(c.net_volts("LINE").unwrap() < 5.0);
}

#[test]
fn a_12v_rs232_style_line_on_rx_forces_current_through_the_clamp_diode_whatever_the_firmware_does() {
    let ch = chip();
    let (mut b, _) = base(&ch);
    let rx = b.net("RX_NET");
    let hi = b.net("RS232");
    b.add(Part::Supply { name: "V12".into(), net: hi, volts: 12.0, ohms: 0.5, ramp: None }).add(r("R_SER", hi, rx, 330.0));
    b.pic_pin("RC7", rx).unwrap().program(words(&uart_loopback_program()));
    let mut c = b.build().unwrap();
    c.run_until(2 * MS);
    let k = kinds(&c);
    assert!(k.contains(&DiagKind::Stress(StressKind::Clamp)) || k.contains(&DiagKind::Stress(StressKind::OverVdd)), "{:?}", c.diagnostics);
    // con 10 kΩ en serie (RS-232 con un divisor) la corriente por el diodo baja de los 20 mA: sin aviso
    let (mut b2, _) = base(&ch);
    let (rx2, hi2) = (b2.net("RX_NET"), b2.net("RS232"));
    b2.add(Part::Supply { name: "V12".into(), net: hi2, volts: 12.0, ohms: 0.5, ramp: None }).add(r("R_SER", hi2, rx2, 10_000.0));
    b2.pic_pin("RC7", rx2).unwrap().program(words(&uart_loopback_program()));
    let mut ok = b2.build().unwrap();
    ok.run_until(2 * MS);
    assert!(!kinds(&ok).contains(&DiagKind::Stress(StressKind::Clamp)), "{:?}", ok.diagnostics);
}

#[test]
fn a_powered_off_receiver_fed_by_the_uart_tx_is_powered_backwards() {
    let ch = chip();
    let (mut b, _) = base(&ch);
    let line = b.net("TX_NET");
    b.add(Part::Supply { name: "MODULO".into(), net: line, volts: 0.0, ohms: 1.0e6, ramp: None });
    b.pic_pin("RC6", line).unwrap().program(words(&uart_loopback_program()));
    let mut c = b.build().unwrap();
    c.run_until(2 * MS);
    assert!(kinds(&c).contains(&DiagKind::ReversePower), "{:?}", c.diagnostics);
    assert!(!kinds(&c).contains(&DiagKind::Stress(StressKind::Contention)), "un módulo apagado de 1 MΩ no es un driver: {:?}", c.diagnostics);
}

#[test]
fn an_analog_capable_pin_in_the_undefined_zone_is_not_flagged_but_a_digital_only_pin_is() {
    let ch = chip();
    // 1,5 V entre VIL del TTL (0,8 V) y su VIH (2,05 V)
    let mid = |pin: &str| {
        let (mut b, vdd) = base(&ch);
        let n = b.net("MID");
        b.add(r("R1", vdd, n, 7_000.0)).add(r("R2", n, GND, 3_000.0));
        b.pic_pin(pin, n).unwrap().program(words(&READ_PORTB));
        let mut c = b.build().unwrap();
        c.run_until(500 * US);
        c
    };
    assert!(!kinds(&mid("RB1")).contains(&DiagKind::IndeterminateInput), "RB1 tiene AN10: puede estar a media escala a propósito");
    assert!(kinds(&mid("RD0")).contains(&DiagKind::IndeterminateInput), "RD0 es solo digital");
}

#[test]
fn the_peripheral_input_wave_wins_over_the_port_wave_for_peripherals_and_simultaneous_edges_keep_the_last() {
    use pyxpic_sim::lines::Lines;
    let t = |us: u64| pyxpic_sim::time::SimTime::ZERO.plus_ps(us * US);
    let mut l = Lines::new();
    l.drive_pin('A', 4, t(1), Some(true));
    assert_eq!(l.pin_ext_at('A', 4, t(2)), Some(true), "sin guion de periférico vale el del puerto");
    l.drive_pin_periph('A', 4, t(1), Some(false));
    assert_eq!(l.pin_ext_at('A', 4, t(2)), Some(false), "el periférico ve el nivel con su buffer");
    assert_eq!(l.pin_ext_edge_times('A', 4, t(0), t(5)), vec![t(1)]);
    // dos flancos a la misma hora: gana el último
    l.drive_pin('A', 4, t(3), Some(false));
    l.drive_pin('A', 4, t(3), Some(true));
    l.drive_pin_periph('A', 4, t(3), Some(false));
    l.drive_pin_periph('A', 4, t(3), Some(true));
    assert_eq!(l.pin_ext_at('A', 4, t(3)), Some(true));
    assert_eq!(l.pin_ext_edge_times('A', 4, t(2), t(3)).len(), 1);
}

// ------------------------------------------------------------------------------------------------ cobertura pendiente de M3k

#[test]
fn switching_the_eusart_off_releases_the_tx_pin_and_the_line_falls_to_its_pull_down() {
    let ch = chip();
    let (mut b, _) = base(&ch);
    let line = b.net("TX_NET");
    b.add(r("R_PD", line, GND, 100_000.0));
    // TXSTA = TXEN; RCSTA = SPEN; espera; RCSTA = 0 (SPEN fuera); GOTO aquí
    let p = vec![0x1683, 0x3024, 0x0098, 0x1283, 0x3080, 0x0098, 0x300A, 0x00B0, 0x0BB0, 0x2800 | 8, 0x0198, 0x2800 | 10];
    b.pic_pin("RC6", line).unwrap().program(words(&p));
    let mut c = b.build().unwrap();
    c.run_until(20 * US);
    assert!(c.net_volts("TX_NET").unwrap() > 4.0, "con SPEN y TXEN el transmisor sostiene el reposo en alto: {:?}", c.net_volts("TX_NET"));
    c.run_until(500 * US);
    assert!(c.net_volts("TX_NET").unwrap() < 0.5, "sin SPEN el pin se suelta y la línea cae: {:?}", c.net_volts("TX_NET"));
}

#[test]
fn rcidl_stays_low_while_a_character_is_arriving_over_a_live_circuit() {
    let ch = chip();
    let (mut b, _) = base(&ch);
    let (t, rx) = (b.net("TX_NET"), b.net("RX_NET"));
    b.add(r("R_SER", t, rx, 100.0));
    // como el bucle de recepción, pero tras TXREG espera ~300 µs (a mitad del carácter) y copia BAUDCTL (banco 3, 0x187) en 0x23
    let mut p = vec![
        0x1683, 0x3024, 0x0098, 0x3019, 0x0099, 0x1283, 0x3080, 0x0098, 0x300A, 0x00B0, 0x0BB0, 0x2800 | 10, 0x3090, 0x0098, 0x3055, 0x0099,
        0x3064, 0x00B0, 0x0BB0, 0x2800 | 18, // 100 vueltas ≈ 300 µs
        0x1683, 0x1703, 0x0807, 0x1303, 0x1283, 0x00A3, // BSF RP0; BSF RP1; MOVF 0x07,W (BAUDCTL, 0x187); BCF RP1; BCF RP0; MOVWF 0x23
    ];
    let h = p.len() as u16;
    p.push(0x2800 | h);
    b.pic_pin("RC6", t).unwrap().pic_pin("RC7", rx).unwrap().program(words(&p));
    let mut c = b.build().unwrap();
    c.run_until(2 * MS);
    assert_eq!(c.sys.bus.peek(0x23) & 0x40, 0, "RCIDL (BAUDCTL<6>) = 0 con el carácter a medias: {:x}", c.sys.bus.peek(0x23));
}
