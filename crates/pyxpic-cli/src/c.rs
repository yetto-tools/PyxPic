//! Los archivos `.c`: `pyxpic cpp` (preprocesador) y `build`/`check` (docs/plan-c.md).

use std::path::PathBuf;
use std::process::ExitCode;

use pyxpic_device::DevicePack;

use crate::{report, workflow};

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

/// Lo que la linea de comandos dice sobre un `.c`.
#[derive(Default)]
pub struct CArgs {
    pub mcpu: Option<String>,
    pub include_dirs: Vec<PathBuf>,
    pub defines: Vec<String>,
    pub device_dir: Option<String>,
    pub devices_dir: Option<String>,
    pub profile_device: Option<String>,
    pub settings: Vec<(String, String)>,
    pub out_path: Option<String>,
    pub listing: bool,
    pub timing: bool,
    pub optimize: bool,
    pub json: bool,
    pub debug: bool,
}

/// El comentario `// PIC: 16F887` (la convencion de la extension de VS Code).
fn declared_device(source: &str) -> Option<String> {
    source.lines().take(40).find_map(|l| {
        let rest = l.trim().strip_prefix("//").or_else(|| l.trim().strip_prefix("/*"))?.trim().strip_prefix("PIC:")?;
        rest.split_whitespace().next().map(str::to_string)
    })
}

fn normalize(chip: &str) -> String {
    format!("PIC{}", chip.to_ascii_uppercase().trim_start_matches("PIC"))
}

fn options_for(pack: &DevicePack, args: &CArgs) -> pyxpic_c::Options {
    pyxpic_c::Options {
        device: Some(pack.device.name.clone()),
        device_headers: pack.c_headers.clone(),
        eeprom_bytes: pack.memory.eeprom.bytes,
        program_words: pack.memory.program.words,
        include_dirs: args.include_dirs.clone(),
        defines: args.defines.clone(),
        debug: args.debug,
    }
}

/// Los diagnosticos de C con el formato de los demas lenguajes (texto o JSON).
fn diagnostics(file: &str, source: &str, items: &[pyxpic_c::Diagnostic]) -> pyxpic_frontend::Diagnostics {
    let mut out = pyxpic_frontend::Diagnostics::default();
    for d in items {
        let here = d.file == file.replace('\\', "/");
        let offset = if here { source.split_inclusive('\n').take(d.line.saturating_sub(1) as usize).map(str::len).sum() } else { 0 };
        let message = if here { d.message.clone() } else { format!("{}:{}: {}", d.file, d.line, d.message) };
        let span = pyxpic_frontend::Span::new(offset, offset);
        if d.warning {
            out.warning(d.code, span, message);
        } else {
            out.error(d.code, span, message);
        }
    }
    out
}

