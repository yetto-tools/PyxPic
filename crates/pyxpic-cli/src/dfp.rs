//! Device Packs desde los `.atpack` de Microchip: `pyxpic device from-dfp` los escribe en una carpeta y `locate_pack` los genera al vuelo (con caché)
//! cuando un PIC no tiene carpeta en `devices/`. El `.atpack` es la fuente de verdad; lo que el datasheet pone y él no, sigue en `devices/<chip>/`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pyxpic_dfp::Dfp;

/// Cambia cuando el generador cambia lo que escribe: invalida los packs de la caché.
const GENERATOR_REVISION: u32 = 1;

/// Las carpetas donde buscar `.atpack`: `$PYXPIC_DFP` (separadas como `$PATH`) o, si no está, `~/.mchp_packs`.
pub fn dfp_roots() -> Vec<PathBuf> {
    if let Some(v) = std::env::var_os("PYXPIC_DFP") {
        return std::env::split_paths(&v).filter(|p| !p.as_os_str().is_empty()).collect();
    }
    home().map(|h| vec![h.join(".mchp_packs")]).unwrap_or_default()
}

fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)
}

/// La carpeta de la caché: `$PYXPIC_CACHE` o `~/.pyxpic/cache`.
fn cache_root() -> Option<PathBuf> {
    std::env::var_os("PYXPIC_CACHE").map(PathBuf::from).or_else(|| home().map(|h| h.join(".pyxpic").join("cache")))
}

/// Nombre, tamaño y fecha de cada `.atpack` de `root`: si cambia, el pack de la caché ya no sirve.
fn signature(root: &Path) -> String {
    let mut parts = vec![format!("rev{GENERATOR_REVISION}|{}", env!("CARGO_PKG_VERSION"))];
    let files: Vec<PathBuf> = if root.is_file() {
        vec![root.to_path_buf()]
    } else {
        let mut v: Vec<PathBuf> = std::fs::read_dir(root).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("atpack"))).collect();
        v.sort();
        v
    };
    for f in files {
        if let Ok(m) = std::fs::metadata(&f) {
            let secs = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
            parts.push(format!("{}|{}|{secs}", f.display(), m.len()));
        }
    }
    parts.join("\n")
}

/// Genera al vuelo el Device Pack de `name` desde un `.atpack` y devuelve su carpeta (en la caché); `None` si ningún `.atpack` lo trae.
pub fn jit_pack_dir(name: &str) -> Option<PathBuf> {
    let cache = cache_root()?;
    let chip = name.to_uppercase();
    for root in dfp_roots() {
        if !root.exists() {
            continue;
        }
        let Ok(mut dfp) = Dfp::open(&root) else { continue };
        if !dfp.chips().contains_key(&chip) {
            continue;
        }
        let dir = cache.join("dfp").join(chip.to_lowercase());
        let stamp = dir.join(".stamp");
        let sig = signature(&root);
        if std::fs::read_to_string(&stamp).ok().as_deref() == Some(sig.as_str()) && dir.join("device.json").is_file() {
            return Some(dir);
        }
        let _ = std::fs::remove_dir_all(&dir);
        match dfp.generate(&chip, &dir) {
            Ok(_) => {
                let _ = std::fs::write(&stamp, sig);
                return Some(dir);
            }
            // un PIC de otra arquitectura (gama baja, PIC18) lo trae el .atpack pero PyxPic no lo genera: se sigue buscando
            Err(_) => {
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }
    None
}

/// `pyxpic device from-dfp <atpack|carpeta> <PIC>... [--out carpeta] [--force]`: escribe los Device Packs de esos PIC.
pub fn from_dfp(args: &[String]) -> ExitCode {
    let mut source = None;
    let mut chips = Vec::new();
    let mut out = PathBuf::from("devices");
    let mut force = false;
    let mut list = false;
    let mut simregs = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => match it.next() {
                Some(o) => out = PathBuf::from(o),
                None => return crate::usage(),
            },
            "--force" => force = true,
            "--list" => list = true,
            "--simregs" => simregs = true,
            s if s.starts_with('-') => return crate::usage(),
            s if source.is_none() => source = Some(s.to_string()),
            s => chips.push(s.to_string()),
        }
    }
    let Some(source) = source else { return crate::usage() };
    let mut dfp = match Dfp::open(Path::new(&source)) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    if list {
        for name in dfp.chips().keys() {
            println!("{name}");
        }
        return ExitCode::SUCCESS;
    }
    if chips.is_empty() {
        eprintln!("indica al menos un PIC o usa --list");
        return ExitCode::from(2);
    }
    let mut failed = false;
    for chip in chips {
        let chip = if chip.to_uppercase().starts_with("PIC") { chip.to_uppercase() } else { format!("PIC{}", chip.to_uppercase()) };
        let dir = out.join(chip.to_lowercase());
        if simregs {
            match dfp.generate_simregs(&chip, &dir) {
                Ok(p) => println!("{chip}: {}", p.display()),
                Err(e) => {
                    eprintln!("{chip}: {e}");
                    failed = true;
                }
            }
            continue;
        }
        if dir.join("device.json").is_file() && !force {
            eprintln!("{}: ya existe; usa --force para sobrescribirlo", dir.display());
            failed = true;
            continue;
        }
        match dfp.generate(&chip, &dir) {
            Ok(g) => {
                println!("{chip}: {}{}", dir.display(), if g.gpio_port { "  (puerto GPIO)" } else { "" });
                for w in g.warnings {
                    println!("  aviso: {w}");
                }
            }
            Err(e) => {
                eprintln!("{chip}: {e}");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
