//! El objeto ejecutable `.elf` de un programa compilado (`--emit elf`): ELF32 little-endian con la imagen de programa, las palabras de
//! configuracion y la tabla de simbolos (funciones y etiquetas en flash, variables en RAM). Es el resultado del enlace completo de PyxPic
//! (compila y enlaza en un paso), no un objeto relocalizable: sirve para inspeccionarlo con `readelf`/`objdump -t` y como entrada de
//! herramientas, no para enlazarlo con otros `.o`.
//!
//! Convenciones: `e_machine` = `0x5058` (no hay un numero oficial para el PIC de 14 bits). `sh_addr` y los valores de los simbolos de
//! flash estan en **palabras** de programa (como el `.hex` y el `.map`); cada palabra de 14 bits ocupa 2 bytes (bajo primero) en la seccion.

use std::path::Path;

use pyxpic_pic14::Image;
use serde_json::Value;

const EM_PYXPIC: u16 = 0x5058;
const SHT_PROGBITS: u32 = 1;
const SHT_SYMTAB: u32 = 2;
const SHT_STRTAB: u32 = 3;
const SHF_ALLOC: u32 = 2;
const SHF_EXEC: u32 = 4;
const STT_OBJECT: u8 = 1;
const STT_FUNC: u8 = 2;
const SHN_ABS: u16 = 0xFFF1;

struct Symbol {
    name: String,
    value: u32,
    size: u32,
    kind: u8,
    /// Indice de seccion: la de `.text` o `SHN_ABS` (las variables de RAM).
    section: u16,
}

fn put16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Las palabras de una region como bytes, con huecos rellenos de 0x3FFF (memoria borrada).
fn bytes_of(image: &Image, lo: u32, hi: u32) -> Option<(u32, Vec<u8>)> {
    let words: Vec<(u32, u16)> = image.iter().filter(|(a, _)| *a >= lo && *a < hi).collect();
    let first = words.first()?.0;
    let last = words.last()?.0;
    let mut out = Vec::with_capacity(2 * (last - first + 1) as usize);
    for a in first..=last {
        out.extend_from_slice(&image.get(a).unwrap_or(0x3FFF).to_le_bytes());
    }
    Some((first, out))
}

