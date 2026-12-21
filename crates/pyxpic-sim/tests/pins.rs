//! Los pines de los periféricos y la capa de puertos son lo mismo: el chip los maneja y el exterior los impulsa por `drive_pin`.

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_sim::{Fill, SimTime, System};

fn system(program: &[u16]) -> System {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let sim = SimRegisters::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let e = ElectricalSpec::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut sys = System::new_with(&pack, &sim, Some(&e), Fill::Zero).unwrap_or_else(|e| panic!("{e}"));
    sys.realistic_startup = false;
    // estas pruebas estudian los pines y no el bus eléctrico: piden las resistencias de subida ideales de forma explícita
    sys.lines.i2c.set_ideal_pullups();
    sys.load_words(program.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, ((0x3FFF & !0x7) | 0x4) & !0x8)]));
    sys.bus.poke(0x189, 0);
    sys.bus.poke(0x188, 0);
    sys
}

fn prog(words: &[u16]) -> Vec<u16> {
    let mut p = words.to_vec();
    p.extend([0; 400]);
    let end = p.len() as u16;
    p.push(0x2800 | (end & 0x7FF));
    p
}

fn steps(sys: &mut System, n: usize) {
    for _ in 0..n {
        sys.step();
    }
}

#[test]
fn the_pin_map_comes_from_pins_json() {
    let sys = system(&prog(&[]));
    assert_eq!(sys.lines.pin_of("TX"), Some(('C', 6)));
    assert_eq!(sys.lines.pin_of("RX"), Some(('C', 7)));
    assert_eq!(sys.lines.pin_of("CCP1"), Some(('C', 2)));
    assert_eq!(sys.lines.pin_of("SDI"), Some(('C', 4)));
    assert_eq!(sys.lines.pin_of("NO_EXISTE"), None);
}

#[test]
fn a_waveform_driven_on_the_rx_pin_reaches_the_eusart() {
    // asíncrono a 9600 baudios con BRGH = 1 y SPBRG = 25 a 4 MHz; CREN y SPEN, TXEN con un byte enviado
    let mut sys = system(&prog(&[]));
    sys.bus.poke(0x99, 25); // SPBRG
    sys.bus.poke(0x98, 0x24); // TXSTA = TXEN | BRGH
    sys.bus.poke(0x18, 0x90); // RCSTA = SPEN | CREN
    sys.bus.poke(0x87, 0xFF); // TRISC: RC6/RC7 entradas como pide el datasheet
    let bit_ps = 104_000_000u64; // 9600 baudios
    let t0 = sys.cpu.time.0 + 50_000_000;
    // un carácter 0xA5 por RX a través del pin, no de la cola de la UART
    let frame = pyxpic_sim::lines::Lines::frame(SimTime(t0), bit_ps as f64, 0xA5, None, true);
    for (t, l) in frame {
        sys.lines.drive_pin('C', 7, t, Some(l));
    }
    steps(&mut sys, 1400);
    assert_eq!(sys.bus.peek(0x1A), 0xA5, "RCREG recibió el byte por el pin RC7");
}

#[test]
fn the_ccp_output_owns_its_pin_and_the_port_reads_it() {
    // PWM en CCP1 (RC2): TRISC2 = 0, CCP1CON = 1100, PR2 = 9, CCPR1L = 5, T2CON = TMR2ON
    let movlw = |k: u16| 0x3000 | k;
    let movwf = |f: u16| 0x0080 | f;
    let p = vec![0x1683, movlw(9), movwf(0x12), movlw(0xFB), movwf(0x07), 0x1283, movlw(5), movwf(0x15), movlw(0x0C), movwf(0x17), movlw(0x04), movwf(0x12)];
    let mut sys = system(&prog(&p));
    let mut highs = 0;
    let mut lows = 0;
    for _ in 0..200 {
        sys.step();
        if sys.lines.pin_level('C', 2) {
            highs += 1;
        } else {
            lows += 1;
        }
    }
    assert!(highs > 20 && lows > 20, "el pin sigue al PWM: {highs} altos, {lows} bajos");
    assert!(sys.lines.pin_out[2 * 8 + 2].iter().any(|e| e.1 == Some(true)) && sys.lines.pin_out[2 * 8 + 2].iter().any(|e| e.1 == Some(false)));
}

#[test]
fn spi_inputs_can_be_driven_on_the_pins_and_the_master_owns_sck_and_sdo() {
    let mut p = vec![0x30A5, 0x0093];
    p.extend([0; 100]);
    let mut sys = system(&prog(&p));
    sys.bus.poke(0x87, 0xFF & !0x28);
    sys.bus.poke(0x94, 0x40);
    sys.bus.poke(0x14, 0x20); // maestro FOSC/4
                              // SDI = 0 durante todo el intercambio, impulsado por el pin RC4 (no por drive_spi)
    sys.lines.drive_pin('C', 4, SimTime(1), Some(false));
    steps(&mut sys, 30);
    assert_eq!(sys.bus.peek(0x13), 0x00, "SDI leído del pin RC4");
    assert!(sys.lines.pin_out[2 * 8 + 3].len() >= 2, "SCK sale por RC3 como salida del puerto");
    assert!(sys.lines.pin_out[2 * 8 + 5].iter().any(|e| e.1.is_some()), "SDO sale por RC5");
}

