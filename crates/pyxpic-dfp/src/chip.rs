//! Lectura del EDC (`edc/<PIC>.PIC`, XML) de un PIC de gama media clásica: los mismos criterios que `devices/pack_from_dfp.py`.

use std::collections::BTreeMap;

use roxmltree::{Document, Node};

pub type N<'a> = Node<'a, 'a>;

/// El valor de un atributo por su nombre local (el EDC los trae con prefijos de espacio de nombres distintos).
pub fn attr<'a>(n: N<'a>, name: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == name).map(|a| a.value())
}

/// `int(texto, 0)` de Python: decimal, 0x, 0o o 0b; `default` si falta o está vacío.
pub fn num(text: Option<&str>, default: i64) -> i64 {
    match text {
        None | Some("") => default,
        Some(t) => parse_int(t).unwrap_or(default),
    }
}

pub fn parse_int(t: &str) -> Option<i64> {
    let t = t.trim();
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let v = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else if let Some(o) = t.strip_prefix("0o").or_else(|| t.strip_prefix("0O")) {
        i64::from_str_radix(o, 8).ok()?
    } else if let Some(b) = t.strip_prefix("0b").or_else(|| t.strip_prefix("0B")) {
        i64::from_str_radix(b, 2).ok()?
    } else {
        t.parse::<i64>().ok()?
    };
    Some(if neg { -v } else { v })
}

pub fn children<'a>(n: N<'a>, name: &str) -> Vec<N<'a>> {
    n.children().filter(|c| c.is_element() && c.tag_name().name() == name).collect()
}

/// Como `el.iter()` de ElementTree: el propio elemento y todos sus descendientes con ese nombre, en orden del documento.
pub fn descend<'a>(n: N<'a>, name: &str) -> Vec<N<'a>> {
    n.descendants().filter(|c| c.is_element() && c.tag_name().name() == name).collect()
}

/// Un SFRDataSector: (banco, inicio, fin exclusivo, espejos, definiciones, regionid).
pub struct SfrSector<'a> {
    pub bank: i64,
    pub begin: i64,
    pub end: i64,
    pub mirrors: Vec<N<'a>>,
    pub defs: Vec<N<'a>>,
    pub region: Option<&'a str>,
}

/// Un GPRDataSector: (banco, inicio, fin, shadowidref, regionid).
pub struct Gpr<'a> {
    pub bank: i64,
    pub begin: i64,
    pub end: i64,
    pub shadow: Option<&'a str>,
    pub region: Option<&'a str>,
}

pub struct Chip<'a> {
    pub name: String,
    pub pic18: bool,
    pub origin: String,
    pub stack: i64,
    pub words: i64,
    pub eeprom: i64,
    pub sfrs: Vec<SfrSector<'a>>,
    pub gprs: Vec<Gpr<'a>>,
    /// Los nombres de las funciones de cada pin, en el orden del EDC.
    pub pins: Vec<Vec<String>>,
    pub config: Vec<N<'a>>,
    pub userid: Vec<(i64, i64)>,
    /// El `.ini` de XC8 del chip, si el DFP lo trae.
    pub ini: BTreeMap<String, String>,
}

/// Lee el EDC de un PIC de gama media clásica (`arch="16xxxx"`) o PIC18 (`18xxxx`).
pub fn read<'a>(doc: &'a Document<'a>, origin: &str) -> Result<Chip<'a>, String> {
    let r = doc.root_element();
    let name = attr(r, "name").unwrap_or("").to_string();
    let arch = attr(r, "arch").unwrap_or("None");
    if arch != "16xxxx" && arch != "18xxxx" {
        return Err(format!("{name}: arquitectura '{arch}'; solo se admiten la gama media clasica (16xxxx) y PIC18 (18xxxx)"));
    }
    let traits = descend(r, "MemTraits");
    let traits = traits.first().ok_or_else(|| format!("{name}: el EDC no trae MemTraits"))?;
    let stack = num(attr(*traits, "hwstackdepth"), 8);
    let words = descend(r, "CodeSector")
        .into_iter()
        // los PIC18 traen un CodeSector sin nombre de sección, y su tamaño va en bytes
        .filter(|c| arch == "18xxxx" || attr(*c, "issection") == Some("true") && attr(*c, "sectionname").unwrap_or("").starts_with("PROG"))
        .map(|c| num(attr(c, "endaddr"), 0))
        .max()
        .unwrap_or(0);
    let ee = descend(r, "EEDataSector");
    let eeprom = ee.first().map(|e| num(attr(*e, "endaddr"), 0) - num(attr(*e, "beginaddr"), 0)).unwrap_or(0);
    let sfrs = descend(r, "SFRDataSector")
        .into_iter()
        .map(|s| {
            let mut defs = children(s, "SFRDef");
            for j in children(s, "JoinedSFRDef") {
                defs.extend(children(j, "SFRDef"));
            }
            SfrSector { bank: num(attr(s, "bank"), 0), begin: num(attr(s, "beginaddr"), 0), end: num(attr(s, "endaddr"), 0), mirrors: children(s, "Mirror"), defs, region: attr(s, "regionid") }
        })
        .collect();
    // PIC18: la RAM de doble puerto (USB) viene como DPRDataSector; la vista del modo extendido repite el Access Bank
    let extended = |g: &N| g.ancestors().any(|a| a.tag_name().name() == "ExtendedModeOnly");
    let dual = if arch == "18xxxx" { descend(r, "DPRDataSector") } else { Vec::new() };
    let gprs = descend(r, "GPRDataSector")
        .into_iter()
        .chain(dual)
        .filter(|g| !extended(g))
        .map(|g| Gpr { bank: num(attr(g, "bank"), 0), begin: num(attr(g, "beginaddr"), 0), end: num(attr(g, "endaddr"), 0), shadow: attr(g, "shadowidref"), region: attr(g, "regionid") })
        .collect();
    let mut pins = Vec::new();
    if let Some(list) = descend(r, "PinList").first() {
        for p in children(*list, "Pin") {
            pins.push(children(p, "VirtualPin").into_iter().map(|v| attr(v, "name").unwrap_or("").to_string()).collect());
        }
    }
    let userid = descend(r, "UserIDSector").into_iter().map(|u| (num(attr(u, "beginaddr"), 0), num(attr(u, "endaddr"), 0))).collect();
    Ok(Chip { name, pic18: arch == "18xxxx", origin: origin.to_string(), stack, words, eeprom, sfrs, gprs, pins, config: descend(r, "DCRDef"), userid, ini: BTreeMap::new() })
}

