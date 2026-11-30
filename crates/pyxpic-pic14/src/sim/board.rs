//! El comportamiento del chip entero, activable con `Sim::device`: interrupciones que saltan solas, pines con lo que hay fuera
//! (latch, TRIS, nivel externo, pull-ups del PORTB, entradas analogicas), interrupcion por INT y por cambio, relojes externos de
//! Timer0/1, captura y comparacion de CCP, SLEEP y su despertar (tambien por el ADC con reloj FRC), y el perro guardian. Registros del PIC16F887 (DS40001291H).
//!
//! Sin activarlo (`Sim::new`) los puertos son registros planos y las interrupciones solo se fuerzan: asi lo usan las pruebas del
//! compilador.

use super::Sim;
use crate::codegen::builtin_analog_pins;
use crate::hex::Image;
use crate::isa::Inst;

const INTCON: usize = 0x0B;
const PIR1: usize = 0x0C;
const PIR2: usize = 0x0D;
const OPTION: usize = 0x81;
const PIE1: usize = 0x8C;
const PIE2: usize = 0x8D;
const WPUB: usize = 0x95;
const IOCB: usize = 0x96;
const WDTCON: usize = 0x105;
const ANSEL: usize = 0x188;
const ANSELH: usize = 0x189;
const CONFIG1: u32 = 0x2007;
/// LFINTOSC, el reloj del perro guardian.
const LFINTOSC_HZ: f64 = 31_000.0;
/// Valor de WDTCON tras un reinicio: WDTPS = 0100 (1:512), SWDTEN = 0.
const WDTCON_RESET: u8 = 0x08;

/// El estado de lo que rodea al chip.
#[derive(Clone, Debug)]
pub struct Board {
    /// Lo que hay fuera de cada pin (PORTA..PORTE): `None` si nada lo impulsa.
    drive: [[Option<bool>; 8]; 5],
    /// (ciclo, puerto, bit, nivel), ordenados por ciclo.
    stimuli: Vec<(u64, u8, u8, Option<bool>)>,
    /// El PORTB que el programa leyo o escribio por ultima vez (la interrupcion por cambio compara con el).
    portb_seen: u8,
    /// Niveles en el ciclo anterior de RB0, RA4, RC0, RC1 y RC2.
    previous: [bool; 5],
    /// Analogicos: canal ANn de cada (puerto, bit).
    analog: Vec<(usize, u8, u8)>,
    wdt_fused: bool,
    wdt_cycles: u64,
    capture_count: [u8; 2],
    depth: usize,
    /// Ciclo en que aparecio la interrupcion que esta pendiente con GIE puesto.
    irq_since: Option<u64>,
    /// Cosas que el programa hizo mal y que en el chip no avisan (desbordamiento de la pila, reinicio del perro guardian...).
    pub warnings: Vec<String>,
    pub wdt_resets: u32,
}

impl Board {
    pub(super) fn new(img: &Image) -> Board {
        let config1 = img.iter().find(|(a, _)| *a == CONFIG1).map_or(0x3FFF, |(_, w)| w);
        let analog = builtin_analog_pins().into_iter().map(|(n, (port, bit))| (usize::from(port as u8 - b'A'), bit, n)).collect();
        Board {
            drive: [[None; 8]; 5],
            stimuli: Vec::new(),
            portb_seen: 0,
            previous: [false; 5],
            analog,
            wdt_fused: config1 & 0x08 != 0,
            wdt_cycles: 0,
            capture_count: [0; 2],
            depth: 0,
            irq_since: None,
            warnings: Vec::new(),
            wdt_resets: 0,
        }
    }

    fn warn(&mut self, message: String) {
        if self.warnings.len() < 200 {
            self.warnings.push(message);
        }
    }
}

fn index(port: char) -> usize {
    usize::from(port.to_ascii_uppercase() as u8 - b'A').min(4)
}

impl Sim {
    /// Un simulador con el comportamiento completo del chip. La palabra de configuracion de `img` decide el perro guardian.
    pub fn device(img: &Image) -> Sim {
        let mut s = Sim::new(img);
        s.board = Some(Box::new(Board::new(img)));
        s.ram[WDTCON] = WDTCON_RESET;
        s
    }

    pub fn board(&self) -> Option<&Board> {
        self.board.as_deref()
    }

    /// Lo que hay fuera de un pin: `Some(nivel)` lo impulsa (un boton, una señal), `None` lo deja suelto.
    pub fn set_input(&mut self, port: char, bit: u8, level: Option<bool>) {
        if let Some(b) = self.board.as_mut() {
            b.drive[index(port)][usize::from(bit & 7)] = level;
            self.watch_pins();
        }
    }

