//! `pyxpic link` y `pyxpic objdump`: enlazan objetos de C/ASM con `xc8-cc` y los muestran con `pic-objdump` (XC8 instalado en el equipo).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::xc8;

/// `pyxpic link <a.p1> [<b.p1> ...] [-o salida.hex] [--listing] [--debug] [--emit elf] [--no-opt] [-mcpu=16F887]`
pub fn link_cmd(args: &[String]) -> ExitCode {
    let (mut files, mut out, mut mcpu) = (Vec::<String>::new(), None::<String>, None::<String>);
    let (mut listing, mut debug, mut emit_elf, mut no_opt) = (false, false, false, false);
    let mut extra: Vec<String> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" => out = it.next().cloned(),
            "--listing" => listing = true,
            "--debug" => debug = true,
            "--no-opt" => no_opt = true,
            "--emit" => match it.next().map(String::as_str) {
                Some("elf") => emit_elf = true,
                _ => {
                    eprintln!("--emit solo admite 'elf' con link");
                    return ExitCode::from(2);
                }
            },
            // buscaban el Device Pack del compilador propio: XC8 usa el Device Family Pack de Microchip (PYXPIC_DFP)
            "--device" | "--devices-dir" => {
                it.next();
            }
            "--timing" | "--config" => {
                eprintln!("link: {a} no vale con C/ASM: los fusibles van con #pragma config o CONFIG en el fuente");
                return ExitCode::from(2);
            }
            s if s.starts_with("-mcpu=") => mcpu = Some(s["-mcpu=".len()..].to_string()),
            s if s.starts_with("-Wl,") || s.starts_with("-O") => extra.push(s.to_string()),
            s if s.starts_with('-') => {
                eprintln!("link: opcion desconocida '{s}'");
                return ExitCode::from(2);
            }
            _ => files.push(a.clone()),
        }
    }
    if no_opt {
        extra.push("-O0".into());
    }
    if files.is_empty() {
        eprintln!("uso: pyxpic link <a.p1> [<b.p1> ...] [-o salida.hex] [--listing] [--debug] [--emit elf] [--no-opt] [-mcpu=16F887]");
        return ExitCode::from(2);
    }
    let Some(device) = mcpu.as_deref().and_then(xc8::chip_name) else {
        eprintln!("link: indica el PIC con -mcpu=16F887");
        return ExitCode::from(2);
    };
    let paths: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
    let job = xc8::Job { files: &paths, device: &device, includes: &[], defines: &[], extra: &extra, object: false, preprocess: false, map: debug, listing, quiet: false };
    let built = match xc8::compile(&job) {
        Ok(b) => b,
        Err(f) => return f.code,
    };
    let out = out.unwrap_or_else(|| Path::new(&files[0]).with_extension("hex").to_string_lossy().into_owned());
    let out = Path::new(&out);
    let produced = |ext: &str| built.work.join(format!("{}.{ext}", built.stem));
    let mut copies = vec![(produced("hex"), out.to_path_buf())];
    if emit_elf {
        copies.push((produced("elf"), out.with_extension("elf")));
    }
    if debug {
        copies.push((produced("map"), out.with_extension("map")));
    }
    if listing {
        copies.push((produced("lst"), out.with_extension("lst")));
    }
    for (from, to) in copies {
        if let Err(e) = xc8::copy(&from, &to) {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    }
    println!("{}: enlazado con XC8 para PIC{device}", out.display());
    ExitCode::SUCCESS
}

/// `pyxpic objdump <archivo.p1|.elf|.o> [opciones]`: `pic-objdump` de XC8 con los mismos argumentos.
pub fn objdump_cmd(args: &[String]) -> ExitCode {
    if args.is_empty() {
        eprintln!("uso: pyxpic objdump <archivo.p1|.elf> [opciones de pic-objdump]");
        return ExitCode::from(2);
    }
    let tools = match xc8::find_tools() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let Some(objdump) = tools.objdump else {
        eprintln!("esta instalacion de XC8 no trae pic-objdump");
        return ExitCode::from(2);
    };
    match xc8::run(&objdump, args, Path::new("."), true) {
        Ok(r) if r.ok => ExitCode::SUCCESS,
        Ok(_) => ExitCode::from(1),
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
