//! `pyxpic build` para el PIC18F2550, contra el `.hex` que XC8 genera del ejemplo en C (`blink.hex`). El pack se genera desde el
//! `.atpack` de Microchip: sin él (CI) estas pruebas no comprueban nada y lo dicen.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use pyxpic_pic18::sim::{sfr, Sim};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// (programa, configuración por dirección) de un Intel HEX.
fn parse(text: &str) -> (Vec<u8>, BTreeMap<u32, u8>) {
    let (mut program, mut config) = (Vec::new(), BTreeMap::new());
    let mut high = 0u32;
    for line in text.split_whitespace() {
        let b: Vec<u8> = (1..line.len()).step_by(2).map(|i| u8::from_str_radix(&line[i..i + 2], 16).unwrap()).collect();
        assert_eq!(b.iter().fold(0u8, |s, &x| s.wrapping_add(x)), 0, "suma de {line}");
        let (address, data) = (high << 16 | u32::from(b[1]) << 8 | u32::from(b[2]), &b[4..4 + b[0] as usize]);
        match b[3] {
            4 => high = u32::from(data[0]) << 8 | u32::from(data[1]),
            0 if high == 0 => {
                let end = address as usize + data.len();
                program.resize(program.len().max(end), 0xFF);
                program[address as usize..end].copy_from_slice(data);
            }
            0 => config.extend((address..).zip(data.iter().copied())),
            _ => {}
        }
    }
    (program, config)
}

/// (programa, configuración, salida estándar) de una compilación.
type Built = (Vec<u8>, BTreeMap<u32, u8>, String);

/// Compila `source`; `None` si no hay `.atpack` del que sacar el pack.
fn build(name: &str, source: &str) -> Option<Result<Built, String>> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("pyxpic-pic18-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(name);
    std::fs::write(&file, source).unwrap();
    let hex = dir.join("out.hex");
    let out = Command::new(env!("CARGO_BIN_EXE_pyxpic")).args(["build".as_ref(), file.as_os_str(), "-o".as_ref(), hex.as_os_str()]).current_dir(root()).output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    let result = if out.status.success() {
        let (program, config) = parse(&std::fs::read_to_string(&hex).unwrap());
        Ok((program, config, text(&out.stdout)))
    } else {
        Err(format!("{}{}", text(&out.stdout), text(&out.stderr)))
    };
    let _ = std::fs::remove_dir_all(dir);
    if result.as_ref().is_err_and(|e| e.contains("falta el Device Pack")) {
        eprintln!("sin .atpack de PIC18: prueba omitida");
        return None;
    }
    Some(result)
}

/// Ciclos entre dos cambios seguidos de RB0, con RA5 siguiéndolo.
fn half_period(program: &[u8]) -> u64 {
    let mut s = Sim::new(program);
    let mut edges = Vec::new();
    let mut last = false;
    while edges.len() < 3 && s.cycles < 20_000_000 {
        s.step();
        let level = s.read(sfr::LATB) & 1 != 0;
        if level != last {
            edges.push(s.cycles);
            last = level;
        }
    }
    assert_eq!(edges.len(), 3, "RB0 no parpadea");
    assert_eq!(s.read(sfr::TRISA) & 0x20, 0);
    assert_eq!(s.read(0xFC1) & 0x0F, 0x0F, "RA5 es AN4: los pines quedan digitales");
    edges[2] - edges[1]
}

#[test]
fn the_examples_match_the_fuses_and_the_timing_of_xc8() {
    let (c_program, c_config) = parse(&std::fs::read_to_string(root().join("crates/pyxpic-pic18/tests/blink.hex")).unwrap());
    let c_half = half_period(&c_program);
    for (dir, name) in [("python/pic18f2550", "main.py"), ("basic/pic18f2550/blink", "main.bas")] {
        let source = std::fs::read_to_string(root().join("examples").join(dir).join(name)).unwrap();
        let Some(result) = build(name, &source) else { return };
        let (program, config, _) = result.unwrap();
        // XC8 escribe FFh en las dos direcciones que no existen y omite las de protección, que PyxPic deja como la memoria borrada
        for (address, value) in c_config.iter().filter(|(a, _)| ![0x300004, 0x300007].contains(*a)) {
            assert_eq!(config.get(address), Some(value), "{name}: configuración en {address:#x}");
        }
        let half = half_period(&program);
        assert!(half.abs_diff(c_half) < 20, "{name}: {half} ciclos y XC8 {c_half}");
    }
}

#[test]
fn the_cpu_clock_follows_the_configuration() {
    let source = |clock: &str, config: &str| format!("{config}from pyxpic.device import PIC18F2550\nfrom pyxpic.system.time import pause\n{clock}def main() -> None:\n    pause(10)\n");
    let crystal = |mhz: u32, mode: &str| format!("CLOCK: Crystal\nFREQUENCY: {mhz}MHz\n{mode}");
    let cases = [
        // sin CLOCK, el oscilador interno tras el reset
        (String::new(), "", 1_000_000),
        ("CLOCK: Internal\nFREQUENCY: 8MHz\n".into(), "", 8_000_000),
        (crystal(24, ""), "", 24_000_000),
        (crystal(20, ""), "#pragma config CPUDIV = OSC2_PLL3\n", 10_000_000),
        (crystal(20, "OSC_MODE: HSPLL\n"), "#pragma config PLLDIV = 5\n", 48_000_000),
        (crystal(8, "OSC_MODE: HSPLL\n"), "#pragma config PLLDIV = 2\n#pragma config CPUDIV = OSC4_PLL6\n", 16_000_000),
    ];
    for (i, (clock, config, cpu)) in cases.into_iter().enumerate() {
        let Some(result) = build("main.py", &source(&clock, config)) else { return };
        let (program, fuses, stdout) = result.unwrap_or_else(|e| panic!("caso {i}: {e}"));
        assert!(stdout.contains(&format!("Reloj CPU:     {cpu} Hz")), "caso {i}:\n{stdout}");
        // sin pedirlo: watchdog y programación en baja tensión apagados
        assert_eq!((fuses[&0x300003] & 1, fuses[&0x300006] & 4), (0, 0), "caso {i}");
        // la espera de 10 ms dura lo que ese reloj pide
        let mut s = Sim::new(&program);
        while s.stopped.is_none() && s.cycles < 1_000_000 {
            s.step();
        }
        assert!(s.cycles.abs_diff(cpu / 400) < 60, "caso {i}: {} ciclos", s.cycles);
    }
    let errors = [(crystal(20, "OSC_MODE: HSPLL\n"), "", "PLLDIV = 5"), (String::new(), "#pragma config XINST = ON\n", "XINST = OFF")];
    for (clock, config, says) in errors {
        let Some(result) = build("main.py", &source(&clock, config)) else { return };
        let e = result.expect_err(says);
        assert!(e.contains(says), "{e}");
    }
}