    /// Como `set_input`, cuando el contador de ciclos llegue a `cycle`.
    pub fn schedule_input(&mut self, cycle: u64, port: char, bit: u8, level: Option<bool>) {
        if let Some(b) = self.board.as_mut() {
            b.stimuli.push((cycle, index(port) as u8, bit & 7, level));
            b.stimuli.sort_by_key(|s| s.0);
        }
    }

    /// El nivel real del pin: lo que saca si es salida; si es entrada, lo que hay fuera, o el pull-up del PORTB, o 0.
    pub fn pin_level(&self, port: char, bit: u8) -> bool {
        self.level(index(port), bit & 7)
    }

    fn level(&self, port: usize, bit: u8) -> bool {
        let tris = self.ram[0x85 + port];
        // RE3 solo puede ser entrada
        if tris >> bit & 1 == 0 && !(port == 4 && bit == 3) {
            return self.ram[0x05 + port] >> bit & 1 != 0;
        }
        match self.board.as_ref().and_then(|b| b.drive[port][usize::from(bit)]) {
            Some(level) => level,
            None => port == 1 && self.ram[OPTION] & 0x80 == 0 && self.ram[WPUB] >> bit & 1 != 0,
        }
    }

    fn is_analog(&self, port: usize, bit: u8) -> bool {
        let Some(b) = self.board.as_ref() else { return false };
        b.analog.iter().any(|&(p, i, n)| p == port && i == bit && if n < 8 { self.ram[ANSEL] >> n & 1 != 0 } else { self.ram[ANSELH] >> (n - 8) & 1 != 0 })
    }

    /// Lo que el programa lee de `PORTx`: el nivel de los pines (los analogicos leen 0).
    pub fn port_value(&self, port: char) -> u8 {
        self.read_port(index(port))
    }

    pub(super) fn read_port(&self, port: usize) -> u8 {
        (0..8u8).filter(|&bit| self.level(port, bit) && !self.is_analog(port, bit)).fold(0, |v, bit| v | 1 << bit)
    }

    /// El programa leyo o escribio PORTB: la interrupcion por cambio compara desde este valor.
    pub(super) fn touched_portb(&mut self) {
        let now = self.read_port(1);
        if let Some(b) = self.board.as_mut() {
            b.portb_seen = now;
        }
    }

    /// La parte del reinicio del chip que no esta en la RAM.
    pub(super) fn reset_board(&mut self) {
        if let Some(b) = self.board.as_mut() {
            (b.depth, b.wdt_cycles, b.portb_seen, b.capture_count) = (0, 0, 0, [0; 2]);
            b.irq_since = None;
            self.ram[WDTCON] = WDTCON_RESET;
        }
    }

    // ---- interrupciones, sueño y perro guardian ---------------------------------------------------

    /// Hay una fuente con su bandera y su habilitacion puestas (sin mirar GIE: es tambien lo que despierta de SLEEP).
    pub fn interrupt_pending(&self) -> bool {
        let ic = self.ram[INTCON];
        let core = (ic & 0x20 != 0 && ic & 0x04 != 0) || (ic & 0x10 != 0 && ic & 0x02 != 0) || (ic & 0x08 != 0 && ic & 0x01 != 0);
        let peripheral = ic & 0x40 != 0 && (self.ram[PIE1] & self.ram[PIR1]) | (self.ram[PIE2] & self.ram[PIR2]) != 0;
        core || peripheral
    }

    /// Anota desde que ciclo hay una interrupcion que atender.
    pub(super) fn note_interrupt(&mut self, now: u64) {
        if self.board.is_none() {
            return;
        }
        let pending = self.ram[INTCON] & 0x80 != 0 && self.interrupt_pending();
        if let Some(b) = self.board.as_mut() {
            b.irq_since = if pending { b.irq_since.or(Some(now)) } else { None };
        }
    }

    /// Las direcciones de retorno de la pila de hardware, la mas reciente primero.
    pub fn call_stack(&self) -> Vec<u16> {
        let depth = self.board.as_ref().map_or(0, |b| b.depth.min(8));
        (1..=depth).map(|k| self.stack[(self.sp + 8 - k) & 7]).collect()
    }

    pub(super) fn pushed(&mut self) {
        if let Some(b) = self.board.as_mut() {
            b.depth += 1;
            if b.depth == 9 {
                b.warn(format!("desbordamiento de la pila de hardware en {:#06X}: la novena llamada pisa la primera", self.pc));
            }
        }
    }

    pub(super) fn popped(&mut self) {
        if let Some(b) = self.board.as_mut() {
            if b.depth == 0 {
                b.warn(format!("retorno sin llamada (pila vacia) en {:#06X}", self.pc));
            } else {
                b.depth -= 1;
            }
        }
    }

    pub(super) fn clear_watchdog(&mut self) {
        if let Some(b) = self.board.as_mut() {
            b.wdt_cycles = 0;
        }
    }

