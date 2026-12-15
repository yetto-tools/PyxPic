//! Para cada PIC14 de un `.atpack`: un blink que usa todos sus pines analogicos y de comparador compila, y tras el arranque (simulado
//! partiendo de pines analogicos) esos pines quedan digitales. Necesita el `.atpack`: `PYXPIC_TEST_ATPACK` o `~/.mchp_packs`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use pyxpic_device::{DevicePack, Pin};
use pyxpic_pic14::sim::Sim;
use pyxpic_pic14::Image;

/// El PIC16F639 tiene los pines de su receptor analogico, que no son de E/S ni dedicados conocidos.
const UNKNOWN_PINS: &str = "16F639";
/// `CLOCK` no sabe todavia los nombres de `FOSC` de estos PIC.
const CLOCK_NAMES: &str = "16F707 16F720 16F721 16F753 16HV753 16LF707 16LF720 16LF721";

fn atpack() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("PYXPIC_TEST_ATPACK") {
        return Some(p.into());
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    let mut found: Vec<PathBuf> = std::fs::read_dir(Path::new(&home).join(".mchp_packs"))
        .ok()?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().contains("PIC16Fxxx_DFP") && n.to_string_lossy().ends_with(".atpack")))
        .collect();
    found.sort();
    found.pop()
}

