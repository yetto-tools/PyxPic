//! C y ensamblador PIC-AS con las herramientas de Microchip instaladas en el equipo: `xc8-cc` y `pic-as` (y `pic-objdump`).
//!
//! PyxPic no compila C ni ensamblador por su cuenta: localiza la instalacion de XC8 y el Device Family Pack del PIC, ejecuta la herramienta
//! y muestra su salida tal cual. Solo Python y BASIC se compilan con PyxPic. El mismo orden de busqueda que la extension de VS Code
//! (`vscode-pyxpic/xc8.js`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

pub const DOWNLOAD: &str = "https://www.microchip.com/mplab/compilers";

/// Las herramientas de una instalacion de XC8.
#[derive(Debug, Clone)]
pub struct Tools {
    pub xc8cc: PathBuf,
    pub pic_as: PathBuf,
    pub objdump: Option<PathBuf>,
}

fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)
}

/// Las cifras de un nombre (`v4.00` -> 4, 0; `1.9.176` -> 1, 9, 176) para ordenar las versiones.
fn version_key(name: &str) -> Vec<u64> {
    name.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).filter_map(|s| s.parse().ok()).collect()
}

/// Los nombres de lo que hay en `base`, de la version mas nueva a la mas vieja.
fn versions(base: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(base).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    names.sort_by(|a, b| version_key(b).cmp(&version_key(a)).then_with(|| a.cmp(b)));
    names
}

fn program_files() -> Vec<PathBuf> {
    ["ProgramFiles", "ProgramFiles(x86)"].iter().filter_map(|k| std::env::var_os(k)).map(PathBuf::from).collect()
}

/// `xc8-cc`, `pic-as` y `pic-objdump`: la carpeta de `PYXPIC_XC8`, el PATH o la instalacion habitual (la version mas nueva).
pub fn find_tools() -> Result<Tools, String> {
    let mut roots: Vec<PathBuf> = Vec::new();
    // lo que el usuario indica manda: si no es una instalacion de XC8 se dice, en vez de usar otra
    if let Some(r) = std::env::var_os("PYXPIC_XC8").filter(|v| !v.is_empty()) {
        let root = PathBuf::from(r);
        return tools_in(&root).ok_or_else(|| {
            format!(
                "PYXPIC_XC8 ({}) no es una instalacion de XC8: falta bin/xc8-cc o pic-as/bin/pic-as. Indica la carpeta de la version (por ejemplo C:\\Program Files\\Microchip\\xc8\\v4.00)",
                root.display()
            )
        });
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            if dir.join(exe("xc8-cc")).is_file() {
                roots.extend(dir.parent().map(Path::to_path_buf));
            }
        }
    }
    let mut bases: Vec<PathBuf> = program_files().into_iter().map(|p| p.join("Microchip").join("xc8")).collect();
    bases.extend(["/opt/microchip/xc8", "/Applications/microchip/xc8"].map(PathBuf::from));
    for base in bases {
        roots.extend(versions(&base).into_iter().map(|v| base.join(v)));
    }
    if let Some(tools) = roots.iter().find_map(|r| tools_in(r)) {
        return Ok(tools);
    }
    Err(format!(
        "no se encuentra XC8: el C y el ensamblador PIC-AS se compilan con xc8-cc y pic-as de Microchip, que PyxPic no incluye ({DOWNLOAD}). Si ya esta instalado, indica su carpeta con la variable PYXPIC_XC8 (por ejemplo C:\\Program Files\\Microchip\\xc8\\v4.00)"
    ))
}

/// Las herramientas de la instalacion de XC8 que hay en `root` (la carpeta de una version, con `bin/` y `pic-as/`).
fn tools_in(root: &Path) -> Option<Tools> {
    let xc8cc = root.join("bin").join(exe("xc8-cc"));
    let pic_as = root.join("pic-as").join("bin").join(exe("pic-as"));
    if !(xc8cc.is_file() && pic_as.is_file()) {
        return None;
    }
    let objdump = Some(root.join("bin").join(exe("pic-objdump"))).filter(|p| p.is_file());
    Some(Tools { xc8cc, pic_as, objdump })
}