    /// Ciclos de instruccion hasta que el perro guardian vence, o `None` si esta apagado.
    fn watchdog_period(&self) -> Option<u64> {
        let b = self.board.as_ref()?;
        let wdtcon = self.ram[WDTCON];
        if !(b.wdt_fused || wdtcon & 1 != 0) {
            return None;
        }
        let ratio = 32u64 << ((wdtcon >> 1) & 0xF).min(11);
        let post = if self.ram[OPTION] & 0x08 != 0 { 1u64 << (self.ram[OPTION] & 7) } else { 1 };
        Some(((ratio * post) as f64 / LFINTOSC_HZ * f64::from(self.fosc_hz) / 4.0) as u64)
    }

    fn tick_watchdog(&mut self, cycles: u64) {
        let Some(period) = self.watchdog_period() else { return };
        let Some(b) = self.board.as_mut() else { return };
        b.wdt_cycles += cycles;
        if b.wdt_cycles < period {
            return;
        }
        b.wdt_cycles = 0;
        if self.halted {
            // dormido: solo despierta, y TO = 0
            self.ram[super::STATUS] &= !0x10;
            self.halted = false;
        } else {
            b.wdt_resets += 1;
            b.warn(format!("el perro guardian reinicio el programa en {:#06X} (falta CLRWDT)", self.pc));
            self.watchdog_reset();
        }
    }

    /// Un reinicio por el perro guardian: el programa vuelve a empezar, la RAM se conserva y TO queda en 0.
    fn watchdog_reset(&mut self) {
        self.pc = 0;
        self.pclath = 0;
        self.sp = 0;
        self.halted = false;
        self.ram[super::STATUS] = (self.ram[super::STATUS] & 0x07) | 0x08; // RP e IRP en 0, TO = 0, PD = 1
        for tris in 0x85..=0x89 {
            self.ram[tris] = 0xFF;
        }
        self.ram[ANSEL] = 0xFF;
        self.ram[ANSELH] = 0x3F;
        self.ram[OPTION] = 0xFF;
        self.ram[INTCON] &= 0x01;
        self.ram[PIE1] = 0;
        self.ram[PIE2] = 0;
        self.ram[WDTCON] = WDTCON_RESET;
        if let Some(b) = self.board.as_mut() {
            b.depth = 0;
            b.irq_since = None;
        }
    }

    // ---- lo que viene de fuera --------------------------------------------------------------------

    fn apply_stimuli(&mut self) {
        let now = self.cycles;
        let Some(b) = self.board.as_mut() else { return };
        let due = b.stimuli.partition_point(|s| s.0 <= now);
        for (_, port, bit, level) in b.stimuli.drain(..due).collect::<Vec<_>>() {
            b.drive[usize::from(port)][usize::from(bit)] = level;
        }
    }

    /// Flancos y cambios en los pines: INT, interrupcion por cambio, relojes externos y captura.
    fn watch_pins(&mut self) {
        // RB0 (INT), RA4 (T0CKI), RC0 (T1CKI), RC1 (CCP2) y RC2 (CCP1)
        let now = [self.level(1, 0), self.level(0, 4), self.level(2, 0), self.level(2, 1), self.level(2, 2)];
        let portb = self.read_port(1);
        let Some(b) = self.board.as_mut() else { return };
        let previous = std::mem::replace(&mut b.previous, now);
        let seen = b.portb_seen;
        let rose = |i: usize| now[i] && !previous[i];
        let fell = |i: usize| !now[i] && previous[i];
        // solo los pines que son entrada (TRISB) y estan habilitados en IOCB
        if (portb ^ seen) & self.ram[IOCB] & self.ram[0x86] != 0 {
            self.ram[INTCON] |= 0x01; // RBIF
        }
        let option = self.ram[OPTION];
        if (option & 0x40 != 0 && rose(0)) || (option & 0x40 == 0 && fell(0)) {
            self.ram[INTCON] |= 0x02; // INTF
        }
        // Timer0 con reloj externo: T0CS = 1, T0SE elige el flanco
        // (dormido no cuenta)
        if !self.halted && option & 0x20 != 0 && ((option & 0x10 == 0 && rose(1)) || (option & 0x10 != 0 && fell(1))) {
            let divider = if option & 0x08 == 0 { 2u32 << (option & 7) } else { 1 };
            self.t0_pre += 1;
            if self.t0_pre >= divider {
                self.t0_pre = 0;
                self.ram[0x01] = self.ram[0x01].wrapping_add(1);
                if self.ram[0x01] == 0 {
                    self.ram[INTCON] |= 0x04;
                }
            }
        }
        // Timer1 con reloj externo: TMR1ON y TMR1CS
        let t1con = self.ram[0x10];
        // dormido solo cuenta en modo asincrono (T1SYNC = 1)
        if t1con & 0x03 == 0x03 && rose(2) && (!self.halted || t1con & 0x04 != 0) {
            self.t1_pre += 1;
            if self.t1_pre >= 1 << (t1con >> 4 & 3) {
                self.t1_pre = 0;
                let n = (u16::from(self.ram[0x0F]) << 8 | u16::from(self.ram[0x0E])).wrapping_add(1);
                self.ram[0x0E] = n as u8;
                self.ram[0x0F] = (n >> 8) as u8;
                if n == 0 {
                    self.ram[PIR1] |= 0x01;
                }
            }
        }
        // captura: CCPxM = 01xx
        for (k, (con, low, pin, flag, mask)) in [(0x17usize, 0x15usize, 4usize, PIR1, 0x04u8), (0x1D, 0x1B, 3, PIR2, 0x01)].into_iter().enumerate() {
            let mode = self.ram[con] & 0x0F;
            if mode & 0x0C != 0x04 {
                continue;
            }
            let edge = if mode == 0x04 { fell(pin) } else { rose(pin) };
            if !edge {
                continue;
            }
            let every = match mode {
                0x06 => 4,
                0x07 => 16,
                _ => 1,
            };
            let Some(b) = self.board.as_mut() else { return };
            b.capture_count[k] += 1;
            if b.capture_count[k] >= every {
                b.capture_count[k] = 0;
                self.ram[low] = self.ram[0x0E];
                self.ram[low + 1] = self.ram[0x0F];
                self.ram[flag] |= mask;
            }
        }
    }

