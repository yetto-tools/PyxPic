//! Referencia externa: MPLAB X SIM mediante `mdb` (el depurador de línea de comandos). Genera el guion, lee la evidencia que `mdb` imprime y la compara con el estado del
//! simulador tras el mismo número de instrucciones. Sin `mdb` el resultado es `UNSUPPORTED`; una evidencia de `mdb` ejecutada en otro equipo se aporta como archivo y se
//! identifica (versión del IDE, DFP, SHA-256 del HEX). Se localiza con `MDB` o en el `PATH`.

use std::path::PathBuf;
use std::process::Command;

#[derive(Clone, Debug, PartialEq)]
pub enum Availability {
    Available(PathBuf),
    Missing(String),
}

pub fn locate() -> Availability {
    locate_exe(&std::env::var("MDB").unwrap_or_else(|_| "mdb".into()))
}

pub fn locate_exe(exe: &str) -> Availability {
    match Command::new(exe).arg("--version").output() {
        Ok(_) => Availability::Available(PathBuf::from(exe)),
        Err(e) => Availability::Missing(format!("no se pudo ejecutar `{exe}`: {e} (MPLAB X no está instalado o `mdb` no está en el PATH; se puede definir MDB)")),
    }
}

/// Una fase del guion: `stimuli` (líneas de `write pin RA0 low`...), `steps` instrucciones y los registros a leer.
#[derive(Clone, Debug)]
pub struct Phase {
    pub label: String,
    pub stimuli: Vec<String>,
    pub steps: u32,
    pub registers: Vec<u16>,
}

pub fn script(device: &str, mhz: u32, hex: &str, phases: &[Phase]) -> String {
    let mut s = format!("device {device}\nhwtool sim\nset oscillator.frequency {mhz}\nprogram {hex}\nreset MCLR\n");
    for p in phases {
        s += &format!("echo === {}\n", p.label);
        for st in &p.stimuli {
            s += &format!("{st}\n");
        }
        s += &format!("stepi {}\n", p.steps);
        for r in &p.registers {
            s += &format!("x /1xb {r:#x}\n");
        }
    }
    s + "quit\n"
}

/// Lo que `mdb` imprimió en cada fase: el nombre y los bytes leídos, en orden.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub label: String,
    pub bytes: Vec<u8>,
}

/// Lee la salida de `mdb`: `/*=== etiqueta*/` abre una fase (las demás anotaciones se ignoran) y cada línea de un solo byte hexadecimal (`3f   `) es una lectura de `x /1xb`.
pub fn parse_evidence(text: &str) -> Result<Vec<Section>, String> {
    let mut out: Vec<Section> = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("/*").and_then(|r| r.strip_suffix("*/")) {
            // `echo === fase` abre una fase; cualquier otro `echo` es una anotación de lo que sigue
            if let Some(label) = rest.strip_prefix("===") {
                out.push(Section { label: label.trim().to_string(), bytes: Vec::new() });
            }
        } else if l.len() == 2 && l.chars().all(|c| c.is_ascii_hexdigit()) {
            let s = out.last_mut().ok_or("una lectura antes de la primera etiqueta")?;
            s.bytes.push(u8::from_str_radix(l, 16).unwrap());
        }
    }
    if out.is_empty() {
        return Err("la evidencia no trae ninguna fase".into());
    }
    Ok(out)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mismatch {
    pub phase: String,
    pub index: usize,
    pub expected: u8,
    pub got: u8,
}

/// La primera diferencia entre lo que dijo `mdb` y lo que dio el simulador (fase por fase, byte por byte).
pub fn first_mismatch(reference: &[Section], got: &[Section]) -> Result<Option<Mismatch>, String> {
    if reference.len() != got.len() || reference.iter().zip(got).any(|(a, b)| a.label != b.label || a.bytes.len() != b.bytes.len()) {
        return Err("la evidencia y el resultado del simulador no tienen las mismas fases y lecturas".into());
    }
    for (a, b) in reference.iter().zip(got) {
        if let Some(i) = a.bytes.iter().zip(&b.bytes).position(|(x, y)| x != y) {
            return Ok(Some(Mismatch { phase: a.label.clone(), index: i, expected: a.bytes[i], got: b.bytes[i] }));
        }
    }
    Ok(None)
}