/// `16f887`, `PIC16F887` -> `16F887`.
pub fn chip_name(text: &str) -> Option<String> {
    let t = text.trim();
    let t = t.strip_prefix("PIC").or_else(|| t.strip_prefix("pic")).unwrap_or(t);
    let upper = t.to_ascii_uppercase();
    let rest = upper.strip_prefix("1")?;
    let ok = rest.chars().next().is_some_and(|c| "0268".contains(c)) && upper.len() > 3 && upper.chars().all(|c| c.is_ascii_alphanumeric());
    ok.then_some(upper)
}

/// El nombre de la familia del Device Family Pack de un PIC (para probar primero el `.atpack` que toca).
fn dfp_family(device: &str) -> &'static str {
    let n = device.to_ascii_uppercase();
    let digits_after = |p: usize| n.chars().nth(p).is_some_and(|c| c.is_ascii_digit());
    let f1xxx = n.len() > 4 && (n.starts_with("12F1") || n.starts_with("16F1") || n.starts_with("12LF1") || n.starts_with("16LF1"));
    if (n.starts_with("10F") || n.starts_with("12F")) && !f1xxx && digits_after(3) {
        "PIC10-12Fxxx_DFP"
    } else if f1xxx {
        "PIC12-16F1xxx_DFP"
    } else if n.starts_with("12C") || n.starts_with("16C") {
        "PIC12-16Cxxx_DFP"
    } else if n.starts_with("16") {
        "PIC16Fxxx_DFP"
    } else if n.starts_with("18F") && n.contains('K') {
        "PIC18F-K_DFP"
    } else if n.starts_with("18") {
        "PIC18Fxxxx_DFP"
    } else {
        "PIC16Fxxx_DFP"
    }
}

fn knows(dfp: &Path, device: &str) -> bool {
    dfp.join("pic").join("include").join("proc").join(format!("pic{}.h", device.to_ascii_lowercase())).is_file()
}

/// La carpeta `xc8` de un pack instalado que conoce el chip, dentro de `base` (`<familia>_DFP/<version>/xc8`), el mas nuevo primero.
fn inside(base: &Path, device: &str) -> Option<PathBuf> {
    for family in versions(base).into_iter().filter(|n| n.ends_with("_DFP")) {
        for version in versions(&base.join(&family)) {
            let dfp = base.join(&family).join(version).join("xc8");
            if knows(&dfp, device) {
                return Some(dfp);
            }
        }
    }
    None
}

fn cache_dir() -> PathBuf {
    std::env::var_os("PYXPIC_CACHE").map(PathBuf::from).or_else(|| home().map(|h| h.join(".pyxpic").join("cache"))).unwrap_or_else(|| PathBuf::from(".pyxpic-cache"))
}

/// Extrae la carpeta `xc8/` de un `.atpack` (un ZIP) si conoce el chip, una sola vez, y devuelve la carpeta `xc8` extraida.
fn extract(atpack: &Path, device: &str) -> Option<PathBuf> {
    let stem = atpack.file_stem()?.to_string_lossy().into_owned();
    let dest = cache_dir().join("dfp").join(&stem);
    let xc8 = dest.join("xc8");
    let done = dest.join(".pyxpic-listo");
    if done.is_file() && knows(&xc8, device) {
        return Some(xc8);
    }
    let mut zip = zip::ZipArchive::new(fs::File::open(atpack).ok()?).ok()?;
    zip.by_name(&format!("xc8/pic/include/proc/pic{}.h", device.to_ascii_lowercase())).ok()?;
    let _ = fs::remove_dir_all(&dest);
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).ok()?;
        let name = entry.name().ok()?.replace('\\', "/");
        if !name.starts_with("xc8/") || name.split('/').any(|p| p == "..") {
            continue;
        }
        let target = dest.join(&name);
        if entry.is_dir() {
            fs::create_dir_all(&target).ok()?;
        } else {
            fs::create_dir_all(target.parent()?).ok()?;
            let mut out = fs::File::create(&target).ok()?;
            std::io::copy(&mut entry, &mut out).ok()?;
        }
    }
    fs::write(&done, "").ok()?;
    knows(&xc8, device).then_some(xc8)
}

