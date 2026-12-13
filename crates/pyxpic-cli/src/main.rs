use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pyxpic_device::DevicePack;
use pyxpic_frontend::TargetProfile;
use pyxpic_pic14::{disassemble, Image};

mod c;
mod clean;
mod debugfile;
mod dfp;
mod elf;
mod emitasm;
mod link;
mod memory;
mod monitor;
mod mpasm;
mod pic18;
mod project;
mod report;
mod workflow;

const USAGE: &str = "uso:
  pyxpic check [archivo.py] [opciones]
  pyxpic ir [archivo.py] [opciones]
  pyxpic build [archivo.py] [-o salida.hex] [--emit asm|elf] [--listing] [--timing] [--debug] [opciones]   --debug escribe ademas salida.pyxpicdbg (para depurar) y salida.map (mapa de memoria)
  pyxpic memory [archivo] [--details] [--format text|json] [opciones]   memoria usada por el programa (programa, RAM, pila), sin grabar nada
  pyxpic vars <archivo.bas | -> [--format text|json]     variables de un programa BASIC: predefinidas, DIM y SYMBOL, con tipo, linea y uso (- lee la entrada estandar)
  pyxpic monitor --list | --port COM3 [--baud 9600] | --sim programa     terminal serial (ver pyxpic monitor --help)
  pyxpic clean [archivo.py] [-o salida.hex] [--project pyxpic.toml] [--target perfil] [--dry-run]   borra el .hex que build escribe (solo ese archivo)
  pyxpic build -c <archivo.c> [-o archivo.o] [--pretty] [opciones de C]   compila un objeto para enlazar despues
  pyxpic objdump <x.o>   muestra un objeto: simbolos que exporta e importa y su IR
  pyxpic link <a.o> [<b.o> ...] [-o salida.hex] [--listing] [--timing] [--debug] [--emit elf] [--no-opt] [--config AJUSTE=VALOR] [-mcpu=16F887]   enlaza objetos (docs/enlazador.md)
  pyxpic build <a.c> <b.c> ... [-o salida.hex]   compila y enlaza varios archivos C
  pyxpic build|check <archivo.c> [-mcpu=16F887] [-I dir] [-D NOMBRE[=valor]]   C (un subconjunto: docs/plan-c.md); el PIC tambien con // PIC: 16F887
  pyxpic cpp <archivo.c> [-mcpu=16F887] [-I dir] [-D NOMBRE[=valor]] [-o salida.i]   solo el preprocesador de C
  pyxpic asm <archivo.s> [-mcpu=16F887] [-Wl,-pNOMBRE=dir,...] [-o salida.hex] [--listing] [--debug] [--emit elf]
  pyxpic disasm <archivo.hex> [--pic-as] [-mcpu=16F887] [--devices-dir <dir>]
  pyxpic device validate <directorio-del-pack>
  pyxpic device from-dfp <atpack|carpeta> <PIC>... [--out carpeta] [--force]   escribe los Device Packs de esos PIC desde un .atpack de Microchip (--list: los PIC del .atpack)
                          sin carpeta en devices/, un PIC se genera al vuelo desde ~/.mchp_packs o $PYXPIC_DFP (caché en ~/.pyxpic/cache o $PYXPIC_CACHE)
  pyxpic init [carpeta] [--name N] [--device PIC16F887] [--clock DECLARACION]   crea pyxpic.toml y un main.py de partida
  pyxpic project check [--project pyxpic.toml] [--target perfil] [--format text|json] [--devices-dir dir]   revisa el proyecto sin modificar nada
  pyxpic project set [--target perfil] [--create] [--dry-run] [--unset CLAVE] [CLAVE=VALOR]...   cambia un perfil (valida antes de escribir)
  pyxpic project retarget PIC [--clock DECLARACION] [--target perfil] [--dry-run]   pasa el proyecto a otro PIC (programa y perfil; compila antes de escribir)
  pyxpic devices [--format text|json] [--devices-dir dir]   los PIC para los que se puede compilar y sus relojes

opciones:
  --project <pyxpic.toml>  archivo de proyecto (por defecto se busca el mas cercano al programa; sin archivo, usa su 'main')
  --target <perfil>       perfil de destino del proyecto ([target.perfil]); por defecto default_target o el unico
  --lang py|bas           el lenguaje cuando el programa llega por la entrada estandar (check -)
  --format text|json      como se imprimen los diagnosticos: texto (por defecto) o JSON versionado, solo con check (docs/diagnosticos-json.md)
  --no-opt                no optimiza la IR (para depurar o comparar tamanos; ver docs/ir-optimizaciones.md)
  --device <directorio>   usa este Device Pack (por defecto se busca el que declara el programa)
  --devices-dir <dir>     donde buscar los Device Packs (tambien $PYXPIC_DEVICES y ./devices)
  --config AJUSTE=VALOR   palabra de configuracion por nombre, p. ej. --config WDTE=ON,FOSC=XT (repetible)
  --native-bits N         ancho nativo del destino (sobrescribe al pack)
  --max-int-bits N        ancho maximo de entero (sobrescribe al pack)
  --stack-levels N        niveles de la pila de retorno (sobrescribe al pack)";

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

fn load_pack(dir: &str) -> Result<DevicePack, ExitCode> {
    workflow::load_pack_text(dir).map_err(|(m, c)| {
        eprintln!("{m}");
        ExitCode::from(c)
    })
}

/// Busca el Device Pack de `name` (`PIC16F887` -> `<raiz>/pic16f887`) en `--devices-dir`, `$PYXPIC_DEVICES` y `./devices`.
fn find_pack(name: &str, extra: Option<&str>) -> Result<DevicePack, ExitCode> {
    workflow::locate_pack(name, extra).map_err(|(m, c)| {
        eprintln!("{m}");
        ExitCode::from(c)
    })
}

/// `ANn` -> (puerto, bit) de los pines del encapsulado del pack.
fn analog_pins(pack: &DevicePack) -> std::collections::BTreeMap<u8, (char, u8)> {
    let mut out = std::collections::BTreeMap::new();
    if let Some(pk) = pack.pins.packages.first() {
        for p in &pk.pins {
            if let (Some(port), Some(bit)) = (&p.port, p.bit) {
                for f in &p.functions {
                    if let Some(n) = f.strip_prefix("AN").and_then(|n| n.parse::<u8>().ok()) {
                        out.insert(n, (port.chars().next().unwrap_or('?'), bit as u8));
                    }
                }
            }
        }
    }
    out
}

/// Pines que son entrada de un comparador (`CIN+`, `CIN-`, `C1IN-`, `C12IN0-`...).
fn comparator_pins(pack: &DevicePack) -> std::collections::BTreeSet<(char, u8)> {
    let comparator = |f: &String| f.strip_prefix('C').is_some_and(|rest| rest.trim_start_matches(|c: char| c.is_ascii_digit()).starts_with("IN"));
    let pins = pack.pins.packages.first().map(|pk| pk.pins.as_slice()).unwrap_or_default();
    pins.iter()
        .filter(|p| p.functions.iter().any(comparator))
        .filter_map(|p| Some((p.port.as_ref()?.chars().next()?, p.bit? as u8)))
        .collect()
}

