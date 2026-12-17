//! El SPI maestro del motor nuevo contra el simulador viejo: el ciclo en que sube `SSPIF` y el byte recibido con SDI sin conectar.
//! Diferencias deliberadas (en `pyxpic-sim/tests/mssp.rs`): SCK/SDO como formas de onda, `SSPBUF` lee siempre lo recibido, TMR2/2 y el modo esclavo.

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_pic14::hex::Image;
use pyxpic_pic14::sim::Sim;
use pyxpic_sim::{Fill, System};

fn program() -> Vec<u16> {
    let mut p = vec![0x30A5, 0x0093];
    p.extend(vec![0; 400]);
    let end = p.len();
    p.push(0x2800 | end as u16);
    p
}

fn new_sys() -> System {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap();
    let sim = SimRegisters::load(&dir).unwrap();
    let e = ElectricalSpec::load(&dir).unwrap();
    let mut sys = System::new_with(&pack, &sim, Some(&e), Fill::Zero).unwrap();
    sys.realistic_startup = false;
    sys.load_words(program().iter().enumerate().map(|(i, w)| (i as u32, *w)).chain([(0x2007, 0x20E4)]));
    sys
}

#[test]
fn sspif_rises_in_the_same_cycle_as_the_old_simulator_for_each_master_clock() {
    for mode in 0u8..3 {
        let mut img = Image::new();
        img.extend(0, &program()).unwrap();
        let mut o = Sim::new(&img);
        o.write(0x87, 0xFF & !0x28);
        o.write(0x14, 0x20 | mode);
        let mut n = new_sys();
        n.bus.poke(0x87, 0xFF & !0x28);
        n.bus.poke(0x14, 0x20 | mode);
        let (mut co, mut cn) = (None, None);
        for cycle in 1..=300u32 {
            o.step();
            n.step();
            if co.is_none() && o.read(0x0C) & 0x08 != 0 {
                co = Some(cycle);
            }
            if cn.is_none() && n.bus.peek(0x0C) & 0x08 != 0 {
                cn = Some(cycle);
            }
        }
        let (co, cn) = (co.expect("el viejo termina"), cn.expect("el nuevo termina"));
        assert!(co.abs_diff(cn) <= 1, "SSPM {mode}: viejo {co}, nuevo {cn}");
        assert_eq!(n.bus.peek(0x13), o.read(0x13), "SDI sin conectar: ambos reciben 0xFF");
    }
}