/// La carpeta `xc8` del Device Family Pack que conoce el chip: `PYXPIC_DFP` (un `.atpack`, la carpeta `xc8`, la de una version o una que contenga
/// varios), los packs instalados de `~/.mchp_packs` y de MPLAB X, y los `.atpack` sueltos de `~/.mchp_packs` (se extraen una vez).
pub fn find_dfp(device: &str) -> Result<PathBuf, String> {
    if let Some(configured) = std::env::var_os("PYXPIC_DFP").filter(|v| !v.is_empty()).map(PathBuf::from) {
        if configured.extension().is_some_and(|e| e.eq_ignore_ascii_case("atpack")) {
            if let Some(d) = extract(&configured, device) {
                return Ok(d);
            }
        } else if let Some(d) = [configured.clone(), configured.join("xc8")].into_iter().find(|d| knows(d, device)).or_else(|| inside(&configured, device)) {
            return Ok(d);
        } else {
            let found = versions(&configured).into_iter().filter(|n| n.to_ascii_lowercase().ends_with(".atpack")).find_map(|n| extract(&configured.join(n), device));
            if let Some(d) = found {
                return Ok(d);
            }
        }
    }
    let mut packs: Vec<PathBuf> = home().map(|h| vec![h.join(".mchp_packs").join("Microchip")]).unwrap_or_default();
    for root in program_files().into_iter().map(|p| p.join("Microchip").join("MPLABX")) {
        packs.extend(versions(&root).into_iter().map(|v| root.join(v).join("packs").join("Microchip")));
    }
    if let Some(d) = packs.iter().find_map(|b| inside(b, device)) {
        return Ok(d);
    }
    if let Some(folder) = home().map(|h| h.join(".mchp_packs")) {
        let family = dfp_family(device);
        let all: Vec<String> = versions(&folder).into_iter().filter(|n| n.to_ascii_lowercase().ends_with(".atpack") && !n.contains(" (")).collect();
        let ordered = all.iter().filter(|n| n.contains(&format!("{family}."))).chain(all.iter().filter(|n| !n.contains(&format!("{family}."))));
        if let Some(d) = ordered.into_iter().find_map(|n| extract(&folder.join(n), device)) {
            return Ok(d);
        }
    }
    Err(format!(
        "no se encuentra un Device Family Pack de Microchip que conozca el PIC{device}: instala el de su familia desde MPLAB X o descarga el .atpack (https://packs.download.microchip.com) y dejalo en ~/.mchp_packs, o indica su ruta con la variable PYXPIC_DFP"
    ))
}

/// El PIC que declara el fuente: `PROCESSOR 16F887` en ensamblador, `// PIC: 16F887` en C.
pub fn declared_device(source: &str, asm: bool) -> Option<String> {
    if asm {
        return source.lines().find_map(|l| {
            let mut w = l.split_whitespace();
            w.next().filter(|x| x.eq_ignore_ascii_case("PROCESSOR")).and_then(|_| w.next()).and_then(chip_name)
        });
    }
    source.lines().take(40).find_map(|l| {
        let rest = l.trim().strip_prefix("//").or_else(|| l.trim().strip_prefix("/*"))?.trim().strip_prefix("PIC:")?;
        rest.split_whitespace().next().and_then(chip_name)
    })
}

/// Las opciones del enlazador que piden los psect habituales: sin ellas el codigo no queda en el vector de reset.
pub fn linker_options(source: &str) -> Vec<String> {
    let psect = |names: &[&str]| -> Option<String> {
        source.lines().find_map(|l| {
            let t = l.trim_start();
            let rest = t.get(..5).filter(|p| p.eq_ignore_ascii_case("PSECT"))?;
            let _ = rest;
            let after = t[5..].trim_start();
            let name: String = after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            let flags = &after[name.len()..];
            let absolute = flags.split(';').next().unwrap_or("").split(',').any(|f| f.trim().eq_ignore_ascii_case("abs"));
            (names.iter().any(|n| n.eq_ignore_ascii_case(&name)) && !absolute).then_some(name)
        })
    };
    let mut options = Vec::new();
    if let Some(n) = psect(&["resetVec", "reset_vec"]) {
        options.push(format!("-Wl,-p{n}=0h"));
    }
    if let Some(n) = psect(&["intEntry", "isrVec", "interrupt_vec"]) {
        options.push(format!("-Wl,-p{n}=4h"));
    }
    options
}

/// Lo que dejo una herramienta.
pub struct Run {
    pub ok: bool,
    /// Su salida (la normal y la de errores).
    pub output: String,
}

/// Ejecuta `exe` en `cwd`. Con `show` muestra su salida (la de errores por la de errores). `ok` es que termino bien.
pub fn run(exe: &Path, args: &[String], cwd: &Path, show: bool) -> Result<Run, String> {
    let out = Command::new(exe).args(args).current_dir(cwd).output().map_err(|e| format!("no se pudo ejecutar {}: {e}", exe.display()))?;
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned());
    if show {
        print!("{stdout}");
        eprint!("{stderr}");
    }
    Ok(Run { ok: out.status.success(), output: format!("{stdout}{stderr}") })
}

