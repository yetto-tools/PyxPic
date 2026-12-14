//! Los archivos `.c`: `build`, `check` y `cpp` los hace `xc8-cc`, el compilador de Microchip instalado en el equipo (ver `xc8.rs`).
//! PyxPic no compila C por su cuenta.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::xc8;

pub fn is_c_source(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("c") || e.eq_ignore_ascii_case("h"))
}

/// Las opciones de `build`, `check` y `link` para C. Las que no valen con XC8 (`--config`, `--timing`, `--format json`...) se rechazan con su motivo.
#[derive(Default, Clone)]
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
    /// `--emit elf`: deja tambien el `.elf` junto al `.hex`.
    pub emit_elf: bool,
    pub keep_debug: bool,
    /// `-c`: compilar un objeto (`.p1`) para enlazarlo despues.
    pub object: bool,
    pub pretty: bool,
    /// Los demas archivos `.c` de `build a.c b.c`.
    pub extra: Vec<String>,
    /// Opciones para `xc8-cc` tal cual (lo que sigue a `--xc8`).
    pub xc8: Vec<String>,
}

fn fail(file: &str, message: &str) -> ExitCode {
    eprintln!("{file}: error: {message}");
    ExitCode::from(1)
}

/// El PIC: `-mcpu=`, el comentario `// PIC: 16F887` del fuente o el del perfil del proyecto.
fn device_of(file: &str, args: &CArgs) -> Result<String, ExitCode> {
    let declared = args.mcpu.clone().or_else(|| std::fs::read_to_string(file).ok().and_then(|s| xc8::declared_device(&s, false))).or_else(|| args.profile_device.clone());
    match declared.as_deref().and_then(xc8::chip_name) {
        Some(d) => Ok(d),
        None => {
            eprintln!("{file}: error: no se sabe el PIC: usa -mcpu=16F887 o escribe `// PIC: 16F887` al principio del archivo");
            Err(ExitCode::from(2))
        }
    }
}

/// `pyxpic cpp <archivo.c> [-mcpu=16F887] [-I carpeta] [-D NOMBRE[=valor]] [-o salida.i]`: el preprocesador de `xc8-cc` (`-E`).
pub fn cpp_cmd(args: &[String]) -> ExitCode {
    let (mut file, mut out) = (None::<String>, None::<String>);
    let mut a = CArgs::default();
    let mut it = args.iter();
    while let Some(x) = it.next() {
        if x == "-o" {
            out = it.next().cloned();
        } else if let Some(v) = x.strip_prefix("-mcpu=") {
            a.mcpu = Some(v.to_string());
        } else if let Some(v) = x.strip_prefix("-I") {
            let Some(v) = Some(v.to_string()).filter(|v| !v.is_empty()).or_else(|| it.next().cloned()) else { return crate::usage() };
            a.include_dirs.push(PathBuf::from(v));
        } else if let Some(v) = x.strip_prefix("-D") {
            let Some(v) = Some(v.to_string()).filter(|v| !v.is_empty()).or_else(|| it.next().cloned()) else { return crate::usage() };
            a.defines.push(v);
        } else if x == "--devices-dir" {
            it.next();
        } else if file.is_none() && !x.starts_with('-') {
            file = Some(x.clone());
        } else {
            return crate::usage();
        }
    }
    let Some(file) = file else { return crate::usage() };
    let device = match device_of(&file, &a) {
        Ok(d) => d,
        Err(code) => return code,
    };
    let files = [PathBuf::from(&file)];
    let job = xc8::Job { files: &files, device: &device, includes: &a.include_dirs, defines: &a.defines, extra: &[], object: false, preprocess: true, map: false, listing: false, quiet: true };
    match xc8::compile(&job) {
        Ok(built) => {
            let text = std::fs::read_to_string(built.work.join(format!("{}.i", built.stem))).unwrap_or_default();
            match out {
                Some(path) => {
                    if let Err(e) = std::fs::write(&path, text) {
                        eprintln!("no se pudo escribir '{path}': {e}");
                        return ExitCode::from(2);
                    }
                }
                None => print!("{text}"),
            }
            ExitCode::SUCCESS
        }
        Err(f) => {
            eprint!("{}", f.output);
            f.code
        }
    }
}

/// `build`, `check` y `cpp` de un `.c` (con `xc8-cc`).
pub fn compile(cmd: &str, file: &str, args: CArgs) -> ExitCode {
    match cmd {
        "build" | "check" => {}
        "ir" => return fail(file, "'pyxpic ir' no vale con C: el C se compila con XC8, que no tiene IR de PyxPic"),
        "memory" => return fail(file, "'pyxpic memory' no vale con C: build muestra el resumen de memoria de XC8"),
        other => return fail(file, &format!("'{other}' no vale con C")),
    }
    if args.json {
        return fail(file, "--format json no vale con C: los mensajes son los de XC8");
    }
    if !args.settings.is_empty() {
        return fail(file, "--config no vale con C: los fusibles se ponen con #pragma config en el fuente");
    }
    if args.timing {
        return fail(file, "--timing no vale con C");
    }
    let device = match device_of(file, &args) {
        Ok(d) => d,
        Err(code) => return code,
    };
    let mut files = vec![PathBuf::from(file)];
    files.extend(args.extra.iter().map(PathBuf::from));
    let job = |object: bool| xc8::Job {
        files: &files,
        device: &device,
        includes: &args.include_dirs,
        defines: &args.defines,
        extra: &args.xc8,
        object,
        preprocess: false,
        map: args.keep_debug,
        listing: args.listing,
        quiet: false,
    };
    if args.object {
        if cmd != "build" {
            return fail(file, "-c solo vale con build");
        }
        let built = match xc8::compile(&job(true)) {
            Ok(b) => b,
            Err(f) => return f.code,
        };
        let out = args.out_path.clone().unwrap_or_else(|| Path::new(file).with_extension("p1").to_string_lossy().into_owned());
        if let Err(e) = xc8::copy(&built.work.join(format!("{}.p1", built.stem)), Path::new(&out)) {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
        println!("{out}: objeto de XC8 para PIC{device}");
        return ExitCode::SUCCESS;
    }
    if cmd == "check" {
        // `xc8-cc` no tiene `-fsyntax-only`: se compila cada archivo a un objeto y no se escribe nada junto al fuente
        for f in &files {
            let one = [f.clone()];
            let job = xc8::Job { files: &one, ..job(true) };
            if let Err(failure) = xc8::compile(&job) {
                return failure.code;
            }
        }
        println!("{file}: ok");
        return ExitCode::SUCCESS;
    }
    let built = match xc8::compile(&job(false)) {
        Ok(b) => b,
        Err(f) => return f.code,
    };
    let out = args.out_path.clone().unwrap_or_else(|| Path::new(file).with_extension("hex").to_string_lossy().into_owned());
    let out = Path::new(&out);
    let produced = |ext: &str| built.work.join(format!("{}.{ext}", built.stem));
    let mut copies = vec![(produced("hex"), out.to_path_buf())];
    if args.emit_elf {
        copies.push((produced("elf"), out.with_extension("elf")));
    }
    if args.keep_debug {
        copies.push((produced("map"), out.with_extension("map")));
    }
    if args.listing {
        copies.push((produced("lst"), out.with_extension("lst")));
    }
    for (from, to) in copies {
        if let Err(e) = xc8::copy(&from, &to) {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    }
    println!("Compilacion completada:");
    println!("  Archivo:       {}", out.display());
    println!("  Dispositivo:   PIC{device}");
    ExitCode::SUCCESS
}