    /// Comparacion: CCPxM = 10xx, cuando TMR1 llega a CCPRx.
    pub(super) fn compare_match(&mut self) {
        for (con, low, pin, flag, mask) in [(0x17usize, 0x15usize, 2u8, PIR1, 0x04u8), (0x1D, 0x1B, 1, PIR2, 0x01)] {
            let mode = self.ram[con] & 0x0F;
            if mode & 0x0C != 0x08 || self.ram[0x0E] != self.ram[low] || self.ram[0x0F] != self.ram[low + 1] {
                continue;
            }
            self.ram[flag] |= mask;
            match mode {
                0x08 => self.ram[0x07] |= 1 << pin,
                0x09 => self.ram[0x07] &= !(1 << pin),
                0x0B => {
                    // evento especial: reinicia Timer1 (y CCP2 pone en marcha el ADC si esta encendido)
                    self.ram[0x0E] = 0;
                    self.ram[0x0F] = 0;
                    if con == 0x1D && self.ram[0x1F] & 1 != 0 {
                        self.ram[0x1F] |= 2;
                    }
                }
                _ => {}
            }
        }
    }

    // ---- la ejecucion -----------------------------------------------------------------------------

    /// Un paso con el chip entero: la instruccion (o un ciclo de sueño), lo que pasa fuera, el perro guardian y la interrupcion.
    pub(super) fn device_step(&mut self) -> bool {
        if self.halted {
            // dormido: no corre el reloj de instrucciones; si la escritura de EEPROM, los comparadores, los pines y el perro guardian
            self.cycles += 1;
            let now = self.cycles;
            self.tick_eeprom(now);
            self.tick_comparators();
            // el ADC con su reloj propio (FRC, ADCS = 11) convierte tambien dormido
            if self.ram[0x1F] >> 6 == 3 {
                self.tick_adc(now);
            }
            self.apply_stimuli();
            self.watch_pins();
            self.tick_watchdog(1);
            self.note_interrupt(now);
            if self.interrupt_pending() {
                self.halted = false;
            }
            return true;
        }
        let before = self.cycles;
        let was_sleep = Inst::decode(self.flash[self.pc as usize & 0x1FFF]) == Some(Inst::Sleep);
        let resets = self.board.as_ref().map_or(0, |b| b.wdt_resets);
        self.execute();
        self.apply_stimuli();
        self.watch_pins();
        self.tick_watchdog(self.cycles - before);
        if was_sleep && self.halted {
            self.clear_watchdog();
            return true;
        }
        self.note_interrupt(self.cycles);
        // como en el simulador de MPLAB: se salta al terminar la primera instruccion que acaba despues del ciclo en que
        // aparecio la bandera, y se llega al vector 3 ciclos despues de ella, sea la instruccion de 1 o de 2 ciclos (14.4 del
        // datasheet). Un reinicio del perro guardian no deja nada pendiente.
        let since = self.board.as_ref().filter(|b| b.wdt_resets == resets).and_then(|b| b.irq_since);
        if let Some(since) = since.filter(|&since| since < self.cycles) {
            let start = self.cycles;
            self.interrupt();
            self.cycles = (since + 3).max(start + 1);
            for now in start + 1..=self.cycles {
                self.tick_timers(now);
            }
        }
        true
    }
}