/// Parametros del backend tomados del Device Pack: la RAM de proposito general de cada banco, tamano de programa y direcciones de CONFIG.
fn backend_options(pack: &DevicePack, settings: &[(String, String)]) -> Result<pyxpic_pic14::Options, String> {
    if pack.device.cpu.core == "pic18" {
        return Err(format!("PyxPic no compila C ni ensamblador para PIC18 ('{}'): usa XC8; de Python y BASIC, solo el PIC18F2550", pack.device.name));
    }
    if !pyxpic_pic14::is_supported(&pack.device.cpu.core) {
        return Err(format!("el backend PIC14 no genera codigo para {} (nucleo {})", pack.device.name, pack.device.cpu.core));
    }
    let d = &pack.memory.data;
    if d.gpr.is_empty() {
        return Err("el pack no define RAM de propósito general".into());
    }
    if pack.config.words.is_empty() || d.common.start.0 == 0 {
        return Err("el pack no define palabras de configuracion o la zona comun".into());
    }
    // el valor por defecto del pack y encima, uno a uno, los ajustes pedidos por nombre
    let mut config = pack.config.build_words();
    let mut seen = std::collections::BTreeSet::new();
    for (name, value) in settings {
        if !seen.insert(name.clone()) {
            return Err(format!("--config {name} se indica dos veces"));
        }
        pack.config.apply(&mut config, name, value)?;
    }
    let abi_base = d.common.start.0 as u16 & 0x7F;
    Ok(pyxpic_pic14::Options {
        device: pack.device.name.clone(),
        program_words: pack.memory.program.words,
        clocks_per_cycle: pack.device.cpu.clocks_per_instruction,
        // cada rango de RAM sin el bloque de 16 bytes de la ABI, que esta al inicio de la zona comun (70h-7Fh y sus espejos; 20h-2Fh si toda la RAM es comun)
        ram: d
            .gpr
            .iter()
            .flat_map(|r| {
                let (lo, hi) = (r.start.0 as u16, r.end.0 as u16);
                let bank = lo & !0x7F;
                let abi = (bank | abi_base, bank | (abi_base + pyxpic_pic14::ABI_BYTES - 1));
                let mut parts = Vec::new();
                if lo < abi.0 {
                    parts.push((lo, hi.min(abi.0 - 1)));
                }
                if hi > abi.1 {
                    parts.push((lo.max(abi.1 + 1), hi));
                }
                parts
            })
            .collect(),
        abi_base: abi_base as u8,
        // calibracion de fabrica del oscilador interno (RETLW en la ultima palabra de programa): el arranque la carga en OSCCAL
        osc_calibration: pack
            .oscillator
            .as_ref()
            .and_then(|o| o.internal.as_ref())
            .and_then(|i| i.calibration.as_ref())
            .filter(|c| c.how == "retlw")
            .map(|c| (c.word.0 as u16, c.address.0 as u16)),
        // un rango vacio (1, 0): sin zona comun
        common: if d.has_common() { (d.common.start.0 as u8 & 0x7F, d.common.end.0 as u8 & 0x7F) } else { (1, 0) },
        config,
        registers: pack.registers.clone(),
        analog_pins: analog_pins(pack),
        comparator_pins: comparator_pins(pack),
        overlay: true,
        debug: false,
    })
}

/// `CLOCK` fija el oscilador (`FOSC`) y sus ajustes: se agregan a los de `--config`, y pedirlos tambien a mano es una contradiccion.
fn clock_settings(module: &pyxpic_ir::ir::Module, settings: &mut Vec<(String, String)>) -> Result<(), String> {
    let Some(cs) = &module.clock_source else { return Ok(()) };
    if settings.iter().any(|(n, _)| n == "FOSC") {
        return Err(format!("el programa declara 'CLOCK: {}', que fija FOSC = {}: quita --config FOSC=... o #pragma config FOSC (o declara el reloj con CLOCK_HZ para elegir el oscilador a mano)", cs.kind.name(), cs.fosc));
    }
    settings.push(("FOSC".to_string(), cs.fosc.to_string()));
    for (n, v) in &cs.extra_config {
        if settings.iter().any(|(s, _)| s == n) {
            return Err(format!("el programa declara 'CLOCK: {}' con ajustes que fijan {n} = {v}: quita --config {n}=...", cs.kind.name()));
        }
        settings.push((n.clone(), v.clone()));
    }
    Ok(())
}

/// Lo que haria fallar a `build` despues del analisis (RAM, tamaño del programa, configuracion): `check` lo informa sin escribir ningun archivo.
fn check_backend(program: &pyxpic_frontend::Program, pack: &DevicePack, settings: &[(String, String)], optimize: bool) -> Option<String> {
    let module = if optimize { pyxpic_ir::lower(program) } else { pyxpic_ir::lower_unoptimized(program) };
    if let Err(errs) = pyxpic_ir::verify(&module) {
        return Some(format!("error interno: la IR generada no es valida: {}", errs.join("; ")));
    }
    let mut settings = settings.to_vec();
    if pack.device.cpu.core == "pic18" {
        return match clock_settings(&module, &mut settings).and_then(|()| pic18::compile(&module, pack, &settings)) {
            Err(e) if module.functions.iter().any(|f| f.name == "main") => Some(e),
            _ => None,
        };
    }
    let opts = match clock_settings(&module, &mut settings).and_then(|()| backend_options(pack, &settings)) {
        Ok(o) => o,
        Err(e) => return Some(e),
    };
    match pyxpic_pic14::compile(&module, &opts) {
        Ok(_) | Err(pyxpic_pic14::CodegenError::NoMain) => None,
        Err(e) => Some(e.to_string()),
    }
}

fn fmt_ns(ns: f64) -> String {
    let a = ns.abs();
    if a >= 1e9 {
        format!("{:.6} s", ns / 1e9)
    } else if a >= 1e6 {
        format!("{:.6} ms", ns / 1e6)
    } else if a >= 1e3 {
        format!("{:.3} us", ns / 1e3)
    } else {
        format!("{ns:.1} ns")
    }
}

/// Informe de esperas: lo pedido, los ciclos emitidos y el tiempo real que dan (la precision, a la vista).
fn print_timing(timing: &[pyxpic_pic14::DelayReport]) {
    if timing.is_empty() {
        println!("esperas: ninguna");
        return;
    }
    println!("esperas ({}):", timing.len());
    for r in timing {
        let unit = match r.unit {
            pyxpic_ir::ir::DelayUnit::Cycles => "ciclos",
            pyxpic_ir::ir::DelayUnit::Us => "us",
            pyxpic_ir::ir::DelayUnit::Ms => "ms",
            pyxpic_ir::ir::DelayUnit::S => "s",
        };
        match r.requested {
            Some(n) => {
                let err = r.achieved_ns() - r.requested_ns().unwrap_or(0.0);
                println!("  {}: {n} {unit} -> {} ciclos = {} (error {:+.1} ns)", r.function, r.cycles, fmt_ns(r.achieved_ns()), err);
            }
            None => println!("  {}: cantidad variable de {unit} -> {} ciclos por unidad ({}) + {} ciclos fijos de entrada", r.function, r.cycles, fmt_ns(r.achieved_ns()), r.fixed_cycles),
        }
    }
}