fn pyxpic(args: &[&str]) -> (bool, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_pyxpic")).args(args).output().unwrap();
    (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

fn analog(p: &Pin) -> Option<u8> {
    p.functions.iter().find_map(|f| f.strip_prefix("AN").and_then(|n| n.parse().ok()))
}

fn comparator(p: &Pin) -> bool {
    p.functions.iter().any(|f| f.strip_prefix('C').is_some_and(|r| r.trim_start_matches(|c: char| c.is_ascii_digit()).starts_with("IN")))
}

fn name(p: &Pin) -> String {
    let (port, bit) = (p.port.as_deref().unwrap(), p.bit.unwrap());
    if port == "GP" {
        format!("GP{bit}")
    } else {
        format!("R{port}{bit}")
    }
}

fn has_bit(pack: &DevicePack, register: &str, bit_name: &str) -> Option<(usize, u8)> {
    let r = pack.registers.get(register)?;
    let bit = r.bits.iter().position(|b| b.as_deref() == Some(bit_name))?;
    Some((r.addresses[0].0 as usize, 1 << bit))
}

/// Que registros quedan mal para los pines usados; vacio si todos son digitales.
fn still_analog(pack: &DevicePack, sim: &Sim, used: &[&Pin]) -> Vec<String> {
    let mut bad = Vec::new();
    let read = |r: &str| pack.registers.get(r).map(|r| sim.read(r.addresses[0].0 as usize));
    let by_port = ('A'..='E').any(|x| pack.registers.get(&format!("ANSEL{x}")).is_some());
    for p in used {
        let Some(an) = analog(p) else { continue };
        let (port, bit) = (p.port.as_deref().unwrap(), p.bit.unwrap());
        let clear = |register: &str, bit_name: &str| match has_bit(pack, register, bit_name) {
            Some((addr, mask)) => sim.read(addr) & mask == 0,
            None => false,
        };
        let ok = if by_port {
            // en el PIC16F72x el bit de ANSELx es el del puerto
            clear(&format!("ANSEL{port}"), &format!("ANS{port}{bit}"))
        } else if pack.registers.get("ANSEL0").is_some() {
            clear(if an < 8 { "ANSEL0" } else { "ANSEL1" }, &format!("ANS{an}"))
        } else if pack.registers.get("ANSEL").is_some() {
            clear(if an < 8 { "ANSEL" } else { "ANSELH" }, &format!("ANS{an}"))
        } else if read("ADCON1").is_none() {
            // sin convertidor (PIC16F628A, PIC16F87): los canales son de los comparadores y los apaga CMCON (se comprueba abajo)
            true
        } else {
            // PCFG de ADCON1, segun las hojas de datos: 1111 en los PIC16F7x7 (con VCFG aparte); 011x u 11x en los demas
            let v = read("ADCON1").unwrap_or(0);
            if has_bit(pack, "ADCON1", "VCFG0").is_some() {
                v & 0x0F == 0x0F
            } else if has_bit(pack, "ADCON1", "PCFG3").is_some() {
                v & 0x0E == 0x06
            } else {
                v & 0x06 == 0x06
            }
        };
        if !ok {
            bad.push(format!("{} (AN{an})", name(p)));
        }
    }
    for r in ["CMCON", "CMCON0"] {
        if let Some(v) = read(r) {
            if v & 0x07 != 0x07 {
                bad.push(format!("{r}={v:02X}h"));
            }
        }
    }
    bad
}

/// `None` si todo va bien.
fn check(dir: &Path, pack: &DevicePack) -> Option<String> {
    let device = &pack.device.name;
    let pins: Vec<&Pin> = pack.pins.packages[0].pins.iter().filter(|p| p.port.is_some() && p.bit.is_some() && !p.functions.iter().any(|f| f.starts_with("OSC") || f.starts_with("CLK"))).collect();
    let used: Vec<&Pin> = pins.iter().copied().filter(|p| analog(p).is_some() || comparator(p)).collect();
    let led = pins.iter().copied().find(|p| p.bit == Some(0) && p.port.as_deref().is_some_and(|x| x == "A" || x.starts_with('G')))?;
    let mut imports: BTreeMap<String, ()> = used.iter().map(|p| (name(p), ())).collect();
    imports.insert(name(led), ());
    let inputs: String = used.iter().filter(|p| name(p) != name(led)).map(|p| format!("    {}.input()\n", name(p))).collect();
    let source = |clock: &str| {
        format!(
        "from pyxpic.device import {device}\nfrom pyxpic.periph.gpio import {}\n\nCLOCK: {clock}\nFREQUENCY: 4MHz\n\n\ndef main() -> None:\n    {led}.output()\n{inputs}    while True:\n        {led}.toggle()\n",
        imports.keys().cloned().collect::<Vec<_>>().join(", "),
        led = name(led),
    )
    };
    let (py, hex) = (dir.join(format!("{device}.py")), dir.join(format!("{device}.hex")));
    let build = |clock: &str| {
        std::fs::write(&py, source(clock)).unwrap();
        pyxpic(&["build", py.to_str().unwrap(), "-o", hex.to_str().unwrap(), "--devices-dir", dir.to_str().unwrap()])
    };
    let (mut ok, mut text) = build("Crystal");
    if !ok {
        // sin oscilador de cristal (PIC16F753): el interno
        (ok, text) = build("Internal");
    }
    if !ok {
        return Some(format!("no compila: {}", text.lines().find(|l| l.contains("error")).unwrap_or(&text)));
    }
    let mut image = Image::from_intel_hex(&std::fs::read_to_string(&hex).unwrap()).unwrap();
    // la calibracion de fabrica (`RETLW`) esta en el chip, no en el .hex
    if let Some(c) = pack.oscillator.as_ref().and_then(|o| o.internal.as_ref()).and_then(|i| i.calibration.as_ref()) {
        if c.how == "retlw" {
            image.set(c.word.0, 0x3400).unwrap();
        }
    }
    let mut sim = Sim::new(&image);
    sim.core_only = true;
    sim.common_ram = pack.memory.data.has_common();
    for r in ["ANSEL", "ANSELH", "ANSEL0", "ANSEL1", "ANSELA", "ANSELB", "ANSELC", "ANSELD", "ANSELE"] {
        if let Some(r) = pack.registers.get(r) {
            sim.write(r.addresses[0].0 as usize, 0xFF);
        }
    }
    for r in ["ADCON1", "CMCON", "CMCON0"] {
        if let Some(reg) = pack.registers.get(r) {
            sim.write(reg.addresses[0].0 as usize, if reg.por.ends_with("111") && r != "ADCON1" { 0x07 } else { 0 });
        }
    }
    sim.run_until(2_000, |_| false);
    let bad = still_analog(pack, &sim, &used);
    (!bad.is_empty()).then(|| format!("siguen analogicos: {}", bad.join(", ")))
}

#[test]
fn every_pic14_of_the_atpack_leaves_the_used_pins_digital() {
    let Some(atpack) = atpack() else {
        eprintln!("AVISO: no hay PIC16Fxxx_DFP .atpack (PYXPIC_TEST_ATPACK o ~/.mchp_packs): NO se comprobo ningun PIC");
        return;
    };
    let dir = std::env::temp_dir().join(format!("pyxpic-digital-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (ok, list) = pyxpic(&["device", "from-dfp", atpack.to_str().unwrap(), "--list"]);
    assert!(ok, "{list}");
    let mut checked = 0;
    let mut failures = Vec::new();
    for pic in list.split_whitespace().filter(|w| w.starts_with("PIC1")) {
        let (ok, text) = pyxpic(&["device", "from-dfp", atpack.to_str().unwrap(), pic, "--out", dir.to_str().unwrap(), "--force"]);
        if !ok {
            assert!(text.contains("gama media"), "{pic}: {text}");
            continue;
        }
        let pack = DevicePack::load(&dir.join(pic.to_ascii_lowercase())).unwrap_or_else(|e| panic!("{pic}: {e:?}"));
        checked += 1;
        match check(&dir, &pack) {
            Some(why) => {
                println!("{pic}: {}", why.lines().next().unwrap_or(""));
                failures.push(format!("{pic}: {why}"));
            }
            None => println!("{pic}: ok{}", if pack.memory.data.has_common() { "" } else { " (sin zona comun)" }),
        }
    }
    println!("{} de {checked} compilan y dejan digitales sus pines (simulado)", checked - failures.len());
    assert!(checked > 100, "solo {checked} PIC14 en {}", atpack.display());
    let mut known: Vec<String> = [UNKNOWN_PINS, CLOCK_NAMES].iter().flat_map(|l| l.split_whitespace()).map(|c| format!("PIC{c}")).collect();
    known.sort();
    let mut failed: Vec<String> = failures.iter().filter_map(|f| f.split(':').next().map(str::to_string)).collect();
    failed.sort();
    // ninguno puede dejar pines analogicos, ni siquiera los conocidos
    assert!(!failures.iter().any(|f| f.contains("siguen analogicos")), "{}", failures.join("\n"));
    assert_eq!(failed, known, "cambio el conjunto de PIC que no compilan:\n{}", failures.join("\n"));
    let _ = std::fs::remove_dir_all(&dir);
}
