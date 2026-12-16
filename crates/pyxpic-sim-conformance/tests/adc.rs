//! El ADC del motor nuevo (con convertidor ideal) contra el del simulador viejo: el mismo resultado, y el mismo ciclo de ADIF salvo donde el datasheet
//! (tabla 17-11, AD134) manda otra cosa: con el reloj RC se suma un TCY antes de que arranque el reloj del ADC, que el viejo no cuenta.

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_pic14::hex::Image;
use pyxpic_pic14::sim::Sim;
use pyxpic_sim::{ErrorProfile, Fill, System};

fn devices() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887")
}

/// BSF RP0 ; MOVLW adcon1 ; MOVWF ADCON1 ; BCF RP0 ; MOVLW adcon0 ; MOVWF ADCON0 ; 20 NOP ; BSF GO ; 130 NOP ; GOTO $
fn program(adcon0: u8, adcon1: u8, channel_nops: usize) -> Vec<u16> {
    let mut p = vec![0x1683, 0x3000 | adcon1 as u16, 0x0080 | 0x1F, 0x1283, 0x3000 | adcon0 as u16, 0x0080 | 0x1F];
    p.extend(std::iter::repeat_n(0u16, channel_nops));
    p.push(0x1400 | 1 << 7 | 0x1F);
    p.extend(std::iter::repeat_n(0u16, 130));
    let end = p.len();
    p.push(0x2800 | end as u16);
    p
}

/// (ciclo en que ADIF se vio, ADRESH, ADRESL) del viejo
fn old_run(words: &[u16], counts: u16) -> (u64, u8, u8) {
    let mut img = Image::new();
    img.extend(0, words).unwrap();
    let mut s = Sim::new(&img);
    s.adc_inputs[0] = counts;
    while s.read(0x0C) & 0x40 == 0 {
        assert!(s.cycles < 5_000, "el viejo no terminó");
        s.step();
    }
    (s.cycles, s.read(0x1E), s.read(0x9E))
}

fn new_run(words: &[u16], counts: u16) -> (u64, u8, u8) {
    let dir = devices();
    let pack = DevicePack::load(&dir).unwrap();
    let sim = SimRegisters::load(&dir).unwrap();
    let electrical = ElectricalSpec::load(&dir).unwrap();
    let mut sys = System::new_with(&pack, &sim, Some(&electrical), Fill::Zero).unwrap();
    sys.load_words(words.iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x3FF4)]));
    sys.analog.adc_errors = ErrorProfile::Ideal;
    // el centro del escalón de `counts` para que el redondeo no decida
    sys.analog.set_input(0, (f64::from(counts) + 0.5) / 1024.0 * 5.0, 0.0);
    while sys.events.iter().all(|e| e.0 != "ADIF") {
        assert!(sys.cpu.cycles < 5_000, "el nuevo no terminó");
        sys.step();
    }
    let adif = sys.events.iter().find(|e| e.0 == "ADIF").unwrap().1;
    (adif, sys.bus.peek(0x1E), sys.bus.peek(0x9E))
}

#[test]
fn results_and_conversion_times_match_the_old_simulator_for_every_adc_clock_and_justification() {
    for adcs in 0u8..=3 {
        for adfm in [0u8, 0x80] {
            for counts in [0u16, 1, 77, 512, 700, 1023] {
                let words = program(adcs << 6 | 0x01, adfm, 20);
                let (old_cycle, old_h, old_l) = old_run(&words, counts);
                let (new_cycle, new_h, new_l) = new_run(&words, counts);
                assert_eq!((new_h, new_l), (old_h, old_l), "ADCS={adcs} ADFM={adfm:#x} {counts}: resultado");
                // la conversión del viejo coincide con TGO + 11 TAD (figura 9-2), salvo con el reloj RC, donde AD134 suma un TCY más
                let expected = if adcs == 3 { old_cycle + 1 } else { old_cycle };
                assert_eq!(new_cycle, expected, "ADCS={adcs}: ciclo de ADIF");
            }
        }
    }
}