/// `pyxpic vars <archivo.bas | -> [--format text|json]`: las variables de un programa PyxPic BASIC (predefinidas, `DIM` y `SYMBOL`) con su tipo, la
/// linea donde se declaran y si el programa las usa. `-` lee el programa de la entrada estandar (la extension de VS Code lo usa con el texto sin guardar).
fn vars_cmd(args: &[String]) -> ExitCode {
    let (mut file, mut json) = (None::<&String>, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--format" => match it.next().map(String::as_str) {
                Some("json") => json = true,
                Some("text") => json = false,
                _ => {
                    eprintln!("--format admite text o json");
                    return ExitCode::from(2);
                }
            },
            _ if file.is_none() => file = Some(a),
            _ => return usage(),
        }
    }
    let Some(file) = file else { return usage() };
    let source = if file == "-" {
        let mut text = String::new();
        if std::io::Read::read_to_string(&mut std::io::stdin(), &mut text).is_err() {
            eprintln!("no se pudo leer la entrada estandar");
            return ExitCode::from(1);
        }
        text
    } else if pyxpic_frontend::Language::from_path(file) != pyxpic_frontend::Language::Basic {
        eprintln!("{file}: vars analiza programas PyxPic BASIC (.bas)");
        return ExitCode::from(2);
    } else {
        match std::fs::read_to_string(file) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("{file}: {e}");
                return ExitCode::from(1);
            }
        }
    };
    let vars = pyxpic_frontend::basic::variables(&source);
    if json {
        let items: Vec<serde_json::Value> =
            vars.iter().map(|v| serde_json::json!({ "name": v.name, "kind": v.kind, "type": v.ty, "length": v.len, "line": v.line, "used": v.used, "detail": v.detail })).collect();
        let report = serde_json::json!({ "version": 1, "language": "basic", "device": pyxpic_frontend::basic::declared_device(&source), "variables": items });
        println!("{}", serde_json::to_string_pretty(&report).expect("el informe es JSON valido"));
    } else {
        println!("{:<12} {:<11} {:<8} {:>5}  {:<6} DETALLE", "NOMBRE", "ORIGEN", "TIPO", "LINEA", "USADA");
        for v in &vars {
            let name = match v.len {
                Some(n) => format!("{}({n})", v.name),
                None => v.name.clone(),
            };
            let line = v.line.map(|l| l.to_string()).unwrap_or_else(|| "-".into());
            println!("{:<12} {:<11} {:<8} {:>5}  {:<6} {}", name, v.kind, v.ty, line, if v.used { "si" } else { "no" }, v.detail);
        }
    }
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("device") => device(&args[1..]),
        Some("init") => workflow::init(&args[1..]),
        Some("devices") => workflow::devices_cmd(&args[1..]),
        Some("project") => workflow::project_cmd(&args[1..]),
        Some("clean") => clean::clean(&args[1..]),
        Some("monitor") => monitor::monitor(&args[1..]),
        Some("disasm") => disasm(&args[1..]),
        Some("vars") => vars_cmd(&args[1..]),
        Some("asm") => asm_cmd(&args[1..]),
        Some("link") => link::link_cmd(&args[1..]),
        Some("objdump") => link::objdump_cmd(&args[1..]),
        Some("cpp") => c::cpp_cmd(&args[1..]),
        Some(c @ ("check" | "ir" | "build" | "memory")) => compile(c, &args[1..]),
        _ => usage(),
    }
}

/// `16F887` o `PIC16F887` -> `PIC16F887`.
fn pic_name(s: &str) -> String {
    let u = s.to_ascii_uppercase();
    if u.starts_with("PIC") {
        u
    } else {
        format!("PIC{u}")
    }
}

