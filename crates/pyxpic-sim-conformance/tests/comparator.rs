//! Los comparadores y CVREF del motor nuevo (convertidor ideal) contra el simulador viejo: las salidas con entradas aleatorias y el punto de disparo de cada uno de los 32 escalones de CVREF.
//! Diferencias deliberadas, del datasheet (no se comparan, están en `pyxpic-sim/tests/comparator.rs`): la bandera `CxIF` por el flanco del desajuste, el tiempo de respuesta, el asentamiento
//! de la polarización al encender y la referencia fija siempre activa mientras el HFINTOSC corre.

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_pic14::hex::Image;
use pyxpic_pic14::sim::Sim;
use pyxpic_sim::{ErrorProfile, Fill, System};

const NOP: u16 = 0;

fn program() -> Vec<u16> {
    let mut p = vec![NOP; 3000];
    let end = p.len();
    p.push(0x2800 | (end & 0x7FF) as u16);
    p
}

fn old() -> Sim {
    let mut img = Image::new();
    img.extend(0, &program()).unwrap();
    Sim::new(&img)
}

fn new_sys() -> System {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap();
    let sim = SimRegisters::load(&dir).unwrap();
    let e = ElectricalSpec::load(&dir).unwrap();
    let mut sys = System::new_with(&pack, &sim, Some(&e), Fill::Zero).unwrap();
    sys.realistic_startup = false;
    sys.analog.adc_errors = ErrorProfile::Ideal;
    sys.load_words(program().iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x20E4)]));
    sys
}

struct SplitMix(u64);
impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// Las entradas del 887 (tabla 1-2): CxIN+ en AN3 (C1) y AN2 (C2); C12IN0-..3- en AN0, AN1, AN9 y AN10.
const POS: [usize; 2] = [3, 2];
const NEG: [usize; 4] = [0, 1, 9, 10];

/// Cuentas de 10 bits (0..1023 = VSS..VDD, como las del viejo) a voltios de un VDD de 5 V.
fn volts(counts: u16) -> f64 {
    f64::from(counts) * 5.0 / 1023.0
}

#[test]
fn outputs_match_the_old_simulator_for_random_inputs_channels_and_polarity() {
    let mut rng = SplitMix(7);
    let (mut o, mut n) = (old(), new_sys());
    // C1: ON, canal y polaridad al azar; C2 igual. Se escribe CMxCON0 en los dos
    let mut compared = 0;
    for round in 0..120 {
        let c1 = 0x80 | ((rng.next() & 3) as u8) | if rng.next() & 1 == 0 { 0x10 } else { 0 };
        let c2 = 0x80 | ((rng.next() & 3) as u8) | if rng.next() & 1 == 0 { 0x10 } else { 0 };
        o.write(0x107, c1);
        o.write(0x108, c2);
        n.bus.poke(0x107, c1);
        n.bus.poke(0x108, c2);
        // entradas al azar, separadas por más de una cuenta para que el redondeo no decida
        for ch in 0..16usize {
            let v = (rng.next() % 1024) as u16;
            o.adc_inputs[ch] = v;
            n.analog.set_input(ch, volts(v), 0.0);
        }
        // un empate de cuentas entre las dos entradas de un comparador deja la salida en el filo del redondeo: se evita
        for i in 0..2 {
            let ch = usize::from(if i == 0 { c1 } else { c2 } & 3);
            if o.adc_inputs[POS[i]] == o.adc_inputs[NEG[ch]] {
                o.adc_inputs[POS[i]] ^= 1;
                n.analog.set_input(POS[i], volts(o.adc_inputs[POS[i]]), 0.0);
            }
        }
        for _ in 0..40 {
            o.step();
            n.step();
        }
        let (oo, nn) = (o.read(0x107) & 0x40 != 0, n.bus.peek(0x107) & 0x40 != 0);
        let (oo2, nn2) = (o.read(0x108) & 0x40 != 0, n.bus.peek(0x108) & 0x40 != 0);
        assert_eq!((nn, nn2), (oo, oo2), "ronda {round}: CM1CON0 = {c1:#04x}, CM2CON0 = {c2:#04x}");
        compared += 1;
    }
    assert_eq!(compared, 120);
}

#[test]
fn every_cvref_step_trips_at_the_same_point_as_the_old_simulator() {
    // C1 con C1R = 1 y CVREF como referencia (C1RSEL = 1) frente a C12IN0-: la entrada que se barre. El escalón de disparo es el primero donde la salida se apaga
    for vrr in [false, true] {
        for vr in 0u8..16 {
            let vrcon = 0x80 | if vrr { 0x20 } else { 0 } | vr;
            let trip = |sweep: &mut dyn FnMut(u16) -> bool| (0u16..1024).find(|&c| !sweep(c)).unwrap_or(1024);
            let mut o = old();
            o.write(0x097, vrcon);
            o.write(0x109, 0x20 | 0x02); // C1RSEL = 1
            o.write(0x107, 0x80 | 0x04); // C1ON, C1R, canal 0
            let old_trip = trip(&mut |c| {
                o.adc_inputs[0] = c;
                o.step();
                o.step();
                o.read(0x107) & 0x40 != 0
            });
            let mut n = new_sys();
            n.bus.poke(0x097, vrcon);
            n.bus.poke(0x109, 0x20 | 0x02);
            n.bus.poke(0x107, 0x80 | 0x04);
            for _ in 0..60 {
                n.step(); // asienta CVREF y la polarización
            }
            let new_trip = trip(&mut |c| {
                n.analog.set_input(0, volts(c), 0.0);
                for _ in 0..3 {
                    n.step();
                }
                n.bus.peek(0x107) & 0x40 != 0
            });
            assert!(old_trip.abs_diff(new_trip) <= 1, "VRR = {vrr}, VR = {vr}: viejo {old_trip}, nuevo {new_trip}");
        }
    }
}