/// `[(campo, bit_inicial)]` de un modo del EDC. El EDC no da la posición de un campo: se reparten en orden desde el bit 0 y cada
/// `AdjustPoint` salta (o retrocede, si es negativo) `offset` bits.
pub fn positions<'a>(mode: N<'a>, field: &str) -> Vec<(N<'a>, i64)> {
    let mut out = Vec::new();
    let mut cursor = 0;
    for el in mode.children().filter(|c| c.is_element()) {
        if el.tag_name().name() == "AdjustPoint" {
            cursor += num(attr(el, "offset"), 0);
        } else if el.tag_name().name() == field {
            out.push((el, cursor));
            cursor += num(attr(el, "nzwidth"), 1);
        }
    }
    out
}

/// Un nombre de bit es un identificador y va como en el datasheet: `GO/nDONE` -> `GO_DONE`, `nPD` -> `PD`, `nRBPU` -> `RBPU`.
pub fn clean(name: &str) -> Option<String> {
    let name = name.replace("/n", "_");
    let mut out = String::new();
    let mut in_sep = false;
    for c in name.chars() {
        if c.is_alphanumeric() || c == '_' {
            out.push(c);
            in_sep = false;
        } else if !in_sep {
            out.push('_');
            in_sep = true;
        }
    }
    let mut s = out.trim_matches('_').to_string();
    let mut it = s.chars();
    if let (Some('n'), Some(c)) = (it.next(), it.next()) {
        if c.is_ascii_uppercase() {
            s = s[1..].to_string();
        }
    }
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

/// Nombre de cada uno de los 8 bits de un SFR. El primer modo que da nombre a un bit (el del datasheet, `DS.0`) manda; los campos de varios
/// bits no nombran bits sueltos, pero el otro modo (`LT.0`) trae PS0, PS1... y los completa.
pub fn bit_names(sfr: N) -> Vec<Option<String>> {
    let mut bits: Vec<Option<String>> = vec![None; 8];
    let modes: Vec<N> = children(sfr, "SFRModeList").into_iter().flat_map(|l| children(l, "SFRMode")).collect();
    for mode in modes {
        for (f, start) in positions(mode, "SFRFieldDef") {
            let name = clean(attr(f, "name").unwrap_or(""));
            if let Some(name) = name {
                if num(attr(f, "nzwidth"), 1) == 1 && (0..8).contains(&start) && bits[start as usize].is_none() && !bits.iter().any(|b| b.as_deref() == Some(&name)) {
                    bits[start as usize] = Some(name);
                }
            }
        }
    }
    bits
}

/// El valor de reset de un SFR: 8 caracteres `01xuq-` en dos grupos de cuatro.
pub fn por_text(text: Option<&str>) -> String {
    let t = text.filter(|s| !s.is_empty()).unwrap_or("--------");
    let chars: Vec<char> = t.chars().collect();
    let tail: String = chars[chars.len().saturating_sub(8)..].iter().collect();
    let padded = format!("{tail:->8}");
    let norm: String = padded.to_lowercase().chars().map(|c| if "01xuq-".contains(c) { c } else { 'x' }).collect();
    format!("{} {}", &norm[..4], &norm[4..])
}