/// Ensambla un `.s` PIC14 con la sintaxis de pic-as a Intel HEX (ver docs/asm-pic14.md).
/// La ruta completa de un fuente: el depurador lo abre desde otra carpeta.
fn full_path(file: &str) -> String {
    std::fs::canonicalize(file).map(|p| p.to_string_lossy().trim_start_matches(r"\\?\").replace('\\', "/")).unwrap_or_else(|_| file.to_string())
}

/// `pyxpic asm --from-mpasm prog.asm [-o prog.s]`: reescribe un programa de MPASM a PIC-AS (no ensambla).
fn mpasm_cmd(src: &str, file: &str, out_path: Option<&str>, cpu: Option<String>, devices_dir: Option<&str>) -> ExitCode {
    let Some(name) = cpu.or_else(|| mpasm::declared_device(src)).map(|n| pic_name(&n)) else {
        eprintln!("no se sabe el dispositivo: usa -mcpu=16F887 o declara LIST p=16F887 en el programa");
        return ExitCode::from(2);
    };
    let pack = match find_pack(&name, devices_dir) {
        Ok(p) => p,
        Err(code) => return code,
    };
    let conv = mpasm::convert(src, &pack);
    let out = out_path.map(PathBuf::from).unwrap_or_else(|| Path::new(file).with_extension("s"));
    if let Err(e) = std::fs::write(&out, conv.text) {
        eprintln!("no se pudo escribir '{}': {e}", out.display());
        return ExitCode::from(2);
    }
    for w in &conv.warnings {
        eprintln!("aviso: {w}");
    }
    eprintln!("{} -> {} ({} avisos, {} lineas sin convertir)", file, out.display(), conv.warnings.len(), conv.unconverted);
    if conv.unconverted > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn asm_cmd(args: &[String]) -> ExitCode {
    let mut file = None;
    let mut out_path: Option<String> = None;
    let mut listing = false;
    let mut debug = false;
    let mut emit_elf = false;
    let mut cpu: Option<String> = None;
    let mut devices_dir: Option<String> = None;
    let mut link_opts: Vec<String> = Vec::new();
    let mut from_mpasm = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" => out_path = it.next().cloned(),
            "--from-mpasm" => from_mpasm = true,
            "--listing" => listing = true,
            "--debug" => debug = true,
            "--emit" => match it.next().map(String::as_str) {
                Some("elf") => emit_elf = true,
                _ => {
                    eprintln!("--emit solo admite 'elf' con asm");
                    return ExitCode::from(2);
                }
            },
            "--devices-dir" => devices_dir = it.next().cloned(),
            "--device" => cpu = it.next().cloned(),
            s if s.starts_with("-mcpu=") => cpu = Some(s["-mcpu=".len()..].to_string()),
            // -Wl,-presetVec=0h,-pintentry=4h: las opciones van separadas por comas (como en pic-as)
            s if s.starts_with("-Wl,") => link_opts.extend(s["-Wl,".len()..].split(',').map(str::to_string)),
            s if s.starts_with("--fixupoverflow=") => link_opts.push(s.to_string()),
            s if s.starts_with('-') => return usage(),
            _ if file.is_none() => file = Some(a.clone()),
            _ => return usage(),
        }
    }
    let Some(file) = file else { return usage() };
    let src = match std::fs::read_to_string(&file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("no se pudo leer '{file}': {e}");
            return ExitCode::from(2);
        }
    };
    if from_mpasm {
        return mpasm_cmd(&src, &file, out_path.as_deref(), cpu, devices_dir.as_deref());
    }
    // el dispositivo: -mcpu/--device, o la directiva PROCESSOR del programa
    let name = cpu.or_else(|| pyxpic_pic14::declared_processor(&src)).map(|n| pic_name(&n));
    let mut env = match &name {
        Some(n) => match find_pack(n, devices_dir.as_deref()) {
            Ok(pack) => pyxpic_pic14::AsmEnv::from_pack(&pack),
            Err(code) => return code,
        },
        None => pyxpic_pic14::AsmEnv::default(),
    };
    // las opciones -p con lista (-pa=0h,b,c) llegan partidas por la coma: se vuelven a unir
    let mut joined: Vec<String> = Vec::new();
    for o in link_opts {
        match joined.last_mut() {
            Some(last) if !o.starts_with('-') && last.starts_with("-p") => {
                last.push(',');
                last.push_str(&o);
            }
            _ => joined.push(o),
        }
    }
    if let Err(e) = env.add_link_options(&joined) {
        eprintln!("{e}");
        return ExitCode::from(2);
    }
    let asm = match pyxpic_pic14::assemble_with(&src, &env) {
        Ok(a) => a,
        Err(errors) => {
            eprint!("{}", pyxpic_pic14::render_errors(&errors, &file));
            return ExitCode::from(1);
        }
    };
    for warning in &asm.warnings {
        // MESSG: mensaje informativo (pic-as lo llama «advisory»), no un aviso
        let kind = if warning.code.starts_with("ASMI") { "note" } else { "warning" };
        eprintln!("{file}:{}:{}: {kind}[{}]: {}", warning.line, warning.col, warning.code, warning.message);
    }
    let out_path = out_path.unwrap_or_else(|| Path::new(&file).with_extension("hex").to_string_lossy().into_owned());
    if let Err(e) = std::fs::write(&out_path, asm.image.to_intel_hex(16)) {
        eprintln!("no se pudo escribir '{out_path}': {e}");
        return ExitCode::from(2);
    }
    if debug || emit_elf {
        let device = name.clone().unwrap_or_default();
        if let Err(e) = debugfile::write_assembly(&out_path, &device, &full_path(&file), &asm) {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    }
    if emit_elf {
        match elf::write_for(&out_path, debug) {
            Ok(path) => println!("{path}: objeto ELF"),
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
        }
    }
    if listing {
        print!("{}", asm.listing);
    }
    println!("{out_path}: {} palabras", asm.image.len());
    ExitCode::SUCCESS
}

/// Desensambla un `.hex` (PIC14): util para inspeccionar lo que se carga en Proteus o en un programador.
fn disasm(args: &[String]) -> ExitCode {
    let mut path = None;
    let mut pic_as = false;
    let mut cpu = None;
    let mut devices_dir = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--pic-as" => pic_as = true,
            "--devices-dir" => match it.next() {
                Some(dir) => devices_dir = Some(dir.as_str()),
                None => return usage(),
            },
            s if s.starts_with("-mcpu=") && s.len() > 6 => cpu = Some(&s[6..]),
            s if !s.starts_with('-') && path.is_none() => path = Some(s),
            _ => return usage(),
        }
    }
    let Some(path) = path else { return usage() };
    if !pic_as && (cpu.is_some() || devices_dir.is_some()) {
        return usage();
    }
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("no se pudo leer '{path}': {e}");
            return ExitCode::from(2);
        }
    };
    let img = match Image::from_intel_hex(&text) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("{path}: {e}");
            return ExitCode::from(1);
        }
    };
    if pic_as {
        let pack = match cpu {
            Some(name) => match find_pack(&pic_name(name), devices_dir) {
                Ok(pack) if pack.memory.program.word_bits == 14 => Some(pack),
                Ok(_) => {
                    eprintln!("disasm --pic-as solo admite palabras PIC14 de 14 bits");
                    return ExitCode::from(1);
                }
                Err(code) => return code,
            },
            None => None,
        };
        println!("; PIC14: direcciones en palabras; el HEX no conserva nombres ni distingue código de datos");
        if let Some(pack) = &pack {
            println!("PROCESSOR {}", pack.device.name.strip_prefix("PIC").unwrap_or(&pack.device.name));
            for config in &pack.config.words {
                if let Some(value) = img.get(config.address.0) {
                    println!("CONFIG {} = {value:#06x}", config.name);
                }
            }
            for id in &pack.config.id_locations {
                if let Some(value) = img.get(id.address.0) {
                    if u32::from(value) & !id.mask.0 == 0 {
                        println!("CONFIG {} = {value:#06x}", id.name);
                    }
                }
            }
        }
        println!("PSECT pyxpic_disasm,class=CODE,delta=2,abs");
        for (addr, word) in img.iter() {
            if pack.as_ref().is_some_and(|p| p.config.words.iter().any(|c| c.address.0 == addr)) {
                continue;
            }
            if pack.as_ref().is_some_and(|p| p.config.id_locations.iter().any(|id| id.address.0 == addr && u32::from(word) & !id.mask.0 == 0)) {
                continue;
            }
            println!("    ORG {addr:#06x}");
            if let Some(pack) = &pack {
                if addr == pack.memory.program.reset_vector.0 {
                    println!("pyxpic_reset:");
                }
                if addr == pack.memory.program.interrupt_vector.0 {
                    println!("pyxpic_interrupt:");
                }
            }
            let program_end = pack.as_ref().map_or(0x2000, |p| p.memory.program.words);
            if addr >= program_end {
                println!("    DW {word:#06x} ; zona especial: no se interpreta como instrucción");
            } else {
                println!("    {}", pyxpic_pic14::isa::pic_as_word(word));
            }
        }
        println!("END");
        return ExitCode::SUCCESS;
    }
    // rachas de direcciones consecutivas
    let mut runs: Vec<(u32, Vec<u16>)> = Vec::new();
    for (addr, word) in img.iter() {
        match runs.last_mut() {
            Some((start, words)) if *start + words.len() as u32 == addr => words.push(word),
            _ => runs.push((addr, vec![word])),
        }
    }
    println!("; {} palabras en {} bloque(s)", img.len(), runs.len());
    for (start, words) in runs {
        let zone = if start >= 0x2000 { "configuracion (no son instrucciones)" } else { "programa" };
        println!("; --- {zone}, desde {start:#06x} ---");
        if start >= 0x2000 {
            for (i, w) in words.iter().enumerate() {
                println!("{:04X}: {:04X}  CONFIG", start + i as u32, w);
            }
        } else {
            print!("{}", disassemble(&words, start));
        }
    }
    ExitCode::SUCCESS
}

