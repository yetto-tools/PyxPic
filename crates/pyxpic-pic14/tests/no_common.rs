//! PIC sin zona comun (PIC16F873A): 70h-7Fh del banco 1 son otros bytes que los del banco 0. La interrupcion puede llegar con el banco 1
//! activo: `W_TEMP` cae alli y el resto del contexto tiene que guardarse ya en el banco 0.

use std::path::PathBuf;

use pyxpic_device::DevicePack;
use pyxpic_frontend::analyze;
use pyxpic_ir::{lower, verify};
use pyxpic_pic14::codegen::Compiled;
mod common;

use pyxpic_pic14::sim::Sim;
use pyxpic_pic14::{compile, Options};

const STATUS: usize = 0x03;
const INTCON: usize = 0x0B;

fn build() -> Compiled {
    // main cambia de banco sin parar (TRIS esta en el banco 1) y la ISR hace aritmetica
    let src = "from pyxpic.device import PIC16F887\nfrom pyxpic import interrupt\nfrom pyxpic.periph.gpio import RB0\n\nn: u16 = 0\nr: u16 = 0\n\n\n@interrupt\ndef isr() -> None:\n    global n\n    n = n + 257\n\n\ndef main() -> None:\n    global r\n    i: u8 = 0\n    while i < 20:\n        RB0.output()\n        RB0.input()\n        r = r + 1000\n        i = i + 1\n";
    let target = DevicePack::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../devices/pic16f887")).unwrap().target_profile();
    let r = analyze(src, &target);
    let p = r.program.unwrap_or_else(|| panic!("frontend:\n{}", r.diagnostics.render(src, "t.py")));
    let m = lower(&p);
    verify(&m).unwrap_or_else(|e| panic!("IR invalida: {e:?}"));
    // como un PIC16F873A: sin zona comun, y con F0h-FFh fuera de la RAM del compilador
    let options = Options { common: (1, 0), ram: vec![(0x20, 0x6F), (0xA0, 0xEF)], ..Options::default() };
    compile(&m, &options).unwrap_or_else(|e| panic!("codegen: {e}"))
}

fn sim(c: &Compiled) -> Sim {
    let mut s = Sim::new(&c.image);
    s.common_ram = false;
    s
}

#[test]
fn an_interrupt_with_bank_1_selected_restores_the_context() {
    let c = build();
    let read16 = |s: &Sim, name: &str| {
        let a = c.globals.iter().find(|g| g.name == name).unwrap().addr as usize;
        u16::from(s.read(a)) | u16::from(s.read(a + 1)) << 8
    };
    let mut clean = sim(&c);
    clean.run_until(100_000, |s| s.halted);
    assert!(clean.halted, "el programa no termino");
    let want = read16(&clean, "r");
    assert_eq!(want, 20_000);
    let mut in_bank_1 = 0;
    for point in 20..clean.cycles {
        let mut s = sim(&c);
        s.run_until(point, |_| false);
        common::same_forced_interrupts(&c, &s, &[]);
        if s.halted {
            break;
        }
        let status = s.read(STATUS);
        in_bank_1 += u32::from(status & 0x20 != 0);
        let before = (s.pc, s.w, status);
        s.write(INTCON, 0x80);
        s.interrupt();
        // al volver (RETFIE), el programa sigue donde estaba con el mismo W y el mismo STATUS (banco incluido)
        assert!(s.run_until(200_000, |s| s.pc == before.0), "interrupcion en el ciclo {point}: no vuelve");
        assert_eq!((s.w, s.read(STATUS)), (before.1, before.2), "interrupcion en el ciclo {point}: W y STATUS");
        s.run_until(200_000, |s| s.halted);
        common::same_forced_interrupts(&c, &s, &[]);
        assert!(s.halted, "interrupcion en el ciclo {point}: el programa no termino");
        assert_eq!((read16(&s, "r"), read16(&s, "n")), (want, 257), "interrupcion en el ciclo {point} (STATUS = {status:02X}h)");
    }
    assert!(in_bank_1 > 10, "la interrupcion tiene que caer tambien con el banco 1 activo ({in_bank_1} veces)");
}
