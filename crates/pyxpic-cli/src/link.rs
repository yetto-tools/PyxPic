//! `pyxpic link a.o b.o ... [-o salida.hex]`: junta objetos (`pyxpic build -c`) y genera el `.hex` (docs/enlazador.md).

use std::process::ExitCode;

use pyxpic_device::DevicePack;
use pyxpic_ir::object::{self, Object};

use crate::workflow;

pub struct LinkArgs {
    pub out_path: String,
    pub listing: bool,
    pub timing: bool,
    pub debug: bool,
    pub emit_elf: bool,
    pub optimize: bool,
    pub settings: Vec<(String, String)>,
    /// Un solo archivo: el resumen dice "Compilacion completada" en vez de "Enlace completado".
    pub single: bool,
    /// `check`: compila y enlaza todo pero no escribe nada; `Some` lleva el nombre del archivo para el mensaje.
    pub check_only: Option<String>,
}

/// `pyxpic link`.
pub fn link_cmd(args: &[String]) -> ExitCode {
    let (mut files, mut out, mut mcpu, mut device_dir, mut devices_dir) = (Vec::new(), None::<String>, None::<String>, None::<String>, None::<String>);
    let mut link = LinkArgs { out_path: String::new(), listing: false, timing: false, debug: false, emit_elf: false, optimize: true, settings: Vec::new(), single: false, check_only: None };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" => out = it.next().cloned(),
            "--listing" => link.listing = true,
            "--timing" => link.timing = true,
            "--debug" => link.debug = true,
            "--no-opt" => link.optimize = false,
            "--emit" => match it.next().map(String::as_str) {
                Some("elf") => link.emit_elf = true,
                _ => {
                    eprintln!("--emit solo admite 'elf' con link");
                    return ExitCode::from(2);
                }
            },
            "--device" => device_dir = it.next().cloned(),
            "--devices-dir" => devices_dir = it.next().cloned(),
            "--config" => {
                let Some(v) = it.next() else { return ExitCode::from(2) };
                for part in v.split(',') {
                    match part.split_once('=') {
                        Some((n, val)) => link.settings.push((n.trim().to_string(), val.trim().to_string())),
                        None => {
                            eprintln!("--config {part}: se escribe AJUSTE=VALOR (p. ej. WDTE=ON)");
                            return ExitCode::from(2);
                        }
                    }
                }
            }
            s if s.starts_with("-mcpu=") => mcpu = Some(s["-mcpu=".len()..].to_string()),
            s if s.starts_with('-') => {
                eprintln!("link: opcion desconocida '{s}'");
                return ExitCode::from(2);
            }
            _ => files.push(a.clone()),
        }
    }
    if files.is_empty() {
        eprintln!("uso: pyxpic link <a.o> [<b.o> ...] [-o salida.hex] [--listing] [--timing] [--debug] [--emit elf] [--no-opt] [--config AJUSTE=VALOR] [-mcpu=16F887] [--devices-dir dir]");
        return ExitCode::from(2);
    }
    let mut objects = Vec::new();
    for f in &files {
        let text = match std::fs::read_to_string(f) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("no se pudo leer '{f}': {e}");
                return ExitCode::from(2);
            }
        };
        match serde_json::from_str::<Object>(&text) {
            Ok(o) => objects.push(o),
            Err(e) => {
                eprintln!("'{f}' no es un objeto de PyxPic: {e}");
                return ExitCode::from(2);
            }
        }
    }
    let chip = mcpu.or_else(|| objects.iter().find_map(|o| o.device.clone()));
    let pack = match (&device_dir, chip) {
        (Some(dir), _) => workflow::load_pack_text(dir),
        (None, Some(chip)) => workflow::locate_pack(&format!("PIC{}", chip.to_ascii_uppercase().trim_start_matches("PIC")), devices_dir.as_deref()),
        (None, None) => {
            eprintln!("link: falta el PIC: los objetos no lo declaran; indicalo con -mcpu=16F887");
            return ExitCode::from(1);
        }
    };
    let pack = match pack {
        Ok(p) => p,
        Err((message, code)) => {
            eprintln!("{message}");
            return ExitCode::from(code);
        }
    };
    link.out_path = out.unwrap_or_else(|| std::path::Path::new(&files[0]).with_extension("hex").to_string_lossy().into_owned());
    emit(&objects, pack, link)
}

