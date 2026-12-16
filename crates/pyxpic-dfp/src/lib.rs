//! Lee un Device Family Pack de Microchip (`.atpack`, un ZIP, o su carpeta ya extraída) y genera los Device Packs de PyxPic a partir de él.
//!
//! El `.atpack` es la fuente de verdad de cada PIC: el EDC (`edc/<PIC>.PIC`) da memoria, registros, pines y configuración, y `xc8/pic/dat/ini/<chip>.ini`
//! da lo que XC8 sabe del chip (calibración del oscilador, tamaño de la ROM...). Este crate es el equivalente en Rust de `devices/pack_from_dfp.py` y
//! produce los mismos archivos byte a byte (una prueba los compara); lo que el datasheet pone y el `.atpack` no (límites eléctricos, frecuencias máximas)
//! sigue en los archivos escritos a mano de `devices/<chip>/`.

mod chip;
mod extras;
mod pack;
mod simregs;

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

pub use pack::{build, BuiltPack};
pub use simregs::build as build_simregs;

/// Un DFP: uno o varios `.atpack` y carpetas con `edc/`.
pub struct Dfp {
    zips: Vec<(PathBuf, zip::ZipArchive<File>)>,
    dirs: Vec<PathBuf>,
}

impl Dfp {
    /// `path` es un `.atpack`, una carpeta con `.atpack` o la carpeta de un DFP ya extraído.
    pub fn open(path: &Path) -> Result<Dfp, String> {
        let mut dfp = Dfp { zips: Vec::new(), dirs: Vec::new() };
        let open_zip = |p: &Path| -> Result<(PathBuf, zip::ZipArchive<File>), String> {
            let f = File::open(p).map_err(|e| format!("{}: {e}", p.display()))?;
            Ok((p.to_path_buf(), zip::ZipArchive::new(f).map_err(|e| format!("{}: {e}", p.display()))?))
        };
        if path.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("atpack")) {
            dfp.zips.push(open_zip(path)?);
        } else if path.is_dir() {
            let mut packs: Vec<PathBuf> = std::fs::read_dir(path)
                .map_err(|e| format!("{}: {e}", path.display()))?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("atpack")))
                .collect();
            packs.sort();
            for p in packs {
                // los duplicados «nombre (1).atpack» se saltan
                let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                if regex::Regex::new(r"(?i) \(\d+\)\.atpack$").unwrap().is_match(&name) {
                    continue;
                }
                dfp.zips.push(open_zip(&p)?);
            }
            if path.join("edc").is_dir() {
                dfp.dirs.push(path.to_path_buf());
            }
            let mut subs: Vec<PathBuf> = std::fs::read_dir(path).map_err(|e| e.to_string())?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.join("edc").is_dir()).collect();
            subs.sort();
            dfp.dirs.extend(subs);
        } else {
            return Err(format!("no existe {}", path.display()));
        }
        if dfp.zips.is_empty() && dfp.dirs.is_empty() {
            return Err(format!("{}: no hay ningun .atpack ni carpeta edc/", path.display()));
        }
        Ok(dfp)
    }

    /// Los PIC del DFP y de dónde sale el EDC de cada uno.
    pub fn chips(&mut self) -> BTreeMap<String, String> {
        let re = regex::Regex::new(r"^edc/(PIC[0-9A-Z]+)\.PIC$").unwrap();
        let mut out = BTreeMap::new();
        for (path, z) in &self.zips {
            for n in z.file_names().filter_map(|n| n.ok()) {
                if let Some(m) = re.captures(&n) {
                    out.insert(m[1].to_string(), format!("{}!{n}", path.display()));
                }
            }
        }
        for d in &self.dirs {
            if let Ok(rd) = std::fs::read_dir(d.join("edc")) {
                for e in rd.filter_map(|e| e.ok()) {
                    let p = e.path();
                    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    if p.extension().is_some_and(|x| x == "PIC") && regex::Regex::new(r"^PIC[0-9A-Z]+$").unwrap().is_match(&stem) {
                        out.insert(stem, p.display().to_string());
                    }
                }
            }
        }
        out
    }

    fn read_member(&mut self, name: &str) -> Option<Vec<u8>> {
        let mut found = None;
        for (_, z) in &mut self.zips {
            if let Ok(mut f) = z.by_name(name) {
                let mut buf = Vec::new();
                if f.read_to_end(&mut buf).is_ok() {
                    found = Some(buf);
                }
            }
        }
        for d in &self.dirs {
            if let Ok(b) = std::fs::read(d.join(name)) {
                found = Some(b);
            }
        }
        found
    }

    /// El EDC de un PIC y el nombre del archivo del que sale (para `sources`).
    pub fn read_edc(&mut self, chip: &str) -> Result<(String, String), String> {
        let origin = self.chips().remove(chip).ok_or_else(|| format!("{chip} no esta en este DFP (use --list para ver los chips)"))?;
        let member = format!("edc/{chip}.PIC");
        let bytes = self.read_member(&member).ok_or_else(|| format!("{chip}: no se pudo leer {member}"))?;
        // el origen es el `.atpack` (o el .PIC si la carpeta ya está extraída): solo se cita su nombre
        let origin = origin.split('!').next().unwrap_or(&origin).to_string();
        Ok((String::from_utf8_lossy(&bytes).to_string(), origin))
    }

    /// El `.ini` de XC8 del chip (`xc8/pic/dat/ini/<chip sin PIC>.ini`) como `{CLAVE: valor}`; vacío si el DFP no lo trae.
    pub fn ini(&mut self, chip: &str) -> BTreeMap<String, String> {
        let name = format!("xc8/pic/dat/ini/{}.ini", chip.trim_start_matches("PIC").to_lowercase());
        let text = self.read_member(&name).map(|b| String::from_utf8_lossy(&b).to_string()).unwrap_or_default();
        let mut data = BTreeMap::new();
        for line in text.lines() {
            if line.starts_with('#') || !line.contains('=') {
                continue;
            }
            let (k, v) = line.split_once('=').unwrap();
            data.entry(k.trim().to_string()).or_insert_with(|| v.trim().to_string());
        }
        data
    }
}