/// Construye el ELF a partir de la imagen y del documento de depuracion (`.pyxpicdbg`).
pub fn build(image: &Image, debug: &Value) -> Vec<u8> {
    // contenido de las secciones
    let text = bytes_of(image, 0, 0x2000);
    let config = bytes_of(image, 0x2000, 0x10000);
    // nombres de seccion
    let mut shstr = vec![0u8];
    let name_at = |s: &str, tab: &mut Vec<u8>| {
        let at = tab.len() as u32;
        tab.extend_from_slice(s.as_bytes());
        tab.push(0);
        at
    };
    let n_text = name_at(".text", &mut shstr);
    let n_config = name_at(".config", &mut shstr);
    let n_symtab = name_at(".symtab", &mut shstr);
    let n_strtab = name_at(".strtab", &mut shstr);
    let n_shstr = name_at(".shstrtab", &mut shstr);

    // secciones: 0 nula, 1 .text, 2 .config, 3 .symtab, 4 .strtab, 5 .shstrtab
    let mut symbols: Vec<Symbol> = Vec::new();
    for f in debug["functions"].as_array().into_iter().flatten() {
        let (start, end) = (f["start"].as_u64().unwrap_or(0) as u32, f["end"].as_u64().unwrap_or(0) as u32);
        symbols.push(Symbol { name: f["name"].as_str().unwrap_or("?").to_string(), value: start, size: end.saturating_sub(start), kind: STT_FUNC, section: 1 });
    }
    for v in debug["variables"].as_array().into_iter().flatten() {
        let base = v["name"].as_str().unwrap_or("?");
        let name = match v["function"].as_str() {
            Some(f) => format!("{f}.{base}"),
            None => base.to_string(),
        };
        symbols.push(Symbol { name, value: v["address"].as_u64().unwrap_or(0) as u32, size: v["bytes"].as_u64().unwrap_or(1) as u32, kind: STT_OBJECT, section: SHN_ABS });
    }
    let mut strtab = vec![0u8];
    let mut symtab = vec![0u8; 16]; // simbolo 0, nulo
    for s in &symbols {
        let n = name_at(&s.name, &mut strtab);
        put32(&mut symtab, n);
        put32(&mut symtab, s.value);
        put32(&mut symtab, s.size);
        symtab.push((1 << 4) | s.kind); // STB_GLOBAL
        symtab.push(0);
        put16(&mut symtab, s.section);
    }

    // disposicion: cabecera (52) + contenidos + tabla de secciones
    let mut body: Vec<u8> = Vec::new();
    let place = |data: &[u8], body: &mut Vec<u8>| -> (u32, u32) {
        while !body.len().is_multiple_of(4) {
            body.push(0);
        }
        let off = 52 + body.len() as u32;
        body.extend_from_slice(data);
        (off, data.len() as u32)
    };
    let (text_addr, text_data) = text.unwrap_or((0, Vec::new()));
    let (config_addr, config_data) = config.unwrap_or((0x2000, Vec::new()));
    let t = place(&text_data, &mut body);
    let c = place(&config_data, &mut body);
    let sy = place(&symtab, &mut body);
    let st = place(&strtab, &mut body);
    let ss = place(&shstr, &mut body);
    while !body.len().is_multiple_of(4) {
        body.push(0);
    }
    let shoff = 52 + body.len() as u32;

    let mut sh = vec![0u8; 40]; // seccion nula
    let mut header = |name: u32, kind: u32, flags: u32, addr: u32, loc: (u32, u32), link: u32, info: u32, align: u32, entsize: u32| {
        put32(&mut sh, name);
        put32(&mut sh, kind);
        put32(&mut sh, flags);
        put32(&mut sh, addr);
        put32(&mut sh, loc.0);
        put32(&mut sh, loc.1);
        put32(&mut sh, link);
        put32(&mut sh, info);
        put32(&mut sh, align);
        put32(&mut sh, entsize);
    };
    header(n_text, SHT_PROGBITS, SHF_ALLOC | SHF_EXEC, text_addr, t, 0, 0, 2, 0);
    header(n_config, SHT_PROGBITS, SHF_ALLOC, config_addr, c, 0, 0, 2, 0);
    header(n_symtab, SHT_SYMTAB, 0, 0, sy, 4, 1, 4, 16);
    header(n_strtab, SHT_STRTAB, 0, 0, st, 0, 0, 1, 0);
    header(n_shstr, SHT_STRTAB, 0, 0, ss, 0, 0, 1, 0);

    let mut out = Vec::new();
    out.extend_from_slice(&[0x7F, b'E', b'L', b'F', 1, 1, 1, 0]); // 32 bits, little-endian, version 1
    out.extend_from_slice(&[0; 8]);
    put16(&mut out, 2); // ET_EXEC
    put16(&mut out, EM_PYXPIC);
    put32(&mut out, 1);
    put32(&mut out, 0); // e_entry: el vector de reset
    put32(&mut out, 0); // e_phoff
    put32(&mut out, shoff);
    put32(&mut out, 0); // e_flags
    put16(&mut out, 52);
    put16(&mut out, 0);
    put16(&mut out, 0);
    put16(&mut out, 40);
    put16(&mut out, 6); // e_shnum
    put16(&mut out, 5); // e_shstrndx
    out.extend_from_slice(&body);
    out.extend_from_slice(&sh);
    out
}

/// Escribe `salida.elf` junto a `salida.hex` con su `salida.pyxpicdbg`. Si el usuario no pidio `--debug`, los archivos de depuracion se borran.
pub fn write_for(hex_path: &str, keep_debug: bool) -> Result<String, String> {
    let hex = std::fs::read_to_string(hex_path).map_err(|e| format!("no se pudo leer '{hex_path}': {e}"))?;
    let image = Image::from_intel_hex(&hex).map_err(|e| format!("'{hex_path}' no es un .hex valido: {e:?}"))?;
    let dbg_path = Path::new(hex_path).with_extension("pyxpicdbg");
    let text = std::fs::read_to_string(&dbg_path).map_err(|e| format!("no se pudo leer '{}': {e}", dbg_path.display()))?;
    let debug: Value = serde_json::from_str(&text).map_err(|e| format!("'{}' no es JSON: {e}", dbg_path.display()))?;
    let out = Path::new(hex_path).with_extension("elf");
    std::fs::write(&out, build(&image, &debug)).map_err(|e| format!("no se pudo escribir '{}': {e}", out.display()))?;
    if !keep_debug {
        let _ = std::fs::remove_file(&dbg_path);
        let _ = std::fs::remove_file(dbg_path.with_extension("map"));
    }
    Ok(out.to_string_lossy().into_owned())
}