/// `build`, `check` e `ir` de un `.c`.
pub fn compile(cmd: &str, file: &str, args: CArgs) -> ExitCode {
    let fail = |message: String| {
        eprintln!("{file}: error: {message}");
        ExitCode::from(1)
    };
    if cmd == "memory" {
        return fail("'pyxpic memory' todavia no admite C: build informa la memoria usada".into());
    }
    let source = match std::fs::read(file) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(e) => {
            eprintln!("no se pudo leer '{file}': {e}");
            return ExitCode::from(2);
        }
    };
    let pack = match &args.device_dir {
        Some(dir) => workflow::load_pack_text(dir),
        None => {
            let Some(chip) = args.mcpu.clone().or_else(|| declared_device(&source)).or_else(|| args.profile_device.clone()) else {
                return fail("falta el PIC: indicalo con -mcpu=16F887, con un comentario '// PIC: 16F887' o en pyxpic.toml".into());
            };
            workflow::locate_pack(&normalize(&chip), args.devices_dir.as_deref())
        }
    };
    let pack = match pack {
        Ok(p) => p,
        Err((message, code)) => {
            eprintln!("{message}");
            return ExitCode::from(code);
        }
    };
    let name = if args.debug { crate::full_path(file) } else { file.replace('\\', "/") };
    let result = pyxpic_c::compile(&name, &source, &options_for(&pack, &args));
    let mut found = diagnostics(&name, &source, &result.diagnostics);

    // la configuracion como XC8: cada bit que no se pide queda borrado (en 1)
    let mut config = pack.config.build_words();
    for word in &mut config {
        word.1 = 0x3FFF;
    }
    let requested = result.config.iter().cloned().chain(args.settings.iter().cloned());
    let mut config_error = None;
    for (name, value) in requested {
        if let Err(e) = pack.config.apply(&mut config, &name, &value) {
            config_error.get_or_insert(format!("#pragma config {name} = {value}: {e}"));
        }
    }
    if let Some(e) = config_error {
        found.error("PYC2023", pyxpic_frontend::Span::new(0, 0), e);
    }
    if result.module.is_some() && result.config.is_empty() && args.settings.is_empty() {
        found.warning("PYC3001", pyxpic_frontend::Span::new(0, 0), "sin #pragma config: como en XC8, todos los bits quedan en 1 (WDT y LVP encendidos, oscilador externo)");
    }

    let mut compiled = None;
    if let (Some(mut module), false) = (result.module, found.has_errors()) {
        if args.optimize {
            pyxpic_ir::opt::optimize(&mut module);
        }
        if cmd == "ir" {
            print!("{}", found.render(&source, file));
            print!("{}", pyxpic_ir::print(&module));
            return ExitCode::SUCCESS;
        }
        let outcome = crate::backend_options(&pack, &[]).and_then(|mut o| {
            o.config = config.clone();
            o.debug = args.debug;
            pyxpic_pic14::compile(&module, &o).map(|c| (c, module.clone())).map_err(|e| e.to_string())
        });
        match outcome {
            Ok(c) => compiled = Some(c),
            Err(message) => found.error("PYP2900", pyxpic_frontend::Span::new(0, 0), message),
        }
    }
    if args.json {
        if cmd != "check" {
            eprintln!("--format json solo vale con check");
            return ExitCode::from(2);
        }
        println!("{}", serde_json::to_string_pretty(&report::diagnostics_json(file, &source, &found)).expect("el informe es JSON valido"));
        return if found.has_errors() { ExitCode::from(1) } else { ExitCode::SUCCESS };
    }
    print!("{}", found.render(&source, file));
    let Some((compiled, module)) = compiled else { return ExitCode::from(1) };
    if cmd == "check" {
        println!("{file}: ok");
        return ExitCode::SUCCESS;
    }
    let out_path = args.out_path.unwrap_or_else(|| std::path::Path::new(file).with_extension("hex").to_string_lossy().into_owned());
    if let Err(e) = std::fs::write(&out_path, compiled.image.to_intel_hex(16)) {
        eprintln!("no se pudo escribir '{out_path}': {e}");
        return ExitCode::from(2);
    }
    if args.debug {
        if let Err(e) = crate::debugfile::write(&out_path, &pack.device.name, module.clock_hz, &compiled) {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    }
    if args.listing {
        print!("{}", compiled.listing);
    }
    if args.timing {
        crate::print_timing(&compiled.timing);
    }
    let words: Vec<String> = pack.config.words.iter().zip(&config).map(|(w, (_, v))| format!("{}={v:#06X}", w.name)).collect();
    println!("Compilacion completada:");
    println!("  Archivo:       {out_path}");
    println!("  Dispositivo:   {}", pack.device.name);
    println!("  Programa:      {} palabras", compiled.flash_words);
    let banks: Vec<String> = compiled.ram_by_bank.iter().enumerate().filter(|(_, n)| **n > 0).map(|(b, n)| format!("banco {b}: {n}")).collect();
    println!("  RAM:           {} bytes ({})", compiled.ram_bytes, if banks.is_empty() { "ninguna".to_string() } else { banks.join(", ") });
    if let Some(hz) = module.clock_hz.filter(|_| !module.clock_defaulted) {
        println!("  Reloj:         {hz} Hz (_XTAL_FREQ)");
    }
    println!("  Configuracion: {}", words.join(", "));
    ExitCode::SUCCESS
}