fn device(args: &[String]) -> ExitCode {
    if args.first().map(String::as_str) == Some("from-dfp") {
        return dfp::from_dfp(&args[1..]);
    }
    let (Some("validate"), Some(dir), None) = (args.first().map(String::as_str), args.get(1), args.get(2)) else {
        return usage();
    };
    match load_pack(dir) {
        Ok(p) => {
            println!(
                "{dir}: ok ({}, {}-bit, {} palabras de programa, {} B de RAM, {} pines de E/S)",
                p.device.name, p.device.cpu.data_bits, p.memory.program.words, p.memory.data.ram_bytes, p.device.io_pins
            );
            ExitCode::SUCCESS
        }
        Err(code) => code,
    }
}

fn compile(cmd: &str, args: &[String]) -> ExitCode {
    let mut file = None;
    let mut device_dir = None;
    let mut devices_dir: Option<String> = None;
    let mut native = None;
    let mut max = None;
    let mut stack = None;
    let mut out_path: Option<String> = None;
    let mut listing = false;
    let mut debug = false;
    let mut emit_asm = false;
    let mut emit_elf = false;
    let mut details = false;
    let mut timing = false;
    let mut optimize = true;
    let mut json = false;
    let mut settings: Vec<(String, String)> = Vec::new();
    let mut project_arg: Option<String> = None;
    let mut target_arg: Option<String> = None;
    let mut lang_arg: Option<String> = None;
    let mut c_args = c::CArgs::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" => out_path = it.next().cloned(),
            "--project" => project_arg = it.next().cloned(),
            "--lang" => lang_arg = it.next().cloned(),
            "--target" => target_arg = it.next().cloned(),
            "--listing" => listing = true,
            "--debug" => debug = true,
            "--details" => details = true,
            "--emit" => match it.next().map(String::as_str) {
                Some("asm") => emit_asm = true,
                Some("elf") => emit_elf = true,
                _ => {
                    eprintln!("--emit solo admite 'asm' o 'elf'");
                    return ExitCode::from(2);
                }
            },
            "--timing" => timing = true,
            "--no-opt" => optimize = false,
            "--format" => match it.next().map(String::as_str) {
                Some("json") => json = true,
                Some("text") => json = false,
                _ => {
                    eprintln!("--format es 'text' o 'json'");
                    return ExitCode::from(2);
                }
            },
            "--device" => device_dir = it.next().cloned(),
            "--devices-dir" => devices_dir = it.next().cloned(),
            "--native-bits" => native = it.next().and_then(|v| v.parse::<u32>().ok()),
            "--max-int-bits" => max = it.next().and_then(|v| v.parse::<u32>().ok()),
            "--stack-levels" => stack = it.next().and_then(|v| v.parse::<u32>().ok()),
            // --config WDTE=ON,FOSC=XT (se puede repetir)
            "--config" => {
                let Some(v) = it.next() else { return usage() };
                for part in v.split(',') {
                    match part.split_once('=') {
                        Some((n, val)) => settings.push((n.trim().to_string(), val.trim().to_string())),
                        None => {
                            eprintln!("--config {part}: se escribe AJUSTE=VALOR (p. ej. WDTE=ON)");
                            return ExitCode::from(2);
                        }
                    }
                }
            }
            "--pretty" => c_args.pretty = true,
            s if s.starts_with("--") => return usage(),
            "-c" => c_args.object = true,
            s if s.starts_with("-mcpu=") => c_args.mcpu = Some(s["-mcpu=".len()..].to_string()),
            s if s.starts_with("-I") || s.starts_with("-D") => {
                let value = if s.len() > 2 { Some(s[2..].to_string()) } else { it.next().cloned() };
                let Some(value) = value else { return usage() };
                if s.starts_with("-I") {
                    c_args.include_dirs.push(PathBuf::from(value));
                } else {
                    c_args.defines.push(value);
                }
            }
            _ if file.is_none() => file = Some(a.clone()),
            _ if file.as_deref().is_some_and(c::is_c_source) && c::is_c_source(a) => c_args.extra.push(a.clone()),
            _ => return usage(),
        }
    }
    // pyxpic.toml: el proyecto (el mas cercano al programa o a la carpeta actual) y su perfil de destino (docs/proyecto.md)
    let loaded = match &project_arg {
        Some(f) => Some(PathBuf::from(f)),
        None => project::find(&file.as_deref().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))),
    };
    let project = match loaded.map(|f| project::load(&f)) {
        Some(Ok(p)) => Some(p),
        Some(Err(e)) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
        None => None,
    };
    if target_arg.is_some() && project.is_none() {
        eprintln!("--target necesita un pyxpic.toml (se busca desde la carpeta del programa hacia arriba; o indica --project <archivo>)");
        return ExitCode::from(2);
    }
    let profile = match project.as_ref().map(|p| p.target(target_arg.as_deref())) {
        Some(Ok(t)) => t,
        Some(Err(e)) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
        None => None,
    };
    let Some(file) = file.or_else(|| project.as_ref().and_then(|p| p.main.as_ref()).map(|m| m.to_string_lossy().into_owned())) else { return usage() };
    if devices_dir.is_none() {
        devices_dir = project.as_ref().and_then(|p| p.devices_dir.as_ref()).map(|d| d.to_string_lossy().into_owned());
    }
    let cli_settings: std::collections::BTreeSet<String> = settings.iter().map(|(n, _)| n.clone()).collect();
    if let Some((_, t)) = &profile {
        // la linea de comandos manda sobre el perfil
        let asked: std::collections::BTreeSet<String> = settings.iter().map(|(n, _)| n.clone()).collect();
        let mut merged: Vec<(String, String)> = t.config.iter().filter(|(n, _)| !asked.contains(n)).cloned().collect();
        merged.extend(std::mem::take(&mut settings));
        settings = merged;
        if out_path.is_none() {
            out_path = t.output.as_ref().map(|o| o.to_string_lossy().into_owned());
        }
    }
    if is_asm_source(&file) {
        return compile_asm_project(
            cmd,
            &file,
            project.as_ref(),
            profile.as_ref(),
            device_dir.as_deref(),
            devices_dir.as_deref(),
            c_args.mcpu.as_deref(),
            out_path.as_deref(),
            listing,
            debug,
            emit_elf,
            settings,
        );
    }
    if c::is_c_source(&file) {
        // un proyecto con `sources`: los demas .c se compilan y enlazan con el principal
        if let Some(p) = &project {
            let same = |a: &Path, b: &str| std::fs::canonicalize(a).ok().zip(std::fs::canonicalize(b).ok()).is_some_and(|(x, y)| x == y);
            let sources = p.source_files();
            if p.main.as_deref().is_some_and(|m| same(m, &file)) || sources.iter().any(|s| same(s, &file)) {
                let mut all: Vec<String> = p.main.iter().chain(&sources).map(|f| f.to_string_lossy().into_owned()).filter(|f| c::is_c_source(f)).collect();
                all.retain(|f| !same(Path::new(f), &file));
                for f in all {
                    if !c_args.extra.contains(&f) {
                        c_args.extra.push(f);
                    }
                }
            }
        }
        c_args.device_dir = device_dir;
        c_args.devices_dir = devices_dir;
        c_args.profile_device = profile.as_ref().and_then(|(_, t)| t.device.clone());
        c_args.settings = settings;
        c_args.out_path = out_path;
        c_args.listing = listing;
        c_args.timing = timing;
        c_args.optimize = optimize;
        c_args.json = json;
        c_args.debug = debug || emit_elf;
        c_args.emit_elf = emit_elf;
        c_args.keep_debug = debug;
        return c::compile(cmd, &file, c_args);
    }
    if c_args.mcpu.is_some() || !c_args.include_dirs.is_empty() || !c_args.defines.is_empty() {
        eprintln!("-mcpu, -I y -D solo valen con un archivo .c");
        return ExitCode::from(2);
    }
    // `-` lee el programa de la entrada estandar (la extension de VS Code revisa lo que se escribe, sin guardar)
    let src = if file == "-" {
        let mut text = String::new();
        if std::io::Read::read_to_string(&mut std::io::stdin(), &mut text).is_err() {
            eprintln!("no se pudo leer la entrada estandar");
            return ExitCode::from(2);
        }
        text
    } else {
        match std::fs::read_to_string(&file) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("no se pudo leer '{file}': {e}");
                return ExitCode::from(2);
            }
        }
    };

    // El dispositivo lo declara el propio programa (`from pyxpic.device import PIC16F887`);
    // `--device` solo fuerza un pack concreto y el analisis comprueba que coincida con la declaracion.
    let lang = match lang_arg.as_deref() {
        Some("bas" | "basic") => pyxpic_frontend::Language::Basic,
        Some("py" | "python") => pyxpic_frontend::Language::Python,
        Some(other) => {
            eprintln!("--lang es 'py' o 'bas', no '{other}'");
            return ExitCode::from(2);
        }
        None => pyxpic_frontend::Language::from_path(&file),
    };
    let declared = pyxpic_frontend::declared_device_in(lang, &src);
    // `#pragma config` del fuente: manda sobre el perfil, y `--config` sobre el
    for (name, value) in pyxpic_frontend::pragma::scan(&src, &mut Default::default()).config {
        match settings.iter().position(|(n, _)| *n == name) {
            Some(i) if !cli_settings.contains(&name) => settings[i].1 = value,
            Some(_) => {}
            None => settings.push((name, value)),
        }
    }
    // el fuente manda: si declara un dispositivo y el perfil pide otro, es un error; si no declara ninguno, vale el del perfil
    let profile_device = profile.as_ref().and_then(|(_, t)| t.device.clone());
    if let (Some(d), Some(pd), Some((tn, _)), Some(pj)) = (&declared, &profile_device, &profile, &project) {
        if !d.eq_ignore_ascii_case(pd) {
            eprintln!(
                "{file}: error: el programa declara 'from pyxpic.device import {d}' y el perfil '{tn}' de {} pide {pd}: quita una de las dos declaraciones o elige otro perfil con --target",
                pj.file.display()
            );
            return ExitCode::from(1);
        }
    }
    let device_name = declared.clone().or(profile_device);
    let pack = match (&device_dir, &device_name) {
        (Some(dir), _) => match load_pack(dir) {
            Ok(p) => Some(p),
            Err(code) => return code,
        },
        (None, Some(name)) => match find_pack(name, devices_dir.as_deref()) {
            Ok(p) => Some(p),
            Err(code) => return code,
        },
        (None, None) => None,
    };
    let mut target = pack.as_ref().map(DevicePack::target_profile).unwrap_or_else(TargetProfile::generic);
    if let Some(n) = native {
        target.native_bits = n;
    }
    if let Some(m) = max {
        target.max_int_bits = m;
    }
    if let Some(s) = stack {
        target.stack_levels = Some(s);
    }
    // el reloj del perfil: se valida con las mismas reglas que en el fuente y solo vale si el programa no declara el suyo
    let mut profile_clock = None;
    if let (Some((tn, t)), Some(pj)) = (&profile, &project) {
        if let Some(text) = &t.clock {
            match pyxpic_frontend::parse_clock(text, &target) {
                Ok(c) => profile_clock = Some(c),
                Err(e) => {
                    eprint!("{e}");
                    eprintln!("{}: error: [target.{tn}] clock = \"{text}\" no es valido", pj.file.display());
                    return ExitCode::from(1);
                }
            }
        }
    }
    let source_clock = pyxpic_frontend::declares_clock_in(lang, &src);
    if let (Some(c), false) = (&profile_clock, source_clock) {
        target.project_clock = Some(c.clone());
    }

    let mut res = pyxpic_frontend::analyze_in(lang, &src, &target);
    // sin dispositivo el analisis es generico: no se sabe que pines, perifericos, registros ni limites tiene el PIC, y el mismo codigo puede
    // compilar para otro PIC que no tenga lo que el programa espera. Que falte tiene que verse en la salida, no pasar como un `ok` mudo.
    if device_name.is_none() {
        res.diagnostics.warning(
            "PYP3017",
            pyxpic_frontend::Span::new(0, 0),
            "no se declaro el dispositivo: el analisis es generico y NO comprueba que el PIC tenga los pines, perifericos, registros y limites que usa el programa; declaralo en la primera linea ('from pyxpic.device import PIC16F887') o en un perfil de pyxpic.toml",
        );
    } else if declared.is_none() {
        // el perfil lo da, pero el codigo no dice para que PIC esta escrito: el mismo fuente puede compilar para otro PIC que no tenga lo que espera
        res.diagnostics.warning(
            "PYP3018",
            pyxpic_frontend::Span::new(0, 0),
            format!("el programa no declara su dispositivo: se usa {} del perfil de pyxpic.toml; ponlo en la primera linea ('from pyxpic.device import {}') para que el codigo diga que PIC espera y se compruebe contra el perfil", device_name.as_deref().unwrap_or("?"), device_name.as_deref().unwrap_or("PIC16F887")),
        );
    }
    // `check` genera tambien el codigo (sin escribir nada): lo que solo sabe el backend (la RAM, el tamaño del programa) tiene que salir al verificar,
    // no solo al compilar. Un archivo sin `main` (solo funciones) o sin dispositivo no tiene programa que generar.
    if cmd == "check" {
        let failure = match (&res.program, &pack) {
            (Some(program), Some(pack)) if device_name.is_some() => check_backend(program, pack, &settings, optimize),
            _ => None,
        };
        if let Some(message) = failure {
            res.diagnostics.error("PYP2900", pyxpic_frontend::Span::new(0, 0), message);
        }
    }
    if json && cmd != "memory" {
        if cmd != "check" {
            eprintln!("--format json solo vale con check y memory: build e ir imprimen texto");
            return ExitCode::from(2);
        }
        // un solo documento JSON en la salida estandar, sin ninguna otra linea
        println!("{}", serde_json::to_string_pretty(&report::diagnostics_json(&file, &src, &res.diagnostics)).expect("el informe es JSON valido"));
        return if res.diagnostics.has_errors() { ExitCode::from(1) } else { ExitCode::SUCCESS };
    }
    // con `memory --format json` la salida estandar es un solo documento JSON: los avisos van a la salida de errores
    if cmd == "memory" && json {
        eprint!("{}", res.diagnostics.render(&src, &file));
    } else {
        print!("{}", res.diagnostics.render(&src, &file));
    }
    let Some(program) = res.program else { return ExitCode::from(1) };
    if let (Some(c), true, Some((tn, _))) = (&profile_clock, source_clock, &profile) {
        if program.clock_source.as_ref() != Some(c) {
            eprintln!("{file}: aviso: el perfil '{tn}' pide el reloj {} pero el programa declara el suyo: manda el programa", c.describe());
        }
    }
    if cmd == "check" {
        if res.diagnostics.has_errors() {
            return ExitCode::from(1);
        }
        println!("{file}: ok");
        return ExitCode::SUCCESS;
    }
    if (cmd == "build" || cmd == "memory") && (device_name.is_none() || pack.is_none()) {
        eprintln!("{file}: error: falta el dispositivo: declaralo en la primera linea del programa ('from pyxpic.device import PIC16F887') o en el perfil de un pyxpic.toml ([target.NOMBRE] device = \"PIC16F887\")");
        return ExitCode::from(1);
    }
    if emit_asm && (cmd != "build" || c::is_c_source(&file) || file == "-") {
        eprintln!("--emit asm solo vale con 'build' de un archivo Python o BASIC");
        return ExitCode::from(2);
    }
    // el listado con lineas del programa necesita la informacion de depuracion (aunque no se escriba el .pyxpicdbg)
    if emit_elf && (cmd != "build" || file == "-") {
        eprintln!("--emit elf solo vale con 'build' de un archivo");
        return ExitCode::from(2);
    }
    let want_debug = debug || emit_asm || emit_elf;
    let module = if want_debug {
        pyxpic_ir::lower_debug(&program, &src, &full_path(&file), optimize)
    } else if optimize {
        pyxpic_ir::lower(&program)
    } else {
        pyxpic_ir::lower_unoptimized(&program)
    };
    if let Err(errs) = pyxpic_ir::verify(&module) {
        eprintln!("error interno: la IR generada no es valida:\n  {}", errs.join("\n  "));
        return ExitCode::from(70);
    }
    if cmd == "ir" {
        print!("{}", pyxpic_ir::print(&module));
        return ExitCode::SUCCESS;
    }
    // build: IR -> instrucciones PIC14 -> Intel HEX
    let pack = pack.expect("comprobado arriba");
    if let Err(e) = clock_settings(&module, &mut settings) {
        eprintln!("{file}: error: {e}");
        return ExitCode::from(1);
    }
    if pack.device.cpu.core == "pic18" {
        if cmd != "build" || debug || emit_asm || emit_elf || listing || timing {
            eprintln!("{file}: error: para PIC18 solo hay 'build' y 'check': todavía sin memory, --debug, --listing, --timing ni --emit");
            return ExitCode::from(1);
        }
        let build = match pic18::compile(&module, &pack, &settings) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("{file}: error: {e}");
                return ExitCode::from(1);
            }
        };
        let out_path = out_path.unwrap_or_else(|| Path::new(&file).with_extension("hex").to_string_lossy().into_owned());
        if let Some(dir) = Path::new(&out_path).parent().filter(|d| !d.as_os_str().is_empty()) {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = std::fs::write(&out_path, pic18::intel_hex(&build.compiled.program, &build.config)) {
            eprintln!("no se pudo escribir '{out_path}': {e}");
            return ExitCode::from(2);
        }
        println!("Compilacion completada:");
        println!("  Archivo:       {out_path}");
        println!("  Dispositivo:   {}", pack.device.name);
        if let (Some((tn, _)), Some(pj)) = (&profile, &project) {
            println!("  Perfil:        {tn} ({})", pj.file.display());
        }
        println!("  Programa:      {} palabras", build.compiled.program.len() / 2);
        println!("  RAM:           {} bytes", build.compiled.ram_bytes);
        if let Some(hz) = build.cpu_hz {
            println!("  Reloj CPU:     {hz} Hz");
        }
        let bytes: Vec<String> = pack.config.words.iter().zip(&build.config).map(|(w, (_, v))| format!("{}={v:#04X}", w.name)).collect();
        println!("  Configuracion: {}", bytes.join(", "));
        return ExitCode::SUCCESS;
    }
    let opts = match backend_options(&pack, &settings).map(|mut o| {
        o.debug = want_debug;
        o
    }) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{file}: error: {e}");
            return ExitCode::from(1);
        }
    };
    let compiled = match pyxpic_pic14::compile(&module, &opts) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{file}: error: {e}");
            return ExitCode::from(1);
        }
    };
    let zone = (pack.config.space.start.0, pack.config.space.end.0);
    if let Err(e) = compiled.image.check_bounds(pack.memory.program.words, zone) {
        eprintln!("{file}: error interno: {e}");
        return ExitCode::from(70);
    }
    if cmd == "memory" {
        return memory::run(&memory::Inputs { file: &file, compiled: &compiled, program: &program, pack: &pack, opts: &opts, details }, json);
    }
    let out_path = out_path.unwrap_or_else(|| Path::new(&file).with_extension("hex").to_string_lossy().into_owned());
    // la carpeta de salida de un perfil (output = "build/x.hex") se crea si falta
    if let Some(dir) = Path::new(&out_path).parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::write(&out_path, compiled.image.to_intel_hex(16)) {
        eprintln!("no se pudo escribir '{out_path}': {e}");
        return ExitCode::from(2);
    }
    if debug || emit_elf {
        if let Err(e) = debugfile::write(&out_path, &pack.device.name, module.clock_hz, &compiled) {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    }
    if emit_elf {
        match elf::write_for(&out_path, debug) {
            Ok(path) => println!("{path}: objeto ELF"),
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
        }
    }
    if emit_asm {
        match emitasm::emit(&file, &src, &compiled, &pack) {
            Ok(text) => {
                let path = Path::new(&out_path).with_extension("s");
                if let Err(e) = std::fs::write(&path, text) {
                    eprintln!("no se pudo escribir '{}': {e}", path.display());
                    return ExitCode::from(2);
                }
                println!("Ensamblador:     {}", path.display());
            }
            Err(e) => {
                eprintln!("{file}: {e}");
                return ExitCode::from(70);
            }
        }
    }
    if listing {
        print!("{}", compiled.listing);
    }
    if timing {
        print_timing(&compiled.timing);
        if let Some(u) = &compiled.uart {
            let modo = match (u.brg16, u.brgh) {
                (false, false) => "8 bits, BRGH = 0",
                (false, true) => "8 bits, BRGH = 1",
                (true, false) => "16 bits, BRGH = 0",
                (true, true) => "16 bits, BRGH = 1",
            };
            println!("uart: {} baudios pedidos -> {:.1} ({:+.2} %), generador de {modo}, SPBRG = {} a {} Hz", u.baud, u.achieved, u.error_pct, u.n, u.fosc_hz);
        }
    }
    let cfg_text = {
        let names: Vec<String> = pack.config.words.iter().zip(&opts.config).map(|(w, (_, v))| format!("{}={v:#06X}", w.name)).collect();
        let asked = settings.len() - module.clock_source.is_some() as usize;
        let how = match (&module.clock_source, asked) {
            (None, 0) => "por defecto del pack: INTOSCIO, WDT apagado, MCLR interno".to_string(),
            (None, n) => format!("{n} ajuste(s) pedidos"),
            (Some(cs), 0) => format!("FOSC = {} por Clock", cs.fosc),
            (Some(cs), n) => format!("FOSC = {} por Clock y {n} ajuste(s) pedidos", cs.fosc),
        };
        format!("{} ({how})", names.join(", "))
    };
    println!("Compilacion completada:");
    println!("  Archivo:       {out_path}");
    println!("  Dispositivo:   {}", pack.device.name);
    if let (Some((tn, _)), Some(pj)) = (&profile, &project) {
        println!("  Perfil:        {tn} ({})", pj.file.display());
    }
    println!("  Programa:      {} palabras", compiled.flash_words);
    let banks: Vec<String> = compiled.ram_by_bank.iter().enumerate().filter(|(_, n)| **n > 0).map(|(b, n)| format!("banco {b}: {n}")).collect();
    let detail = if compiled.ram_by_bank[0] == compiled.ram_bytes { "banco 0".to_string() } else { banks.join(", ") };
    println!("  RAM:           {} bytes ({detail})", compiled.ram_bytes);
    if let Some(hz) = module.clock_hz {
        let source = if module.clock_defaulted { "por defecto" } else { "declarado" };
        println!("  Reloj:         {hz} Hz ({source})");
    }
    if let Some(cs) = &module.clock_source {
        println!("  Oscilador:     {}", cs.describe_for(pack.registers.get("OSCCON").is_some()));
    }
    println!("  Configuracion: {cfg_text}");
    ExitCode::SUCCESS
}