#[test]
fn the_eusart_transmitter_owns_tx_and_its_frame_shows_up_on_the_pin() {
    let movlw = |k: u16| 0x3000 | k;
    let movwf = |f: u16| 0x0080 | f;
    // SPBRG = 25 y TXSTA = TXEN | BRGH (banco 1), RCSTA = SPEN y TXREG = 0x55 (banco 0)
    let p = vec![0x1683, movlw(25), movwf(0x19), movlw(0x24), movwf(0x18), 0x1283, movlw(0x80), movwf(0x18), movlw(0x55), movwf(0x19)];
    let mut sys = system(&prog(&p));
    steps(&mut sys, 8);
    assert!(sys.lines.pin_level('C', 6), "con SPEN y TXEN el transmisor sostiene TX en reposo (1) aunque TRISC6 sea entrada");
    steps(&mut sys, 1392);
    let edges = &sys.lines.pin_out[2 * 8 + 6];
    // el transmisor publica el reposo en alto al encenderse (para que un circuito vea 5 V en la línea) y luego 0x55 LSb primero con inicio y parada: 0 1 0 1 0 1 0 1 0 1
    assert_eq!(edges.iter().map(|e| e.1).collect::<Vec<_>>(), [true, false, true, false, true, false, true, false, true, false, true].map(Some).to_vec(), "{edges:?}");
    assert!(edges[0].0 < edges[1].0, "el reposo precede al bit de inicio");
}

// ------------------------------------------------------------------------------------------------ SDA y SCL del I2C
const SDA_IDX: usize = 2 * 8 + 4;
const SCL_IDX: usize = 2 * 8 + 3;

fn i2c_program(body: &[u16]) -> Vec<u16> {
    prog(body)
}

#[test]
fn in_i2c_mode_sda_and_scl_are_open_drain_pins_whose_level_is_the_wire() {
    let mut sys = system(&i2c_program(&[]));
    sys.bus.poke(0x87, 0xFF);
    sys.bus.poke(0x93, 0x42);
    sys.bus.poke(0x14, 0x20 | 0x06); // esclavo I2C de 7 bits
    steps(&mut sys, 3);
    // sin nadie tirando, el cable está alto (pull-up externo) y el puerto lo lee
    assert!(sys.lines.pin_level('C', 4) && sys.lines.pin_level('C', 3));
    // el exterior tira de SDA con drive_pin (colector abierto: Some(false) tira, Some(true) suelta)
    let t = sys.cpu.time.0 + 1_000_000;
    sys.lines.drive_pin('C', 4, SimTime(t), Some(false));
    steps(&mut sys, 4);
    assert!(!sys.lines.pin_level('C', 4), "el nivel de SDA en el puerto es el del cable");
    let t = sys.cpu.time.0 + 1_000_000;
    sys.lines.drive_pin('C', 4, SimTime(t), Some(true));
    steps(&mut sys, 4);
    assert!(sys.lines.pin_level('C', 4), "soltar el cable lo devuelve al pull-up");
}

#[test]
fn the_slave_acks_a_start_and_address_driven_through_the_pins_and_the_port_sees_its_pull() {
    let mut sys = system(&i2c_program(&[]));
    sys.bus.poke(0x87, 0xFF);
    sys.bus.poke(0x93, 0x42);
    sys.bus.poke(0x14, 0x20 | 0x06);
    steps(&mut sys, 2);
    // un maestro externo sobre los pines: Start y la dirección 0x42 con R/W = 0 (reloj de 40 µs por bit)
    let (mut t, p) = (sys.cpu.time.0 + 30_000_000, 40_000_000u64);
    sys.lines.drive_pin('C', 4, SimTime(t), Some(false)); // Start: SDA baja con SCL alta
    t += p / 2;
    sys.lines.drive_pin('C', 3, SimTime(t), Some(false)); // SCL baja
    t += p / 2;
    for i in 0..8u64 {
        let bit = 0x42u8 >> (7 - i) & 1 != 0;
        sys.lines.drive_pin('C', 4, SimTime(t), Some(bit));
        sys.lines.drive_pin('C', 3, SimTime(t + p / 4), Some(true));
        sys.lines.drive_pin('C', 3, SimTime(t + 3 * p / 4), Some(false));
        t += p;
    }
    // noveno pulso: el maestro suelta SDA; el esclavo la tira
    sys.lines.drive_pin('C', 4, SimTime(t), Some(true));
    let ack_mid = SimTime(t + p / 2);
    sys.lines.drive_pin('C', 3, SimTime(t + p / 4), Some(true));
    sys.lines.drive_pin('C', 3, SimTime(t + 3 * p / 4), Some(false));
    steps(&mut sys, 800);
    // el esclavo tira de SDA: en el historial del pin hay un Some(false) del chip durante el ACK y el nivel del cable fue bajo
    let pulls: Vec<_> = sys.lines.pin_out[SDA_IDX].iter().filter(|e| e.1 == Some(false)).collect();
    assert!(!pulls.is_empty(), "el chip tira de SDA para el ACK: {:?}", sys.lines.pin_out[SDA_IDX]);
    assert!(!sys.lines.i2c.sda_at(ack_mid), "el cable está bajo en el medio del noveno pulso");
    assert_eq!(sys.lines.out_level("SDA", ack_mid), Some(false), "y el historial del pin dice que el chip lo tira en ese instante");
    assert_eq!(sys.bus.peek(0x0C) & 0x08, 0x08, "SSPIF: dirección reconocida");
    let _ = SCL_IDX;
}

#[test]
fn leaving_i2c_mode_gives_the_pins_back_to_the_port() {
    let mut sys = system(&i2c_program(&[]));
    sys.bus.poke(0x87, 0xFF);
    sys.bus.poke(0x93, 0x42);
    sys.bus.poke(0x14, 0x20 | 0x06);
    steps(&mut sys, 3);
    assert!(sys.lines.bus_level[2][4].is_some());
    sys.bus.poke(0x14, 0x00); // SSPEN = 0
    steps(&mut sys, 3);
    assert!(sys.lines.bus_level[2][4].is_none() && sys.lines.bus_level[2][3].is_none());
}
