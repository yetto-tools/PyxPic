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
    /// `--emit elf`: escribe tambien el objeto `.elf` (activa la informacion de depuracion y la borra si no se pidio `--debug`).
    pub emit_elf: bool,
    pub keep_debug: bool,
    /// `-c`: compilar un objeto (`.o`) para enlazarlo despues.
    pub object: bool,
    /// `--pretty`: el objeto con sangria (por defecto, compacto).
    pub pretty: bool,
    /// Los demas archivos `.c` de `build a.c b.c`.
    pub extra: Vec<String>,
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
        object: false,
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

struct Front {
    source: String,
    pack: DevicePack,
    name: String,
    result: pyxpic_c::Compilation,
    found: pyxpic_frontend::Diagnostics,
}

/// Lee, localiza el PIC, preprocesa, analiza y baja `file` a la IR.
fn front(file: &str, args: &CArgs, object: bool) -> Result<Front, ExitCode> {
    let fail = |message: String| {
        eprintln!("{file}: error: {message}");
        ExitCode::from(1)
    };
    let source = match std::fs::read(file) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(e) => {
            eprintln!("no se pudo leer '{file}': {e}");
            return Err(ExitCode::from(2));
        }
    };
    let pack = match &args.device_dir {
        Some(dir) => workflow::load_pack_text(dir),
        None => {
            let Some(chip) = args.mcpu.clone().or_else(|| declared_device(&source)).or_else(|| args.profile_device.clone()) else {
                return Err(fail("falta el PIC: indicalo con -mcpu=16F887, con un comentario '// PIC: 16F887' o en pyxpic.toml".into()));
            };
            workflow::locate_pack(&normalize(&chip), args.devices_dir.as_deref())
        }
    };
    let pack = match pack {
        Ok(p) => p,
        Err((message, code)) => {
            eprintln!("{message}");
            return Err(ExitCode::from(code));
        }
    };
    let name = if args.debug { crate::full_path(file) } else { file.replace('\\', "/") };
    let mut options = options_for(&pack, args);
    options.object = object;
    let result = pyxpic_c::compile(&name, &source, &options);
    let found = diagnostics(&name, &source, &result.diagnostics);
    Ok(Front { source, pack, name, result, found })
}

/// Compila `file` a un objeto (sin escribirlo): para `build -c` y para `build a.c b.c`.
fn object_of(file: &str, args: &CArgs) -> Result<(pyxpic_ir::object::Object, DevicePack), ExitCode> {
    let Front { source, pack, name, result, mut found } = front(file, args, true)?;
    // los ajustes de configuracion se comprueban ya, contra el PIC de este archivo
    let mut words = pack.config.build_words();
    for (setting, value) in &result.config {
        if let Err(e) = pack.config.apply(&mut words, setting, value) {
            found.error("PYC2023", pyxpic_frontend::Span::new(0, 0), format!("#pragma config {setting} = {value}: {e}"));
        }
    }
    print!("{}", found.render(&source, file));
    let (Some(module), Some(info), false) = (result.module, result.info, found.has_errors()) else { return Err(ExitCode::from(1)) };
    let object = pyxpic_ir::object::Object {
        format: pyxpic_ir::object::FORMAT.to_string(),
        version: pyxpic_ir::object::VERSION,
        name,
        device: Some(pack.device.name.clone()),
        config: result.config,
        module,
        exports: info.exports,
        imports: info.imports,
        texts: info.texts,
    };
    Ok((object, pack))
}

/// Diagnosticos de los fuentes C de un proyecto, sin escribir objetos ni HEX.
pub fn project_diagnostics(files: &[PathBuf], args: &CArgs) -> Vec<String> {
    let mut out = Vec::new();
    for file in files {
        let name = file.to_string_lossy().into_owned();
        match front(&name, args, false) {
            Ok(Front { source, name, result, found, .. }) => {
                out.extend(found.items.iter().map(|d| {
                    let (line, col) = pyxpic_frontend::diag::line_col(&source, d.span.start as usize);
                    format!("{name}:{line}:{col}: {} {}", d.code, d.message)
                }));
                if result.module.is_none() && !found.has_errors() {
                    out.push(format!("{name}: no se pudo construir el modulo C"));
                }
            }
            Err(_) => out.push(format!("{name}: no se pudo analizar el fuente C")),
        }
    }
    out
}

/// `pyxpic build -c x.c [-o x.o]`.
fn compile_object(file: &str, args: CArgs) -> ExitCode {
    let (object, _) = match object_of(file, &args) {
        Ok(x) => x,
        Err(code) => return code,
    };
    let out = args.out_path.clone().unwrap_or_else(|| std::path::Path::new(file).with_extension("o").to_string_lossy().into_owned());
    let text = if args.pretty { serde_json::to_string_pretty(&object) } else { serde_json::to_string(&object) }.expect("el objeto es JSON valido");
    if let Err(e) = std::fs::write(&out, text) {
        eprintln!("no se pudo escribir '{out}': {e}");
        return ExitCode::from(2);
    }
    println!(
        "{out}: objeto de {} ({} funciones, {} variables; exporta {}, importa {})",
        object.device.as_deref().unwrap_or("?"),
        object.module.functions.iter().filter(|f| !f.blocks.is_empty() || f.asm.is_some()).count(),
        object.module.globals.len() + object.module.arrays.len(),
        object.exports.len(),
        object.imports.len()
    );
    ExitCode::SUCCESS
}

/// `pyxpic build a.c b.c ...`: compila cada archivo a un objeto y los enlaza.
fn build_many(file: &str, args: CArgs, check: bool) -> ExitCode {
    let mut files = vec![file.to_string()];
    files.extend(args.extra.iter().cloned());
    let mut objects = Vec::new();
    let mut pack = None;
    for f in &files {
        match object_of(f, &args) {
            Ok((o, p)) => {
                objects.push(o);
                pack.get_or_insert(p);
            }
            Err(code) => return code,
        }
    }
    let out = args.out_path.clone().unwrap_or_else(|| std::path::Path::new(file).with_extension("hex").to_string_lossy().into_owned());
    if let Some(parent) = std::path::Path::new(&out).parent().filter(|p| !p.as_os_str().is_empty()) {
        if let Err(e) = std::fs::create_dir_all(parent) {
            eprintln!("no se pudo crear la carpeta de salida '{}': {e}", parent.display());
            return ExitCode::from(2);
        }
    }
    crate::link::emit(
        &objects,
        pack.expect("hay al menos un archivo"),
        crate::link::LinkArgs {
            out_path: out,
            listing: args.listing,
            timing: args.timing,
            debug: args.keep_debug,
            emit_elf: args.emit_elf,
            optimize: args.optimize,
            settings: args.settings.clone(),
            single: args.extra.is_empty(),
            check_only: check.then(|| file.to_string()),
        },
    )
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
    if args.object {
        if cmd != "build" {
            return fail("-c solo vale con build".into());
        }
        return compile_object(file, args);
    }
    if !args.extra.is_empty() {
        if cmd != "build" {
            return fail("varios archivos solo valen con build".into());
        }
        return build_many(file, args, false);
    }
    // un solo archivo: tambien pasa por el enlace, que le agrega la biblioteca de C si la usa
    if cmd == "build" || (cmd == "check" && !args.json) {
        return build_many(file, args, cmd == "check");
    }
    let Front { source, pack, name: _, result, mut found } = match front(file, &args, false) {
        Ok(f) => f,
        Err(code) => return code,
    };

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
    if args.emit_elf {
        match crate::elf::write_for(&out_path, args.keep_debug) {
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
