//! `pyxpic cpp`: el preprocesador de C (etapa 1 de docs/plan-c.md).

use std::path::PathBuf;
use std::process::ExitCode;

use crate::workflow;

pub fn is_c_source(path: &str) -> bool {
    std::path::Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("c") || e.eq_ignore_ascii_case("h"))
}

/// `pyxpic cpp <archivo.c> [-mcpu=16F887] [-I carpeta] [-D NOMBRE[=valor]] [-o salida.i] [--devices-dir dir]`
pub fn cpp_cmd(args: &[String]) -> ExitCode {
    let (mut file, mut device, mut out, mut devices) = (None::<&String>, None::<String>, None::<&String>, None::<&String>);
    let mut options = pyxpic_c::Options::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "-o" {
            out = it.next();
        } else if a == "--devices-dir" {
            devices = it.next();
        } else if let Some(v) = a.strip_prefix("-mcpu=") {
            device = Some(v.to_string());
        } else if let Some(v) = a.strip_prefix("-I") {
            let Some(v) = Some(v.to_string()).filter(|v| !v.is_empty()).or_else(|| it.next().cloned()) else { return crate::usage() };
            options.include_dirs.push(PathBuf::from(v));
        } else if let Some(v) = a.strip_prefix("-D") {
            let Some(v) = Some(v.to_string()).filter(|v| !v.is_empty()).or_else(|| it.next().cloned()) else { return crate::usage() };
            options.defines.push(v);
        } else if file.is_none() && !a.starts_with('-') {
            file = Some(a);
        } else {
            return crate::usage();
        }
    }
    let Some(file) = file else { return crate::usage() };
    let source = match std::fs::read(file) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(e) => {
            eprintln!("no se pudo leer '{file}': {e}");
            return ExitCode::from(2);
        }
    };
    if let Some(chip) = device {
        let name = format!("PIC{}", chip.to_ascii_uppercase().trim_start_matches("PIC"));
        let pack = match workflow::locate_pack(&name, devices.map(String::as_str)) {
            Ok(p) => p,
            Err((message, code)) => {
                eprintln!("{message}");
                return ExitCode::from(code);
            }
        };
        options.device = Some(pack.device.name.clone());
        options.device_headers = pack.c_headers.clone();
        options.eeprom_bytes = pack.memory.eeprom.bytes;
        options.program_words = pack.memory.program.words;
    }
    let result = pyxpic_c::preprocess(&file.replace('\\', "/"), &source, &options);
    for d in &result.diagnostics {
        eprintln!("{d}");
    }
    if result.has_errors() {
        return ExitCode::from(1);
    }
    match out {
        Some(path) => {
            if let Err(e) = std::fs::write(path, result.text()) {
                eprintln!("no se pudo escribir '{path}': {e}");
                return ExitCode::from(2);
            }
        }
        None => print!("{}", result.text()),
    }
    ExitCode::SUCCESS
}