fn is_asm_source(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("s") || e.eq_ignore_ascii_case("asm"))
}

/// Ensambla un proyecto ASM: `main` y sus `sources` se convierten en una unidad PIC-AS.
/// No intenta mezclar C y ASM: el enlace de objetos C y psect de PIC-AS necesita un ABI común.
#[allow(clippy::too_many_arguments)]
fn compile_asm_project(
    cmd: &str,
    file: &str,
    project: Option<&project::Project>,
    profile: Option<&(String, project::Target)>,
    device_dir: Option<&str>,
    devices_dir: Option<&str>,
    cpu: Option<&str>,
    out_arg: Option<&str>,
    listing: bool,
    debug: bool,
    emit_elf: bool,
    cli_settings: Vec<(String, String)>,
) -> ExitCode {
    if emit_elf && cmd != "build" {
        eprintln!("--emit elf solo vale con build");
        return ExitCode::from(2);
    }
    let same = |a: &Path, b: &str| std::fs::canonicalize(a).ok().zip(std::fs::canonicalize(b).ok()).is_some_and(|(x, y)| x == y);
    let mut files = vec![PathBuf::from(file)];
    if let Some(p) = project {
        let sources = p.source_files();
        if p.main.as_deref().is_some_and(|m| same(m, file)) || sources.iter().any(|s| same(s, file)) {
            files = p.main.iter().chain(&sources).filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("s") || e.eq_ignore_ascii_case("asm"))).cloned().collect();
            if files.is_empty() {
                eprintln!("{}: el proyecto no tiene fuentes ASM (.s/.asm)", p.file.display());
                return ExitCode::from(2);
            }
        }
    }
    let mut source = String::new();
    for f in &files {
        match std::fs::read_to_string(f) {
            Ok(s) => {
                source.push_str(&format!("\n; --- {} ---\n", f.display()));
                source.push_str(&s);
                source.push('\n');
            }
            Err(e) => {
                eprintln!("no se pudo leer '{}': {e}", f.display());
                return ExitCode::from(2);
            }
        }
    }
    let profile_device = profile.and_then(|(_, t)| t.device.as_deref());
    let declared = cpu.map(str::to_string).or_else(|| pyxpic_pic14::declared_processor(&source).map(|n| pic_name(&n)));
    let name = declared.or_else(|| profile_device.map(pic_name));
    let pack = match device_dir {
        Some(dir) => match load_pack(dir) {
            Ok(p) => p,
            Err(code) => return code,
        },
        None => match name.as_deref() {
            Some(n) => match find_pack(n, devices_dir) {
                Ok(p) => p,
                Err(code) => return code,
            },
            None => {
                eprintln!("no se sabe el dispositivo ASM: usa -mcpu=16F887, PROCESSOR o [target] device");
                return ExitCode::from(2);
            }
        },
    };
    if let Some((_, t)) = profile {
        if let Some(d) = &t.device {
            let declared = pyxpic_pic14::declared_processor(&source).map(|n| pic_name(&n));
            if declared.as_deref().is_some_and(|n| !n.eq_ignore_ascii_case(d)) {
                eprintln!("{file}: el PROCESSOR del programa no coincide con el dispositivo del perfil");
                return ExitCode::from(1);
            }
        }
    }
    let mut prefix = String::new();
    if pyxpic_pic14::declared_processor(&source).is_none() {
        prefix.push_str(&format!("PROCESSOR {}\n", pack.device.name));
    }
    let mut settings = profile.map(|(_, t)| t.config.clone()).unwrap_or_default();
    settings.extend(cli_settings);
    if let Some((_, t)) = profile {
        if let Some(clock) = &t.clock {
            match pyxpic_frontend::parse_clock(clock, &pack.target_profile()) {
                Ok(c) => prefix.push_str(&format!("CONFIG FOSC = {}\n", c.fosc)),
                Err(e) => {
                    eprintln!("[target] clock = \"{clock}\": {e}");
                    return ExitCode::from(1);
                }
            }
        }
    }
    for (n, v) in settings {
        prefix.push_str(&format!("CONFIG {n} = {v}\n"));
    }
    source = prefix + &source;
    let env = pyxpic_pic14::AsmEnv::from_pack(&pack);
    let assembled = match pyxpic_pic14::assemble_with(&source, &env) {
        Ok(a) => a,
        Err(errors) => {
            eprint!("{}", pyxpic_pic14::render_errors(&errors, file));
            return ExitCode::from(1);
        }
    };
    if cmd == "check" {
        println!("{file}: ok");
        return ExitCode::SUCCESS;
    }
    let out_path = out_arg.map(PathBuf::from).or_else(|| profile.and_then(|(_, t)| t.output.clone())).unwrap_or_else(|| Path::new(file).with_extension("hex"));
    if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        if let Err(e) = std::fs::create_dir_all(parent) {
            eprintln!("no se pudo crear la carpeta de salida '{}': {e}", parent.display());
            return ExitCode::from(2);
        }
    }
    if let Err(e) = std::fs::write(&out_path, assembled.image.to_intel_hex(16)) {
        eprintln!("no se pudo escribir '{}': {e}", out_path.display());
        return ExitCode::from(2);
    }
    if listing {
        print!("{}", assembled.listing);
    }
    if debug {
        if let Err(e) = debugfile::write_assembly(&out_path.to_string_lossy(), &pack.device.name, &full_path(file), &assembled) {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    }
    if emit_elf {
        match elf::write_for(&out_path.to_string_lossy(), debug) {
            Ok(path) => println!("{path}: objeto ELF"),
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
        }
    }
    println!("{}: {} palabras", out_path.display(), assembled.image.len());
    ExitCode::SUCCESS
}