/// Una compilacion con XC8.
pub struct Job<'a> {
    /// Los archivos fuente (`.c`, `.s`, `.S`, `.asm`) u objetos (`.p1`).
    pub files: &'a [PathBuf],
    pub device: &'a str,
    pub includes: &'a [PathBuf],
    pub defines: &'a [String],
    /// Opciones para la herramienta tal cual (`-O2`, `-Wl,-pcode=100h`...).
    pub extra: &'a [String],
    /// `-c`: solo compilar a un objeto `.p1`.
    pub object: bool,
    /// `-E`: solo el preprocesador.
    pub preprocess: bool,
    pub map: bool,
    pub listing: bool,
    /// No mostrar la salida de la herramienta (la devuelve `Built::output`).
    pub quiet: bool,
}

pub fn is_asm(file: &Path) -> bool {
    file.extension().is_some_and(|e| ["s", "asm"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Donde van los intermedios: `build/xc8/<archivo>` junto al primer fuente.
fn work_dir(first: &Path) -> PathBuf {
    let name: String = first.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    first.parent().map(Path::to_path_buf).filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| PathBuf::from(".")).join("build").join("xc8").join(name)
}

/// Lo que produjo una compilacion: los archivos estan en `work` como `<stem>.hex`, `.elf`, `.map`, `.lst`, `.p1`, `.i`.
pub struct Built {
    pub work: PathBuf,
    pub stem: String,
}

/// Por que no se compilo: el codigo de salida y lo que dijo la herramienta (vacio si no llego a ejecutarse).
pub struct Failure {
    pub code: ExitCode,
    pub output: String,
}

/// Compila con `xc8-cc` (C y objetos) o `pic-as` (ensamblador). La salida de la herramienta se muestra tal cual (salvo con `quiet`).
pub fn compile(job: &Job) -> Result<Built, Failure> {
    let fail = |m: String| {
        eprintln!("{m}");
        Failure { code: ExitCode::from(2), output: m }
    };
    let Some(first) = job.files.first() else { return Err(fail("falta el archivo".into())) };
    let first = fs::canonicalize(first).map_err(|e| fail(format!("{}: {e}", first.display())))?;
    let tools = find_tools().map_err(fail)?;
    let dfp = find_dfp(job.device).map_err(fail)?;
    let work = work_dir(&first);
    fs::create_dir_all(&work).map_err(|e| fail(format!("no se pudo crear {}: {e}", work.display())))?;
    let stem = first.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "salida".into());
    let mut files = Vec::new();
    for f in job.files {
        files.push(fs::canonicalize(f).map_err(|e| fail(format!("{}: {e}", f.display())))?.to_string_lossy().trim_start_matches(r"\\?\").to_string());
    }
    let asm = is_asm(&first);
    let mut args = vec![format!("-mcpu={}", job.device), format!("-mdfp={}", dfp.display())];
    for i in job.includes {
        args.push(format!("-I{}", i.display()));
    }
    for d in job.defines {
        args.push(format!("-D{d}"));
    }
    if asm {
        // solo `.S` en mayuscula pasa por el preprocesador sin pedirlo (hace falta para `#include <xc.inc>`)
        if !first.extension().is_some_and(|e| e == "S") {
            args.push("-xassembler-with-cpp".into());
        }
        if let Ok(text) = fs::read_to_string(&first) {
            // las deducidas de los PSECT no se repiten si el usuario ya dio el origen de ese psect (`-Wl,-presetVec=0h`)
            let given: Vec<String> = job.extra.iter().filter(|o| o.starts_with("-Wl,")).flat_map(|o| o[4..].split(',').map(str::to_ascii_lowercase).collect::<Vec<_>>()).collect();
            args.extend(linker_options(&text).into_iter().filter(|o| {
                let name = o["-Wl,-p".len()..].split('=').next().unwrap_or("").to_ascii_lowercase();
                !given.iter().any(|g| g.strip_prefix("-p").is_some_and(|rest| rest.split('=').next() == Some(name.as_str())))
            }));
        }
    }
    if job.map {
        args.push(format!("-Wl,-Map={stem}.map"));
    }
    if job.listing {
        args.push(format!("-Wa,-a={stem}.lst"));
    }
    args.extend(job.extra.iter().cloned());
    let output = if job.object {
        args.push("-c".into());
        format!("{stem}.p1")
    } else if job.preprocess {
        args.push("-E".into());
        format!("{stem}.i")
    } else {
        format!("{stem}.elf")
    };
    args.extend(["-o".into(), output]);
    args.extend(files);
    let tool = if asm && !job.object { &tools.pic_as } else { &tools.xc8cc };
    let run = run(tool, &args, &work, !job.quiet).map_err(fail)?;
    if run.ok {
        Ok(Built { work, stem })
    } else {
        Err(Failure { code: ExitCode::from(1), output: run.output })
    }
}

/// Los errores de XC8 de `files` (uno por linea) sin escribir nada junto al fuente: el C se compila archivo por archivo a un objeto y el
/// ensamblador como una unidad (`pyxpic project check`).
pub fn check(files: &[PathBuf], device: &str, includes: &[PathBuf], defines: &[String]) -> Vec<String> {
    let Some(first) = files.first() else { return Vec::new() };
    let asm = is_asm(first);
    let groups: Vec<&[PathBuf]> = if asm { vec![files] } else { files.chunks(1).collect() };
    let mut errors = Vec::new();
    for group in groups {
        let job = Job { files: group, device, includes, defines, extra: &[], object: !asm, preprocess: false, map: false, listing: false, quiet: true };
        if let Err(failure) = compile(&job) {
            let lines: Vec<String> = failure.output.lines().filter(|l| l.contains("error")).map(str::to_string).collect();
            if lines.is_empty() {
                errors.push(if failure.output.trim().is_empty() { format!("{}: XC8 no pudo compilar", group[0].display()) } else { failure.output.trim().to_string() });
            }
            errors.extend(lines);
        }
    }
    errors
}

/// Copia `from` a `to` creando la carpeta de destino.
pub fn copy(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(parent) = to.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| format!("no se pudo crear {}: {e}", parent.display()))?;
    }
    fs::copy(from, to).map(|_| ()).map_err(|e| format!("no se pudo escribir {}: {e}", to.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_ordered_newest_first() {
        let dir = std::env::temp_dir().join(format!("pyxpic-xc8-versions-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for v in ["v2.46", "v4.00", "v3.10", "v10.0"] {
            fs::create_dir_all(dir.join(v)).unwrap();
        }
        assert_eq!(versions(&dir), ["v10.0", "v4.00", "v3.10", "v2.46"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn chip_names_are_normalised() {
        assert_eq!(chip_name("16f887").as_deref(), Some("16F887"));
        assert_eq!(chip_name(" PIC16F887 ").as_deref(), Some("16F887"));
        assert_eq!(chip_name("12LF1840").as_deref(), Some("12LF1840"));
        assert_eq!(chip_name("hola"), None);
        assert_eq!(chip_name("PIC18F4550").as_deref(), Some("18F4550"));
    }

    #[test]
    fn the_declared_device_comes_from_the_source() {
        assert_eq!(declared_device("// PIC: 16f887\nvoid main(void){}", false).as_deref(), Some("16F887"));
        assert_eq!(declared_device("  PROCESSOR 16F628A\n", true).as_deref(), Some("16F628A"));
        assert_eq!(declared_device("void main(void){}", false), None);
    }

    #[test]
    fn linker_options_follow_the_psects() {
        let src = "PSECT resetVec,class=CODE,delta=2\nPSECT isrVec,class=CODE,delta=2\n";
        assert_eq!(linker_options(src), ["-Wl,-presetVec=0h", "-Wl,-pisrVec=4h"]);
        assert!(linker_options("PSECT resetVec,class=CODE,abs\n").is_empty());
        assert!(linker_options("PSECT code\n").is_empty());
    }

    #[test]
    fn the_dfp_family_follows_the_chip() {
        assert_eq!(dfp_family("16F887"), "PIC16Fxxx_DFP");
        assert_eq!(dfp_family("12F675"), "PIC10-12Fxxx_DFP");
        assert_eq!(dfp_family("16F1829"), "PIC12-16F1xxx_DFP");
        assert_eq!(dfp_family("18F4550"), "PIC18Fxxxx_DFP");
        assert_eq!(dfp_family("18F25K22"), "PIC18F-K_DFP");
    }
}
