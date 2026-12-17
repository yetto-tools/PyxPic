//! Ayudas compartidas de las pruebas del simulador: correr el mismo programa en el motor nuevo y exigir el mismo resultado.
#![allow(dead_code)]

use std::path::PathBuf;

use pyxpic_device::{DevicePack, ElectricalSpec, SimRegisters};
use pyxpic_pic14::hex::Image;
use pyxpic_pic14::sim::Sim;
use pyxpic_sim::adapter::Pic14Adapter;
use pyxpic_sim::{Fill, System};
use pyxpic_simapi::{PinApi, SimApi};

/// Rangos de RAM de propósito general del PIC16F887 (sin la zona común, que se refleja).
const GPR: [(usize, usize); 4] = [(0x20, 0x6F), (0xA0, 0xEF), (0x120, 0x16F), (0x1A0, 0x1EF)];

/// El motor nuevo, cargado con la imagen y vestido con `SimApi`.
pub fn new_engine(img: &Image) -> Pic14Adapter {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887");
    let pack = DevicePack::load(&dir).unwrap();
    let sim = SimRegisters::load(&dir).unwrap();
    let e = ElectricalSpec::load(&dir).unwrap();
    let mut sys = System::new_with(&pack, &sim, Some(&e), Fill::Zero).unwrap();
    sys.load_words(img.iter());
    Pic14Adapter::new(sys)
}

/// `old` terminó (SLEEP) con `img`: el motor nuevo, con el mismo programa, termina en el mismo ciclo y deja la misma RAM de propósito general.
pub fn same_on_new_engine(img: &Image, old: &Sim) {
    same_on_new_engine_with(img, old, None, &[]);
}

/// Como `same_on_new_engine`, pero al llegar `main` (palabra `main_pc`) aplica `inputs` como lo hizo la prueba con el simulador viejo: lo escrito en `PORTx` pasa a ser lo que
/// el exterior pone en los pines (el motor nuevo lee los pines, no el latch) y el resto de registros se escribe tal cual.
pub fn same_on_new_engine_with(img: &Image, old: &Sim, main_pc: Option<u32>, inputs: &[(u16, u8)]) {
    let mut n = new_engine(img);
    if let Some(main) = main_pc {
        for _ in 0..1000 {
            if n.pc() as u32 == main {
                break;
            }
            n.step();
        }
        let now = n.sys.cpu.time;
        for &(addr, v) in inputs {
            if (0x05..=0x09).contains(&addr) {
                for bit in 0..8u8 {
                    n.sys.lines.drive_pin((b'A' + (addr - 5) as u8) as char, bit, now, Some(v >> bit & 1 != 0));
                }
            } else {
                n.write(addr as usize, v);
            }
        }
    }
    let budget = old.cycles + 1000;
    assert!(n.run_until(budget, |s| s.halted()), "el motor nuevo no terminó en {budget} ciclos (el viejo en {})", old.cycles);
    assert_eq!(n.cycles(), old.cycles, "ciclos: nuevo {}, viejo {}", n.cycles(), old.cycles);
    for (a, b) in GPR {
        for i in a..=b {
            assert_eq!(n.read(i), old.read(i), "RAM {i:#05x}: nuevo {:#04x}, viejo {:#04x}", n.read(i), old.read(i));
        }
    }
}

/// Los cambios de lo que el chip impulsa en cada pin de `pins`, sondeados tras cada instrucción: por pin, (ciclo, nivel) con `None` = alta impedancia. Al llegar a `main_pc` aplica `inject`
/// (escrituras de `PORTx` = niveles de pin; otras direcciones se escriben tal cual). Sirve a los dos motores.
fn pin_trace<S: SimApi + PinApi>(mut s: S, pins: &[(char, u8)], cap: u64, main_pc: Option<u32>, inject: &[(u16, u8)], drive: impl Fn(&mut S, u16, u8)) -> Vec<Vec<(u64, Option<bool>)>> {
    let mut last: Vec<Option<bool>> = vec![None; pins.len()];
    let mut out = vec![Vec::new(); pins.len()];
    let mut injected = main_pc.is_none();
    while !s.halted() && s.cycles() < cap {
        if !injected && Some(u32::from(s.pc())) == main_pc {
            for &(a, v) in inject {
                drive(&mut s, a, v);
            }
            injected = true;
        }
        s.step();
        for (i, &(p, b)) in pins.iter().enumerate() {
            let now = PinApi::pin(&s, p, b);
            if now != last[i] {
                out[i].push((s.cycles(), now));
                last[i] = now;
            }
        }
    }
    out
}

/// Los dos motores, con el mismo programa, mueven los pines en los mismos ciclos y a los mismos niveles.
pub fn same_pin_trace(img: &Image, pins: &[(char, u8)], cap: u64, main_pc: Option<u32>, inject: &[(u16, u8)]) {
    let old = pin_trace(Sim::new(img), pins, cap, main_pc, inject, |s, a, v| s.write(a as usize, v));
    let new = pin_trace(new_engine(img), pins, cap, main_pc, inject, |s, a, v| {
        if (0x05..=0x09).contains(&a) {
            let now = s.sys.cpu.time;
            for bit in 0..8u8 {
                s.sys.lines.drive_pin((b'A' + (a - 5) as u8) as char, bit, now, Some(v >> bit & 1 != 0));
            }
        } else {
            s.write(a as usize, v);
        }
    });
    for (i, (o, n)) in old.iter().zip(&new).enumerate() {
        assert_eq!(n, o, "pin {:?}: eventos (ciclo, nivel) del motor nuevo y del viejo", pins[i]);
    }
}