/// Une los objetos y escribe el `.hex` (y lo que se pida).
pub fn emit(objects: &[Object], pack: DevicePack, args: LinkArgs) -> ExitCode {
    // lo que ningun objeto define se busca en la biblioteca de C de PyxPic (string.h, stdlib.h, ctype.h, stdio.h)
    let mut all: Vec<Object> = objects.to_vec();
    loop {
        let defined: std::collections::BTreeSet<String> = all.iter().flat_map(|o| o.exports.iter().map(|s| s.name.clone())).collect();
        let unresolved: std::collections::BTreeSet<String> = all.iter().flat_map(|o| o.imports.iter().map(|s| s.name.clone())).filter(|n| !defined.contains(n)).collect();
        if unresolved.is_empty() {
            break;
        }
        let have = all.iter().map(|o| o.name.clone()).collect();
        let options = pyxpic_c::Options {
            device: Some(pack.device.name.clone()),
            device_headers: pack.c_headers.clone(),
            eeprom_bytes: pack.memory.eeprom.bytes,
            program_words: pack.memory.program.words,
            ..Default::default()
        };
        match pyxpic_c::library_objects(&unresolved, &have, &options) {
            Ok(libs) if !libs.is_empty() => all.extend(libs),
            Ok(_) => break,
            Err(e) => {
                eprintln!("biblioteca de C: {e}");
                return ExitCode::from(1);
            }
        }
    }
    let objects: &[Object] = &all;
    let mut module = match object::link(objects) {
        Ok(m) => m,
        Err(errors) => {
            for e in errors {
                eprintln!("link: error: {e}");
            }
            return ExitCode::from(1);
        }
    };
    if let Err(e) = pyxpic_ir::indirect::resolve(&mut module) {
        eprintln!("link: error[PYC2025]: {e}");
        return ExitCode::from(1);
    }
    pyxpic_ir::duplicate::duplicate_shared(&mut module);
    if let Err(d) = pyxpic_c::check_linked(&module) {
        eprintln!("link: error[{}]: {}", d.code, d.message);
        return ExitCode::from(1);
    }
    if let Err(errors) = pyxpic_ir::verify(&module) {
        eprintln!("link: error: la IR enlazada no es valida: {}", errors.join("; "));
        return ExitCode::from(1);
    }
    if args.optimize {
        pyxpic_ir::opt::optimize(&mut module);
    }

    // la configuracion como XC8: cada bit que no se pide queda borrado (en 1)
    let mut config = pack.config.build_words();
    for word in &mut config {
        word.1 = 0x3FFF;
    }
    let pragmas = object::merged_config(objects);
    for (name, value) in pragmas.iter().chain(args.settings.iter()) {
        if let Err(e) = pack.config.apply(&mut config, name, value) {
            eprintln!("link: error[PYC2023]: #pragma config {name} = {value}: {e}");
            return ExitCode::from(1);
        }
    }
    if pragmas.is_empty() && args.settings.is_empty() {
        eprintln!("link: warning[PYC3001]: sin #pragma config en ningun archivo: como en XC8, todos los bits quedan en 1 (WDT y LVP encendidos, oscilador externo)");
    }

    let debug = args.debug || args.emit_elf;
    let outcome = crate::backend_options(&pack, &[]).and_then(|mut o| {
        o.config = config.clone();
        o.debug = debug;
        pyxpic_pic14::compile(&module, &o).map_err(|e| e.to_string())
    });
    let compiled = match outcome {
        Ok(c) => c,
        Err(message) => {
            eprintln!("link: error[PYP2900]: {message}");
            return ExitCode::from(1);
        }
    };
    if let Some(label) = &args.check_only {
        println!("{label}: ok");
        return ExitCode::SUCCESS;
    }
    let out_path = args.out_path;
    if let Err(e) = std::fs::write(&out_path, compiled.image.to_intel_hex(16)) {
        eprintln!("no se pudo escribir '{out_path}': {e}");
        return ExitCode::from(2);
    }
    if debug {
        if let Err(e) = crate::debugfile::write(&out_path, &pack.device.name, module.clock_hz, &compiled) {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    }
    if args.emit_elf {
        match crate::elf::write_for(&out_path, args.debug) {
            Ok(path) => println!("{path}: objeto ELF"),
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
        }
    }
    if args.listing {
        print!("{}", compiled.listing);
    }
    if args.timing {
        crate::print_timing(&compiled.timing);
    }
    let words: Vec<String> = pack.config.words.iter().zip(&config).map(|(w, (_, v))| format!("{}={v:#06X}", w.name)).collect();
    if args.single {
        println!("Compilacion completada:");
    } else {
        println!("Enlace completado ({} objetos):", objects.len());
    }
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

/// `pyxpic objdump <x.o>`: el objeto como texto.
pub fn objdump_cmd(args: &[String]) -> ExitCode {
    let [file] = args else {
        eprintln!("uso: pyxpic objdump <archivo.o>");
        return ExitCode::from(2);
    };
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("no se pudo leer '{file}': {e}");
            return ExitCode::from(2);
        }
    };
    let o: Object = match serde_json::from_str(&text) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("'{file}' no es un objeto de PyxPic: {e}");
            return ExitCode::from(2);
        }
    };
    if let Err(e) = o.check() {
        eprintln!("{e}");
        return ExitCode::from(2);
    }
    println!("{}: {} v{}, fuente {}, PIC {}", file, o.format, o.version, o.name, o.device.as_deref().unwrap_or("sin declarar"));
    for (name, value) in &o.config {
        println!("  #pragma config {name} = {value}");
    }
    let list = |title: &str, symbols: &[object::Symbol]| {
        println!("{title} ({}):", symbols.len());
        for s in symbols {
            println!("  {:<10} {:<24} indice {}", format!("{:?}", s.kind).to_lowercase(), s.name, s.index);
        }
    };
    list("Exporta", &o.exports);
    list("Importa (sin definir en este archivo)", &o.imports);
    println!("\nIR:");
    print!("{}", pyxpic_ir::print(&o.module));
    ExitCode::SUCCESS
}