/// Lo que escribió [`Dfp::generate`].
#[derive(Debug)]
pub struct Generated {
    /// Los archivos escritos, relativos a la carpeta del pack.
    pub files: Vec<String>,
    pub warnings: Vec<String>,
    pub gpio_port: bool,
}

/// `Microchip.PIC16Fxxx_DFP.1.9.176.atpack` -> (`PIC16Fxxx_DFP`, `1.9.176`).
fn family_and_version(origin: &str) -> (String, String) {
    let name = Path::new(origin).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    match regex::Regex::new(r"^Microchip\.([^.]+)\.(\d+(?:\.\d+)*)\.atpack$").unwrap().captures(&name) {
        Some(m) => (m[1].to_string(), m[2].to_string()),
        None => ("DFP".to_string(), String::new()),
    }
}

impl Dfp {
    /// Escribe solo `simregs.json` (reset, acceso y máscaras de cada registro, para el simulador) en `out`; sirve para cualquier arquitectura
    /// (`16c5x`, `16xxxx`, `18xxxx`) y no toca los demás archivos del pack. Devuelve la ruta escrita.
    pub fn generate_simregs(&mut self, chip: &str, out: &Path) -> Result<PathBuf, String> {
        let chip = chip.to_uppercase();
        let chip = if chip.starts_with("PIC") { chip } else { format!("PIC{chip}") };
        let (xml, origin) = self.read_edc(&chip)?;
        let value = simregs::build(&xml, &origin)?;
        std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
        let path = out.join("simregs.json");
        std::fs::write(&path, extras::render(&value, b"  ", false).as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }

    /// Genera el Device Pack completo de `chip` en `out` (que se crea si falta): los seis archivos de `pack_from_dfp.py`, `oscillator.json` si el PIC no
    /// tiene OSCCON, `mpasm.json`, `xc_inc.json` y la cabecera de C en `include/`. Lo que el datasheet pone y el `.atpack` no, no se inventa.
    pub fn generate(&mut self, chip: &str, out: &Path) -> Result<Generated, String> {
        let chip = chip.to_uppercase();
        let chip = if chip.starts_with("PIC") { chip } else { format!("PIC{chip}") };
        let (xml, origin) = self.read_edc(&chip)?;
        let ini = self.ini(&chip);
        let built = build(&xml, &origin, ini)?;
        let (family, version) = family_and_version(&origin);
        let lower = chip.to_lowercase();
        std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
        let mut files = Vec::new();
        let write = |name: &str, text: &[u8], files: &mut Vec<String>| -> Result<(), String> {
            let path = out.join(name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
            }
            std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
            files.push(name.to_string());
            Ok(())
        };
        for (name, value) in &built.files {
            write(name, BuiltPack::render(value).as_bytes(), &mut files)?;
        }
        let mpasm = extras::mpasm(&xml, &format!("{chip}.PIC"), &family, &version)?;
        write("mpasm.json", extras::render(&mpasm, b" ", false).as_bytes(), &mut files)?;
        if let Some(inc) = self.read_member(&format!("xc8/pic/include/proc/{lower}.inc")) {
            let value = extras::xc_inc(&String::from_utf8_lossy(&inc), &format!("{lower}.inc"), &family, &version);
            write("xc_inc.json", extras::render(&value, b" ", true).as_bytes(), &mut files)?;
        }
        if let Some(header) = self.read_member(&format!("xc8/pic/include/proc/{lower}.h")) {
            write(&format!("include/{lower}.h"), &header, &mut files)?;
        }
        Ok(Generated { files, warnings: built.warnings, gpio_port: built.gpio_port })
    }
}
