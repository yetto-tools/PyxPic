//! `pyxpic build --emit asm` (#55): el programa compilado como un `.s` legible en la sintaxis de PIC-AS.
//!
//! Se construye a partir de la imagen que ya generó el compilador y de su información de depuración, no de una segunda pasada de código: así lo que
//! se lee es exactamente lo que se programa. El `.s` lleva `PROCESSOR`, `#include <xc.inc>`, los `CONFIG` con los nombres del Device Pack, los datos
//! globales como `EQU`, y en el código: etiquetas (el nombre de cada función y `L_xxxx` en los saltos), registros y bits por nombre (`PORTD`,
//! `STATUS,STATUS_RP0_POSN`, `BANKMASK(TRISD)`) y, antes de cada grupo de instrucciones, la línea del programa que lo produjo.
//!
//! Antes de devolver el texto se ensambla con el ensamblador propio y se comprueba que da la misma imagen: si no, es un error del exportador y no
//! se entrega un `.s` que miente.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use pyxpic_device::DevicePack;
use pyxpic_pic14::isa::{pic_as_word, Dest, Inst};
use pyxpic_pic14::{Compiled, Image};

const MNEMONICS: &[&str] = &[
    "ADDWF",
    "ANDWF",
    "CLRF",
    "CLRW",
    "COMF",
    "DECF",
    "DECFSZ",
    "INCF",
    "INCFSZ",
    "IORWF",
    "MOVF",
    "MOVWF",
    "NOP",
    "RLF",
    "RRF",
    "SUBWF",
    "SWAPF",
    "XORWF",
    "BCF",
    "BSF",
    "BTFSC",
    "BTFSS",
    "ADDLW",
    "ANDLW",
    "CALL",
    "CLRWDT",
    "GOTO",
    "IORLW",
    "MOVLW",
    "RETFIE",
    "RETLW",
    "RETURN",
    "SLEEP",
    "SUBLW",
    "XORLW",
    "END",
    "ORG",
    "EQU",
    "PSECT",
    "CONFIG",
    "PROCESSOR",
    "DB",
    "DW",
    "W",
    "F",
    "BANKSEL",
    "BANKMASK",
    "PAGESEL",
    "IF",
    "ELSE",
    "ENDIF",
];

/// Un identificador que PIC-AS acepta y que no choca con una instrucción, directiva o símbolo de `<xc.inc>`.
fn identifier(raw: &str, taken: &mut BTreeSet<String>, reserved: &dyn Fn(&str) -> bool, fallback: &str) -> String {
    let mut name: String = raw.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
        name = format!("{fallback}{name}");
    }
    if reserved(&name) || MNEMONICS.contains(&name.to_ascii_uppercase().as_str()) {
        name = format!("{fallback}{name}");
    }
    let base = name.clone();
    let mut n = 2;
    while !taken.insert(name.to_ascii_uppercase()) {
        name = format!("{base}_{n}");
        n += 1;
    }
    name
}

struct Names<'a> {
    pack: &'a DevicePack,
    /// Dirección de datos de 9 bits -> nombre.
    data: BTreeMap<u16, String>,
}

impl Names<'_> {
    fn has_symbol(&self, name: &str) -> bool {
        self.pack.xc_inc.as_ref().is_some_and(|x| x.symbols.contains_key(name))
    }

    /// Los registros que estan en todos los bancos (INDF, PCL, STATUS, FSR, PCLATH, INTCON) se ven igual en todos los bancos: se nombran como en el banco 0.
    fn address(f: u8, bank: u8) -> u16 {
        if matches!(f, 0x00 | 0x02 | 0x03 | 0x04 | 0x0A | 0x0B) {
            u16::from(f)
        } else {
            (u16::from(bank) << 7) | u16::from(f)
        }
    }

    fn file(&self, f: u8, bank: u8) -> String {
        let addr = Self::address(f, bank);
        match self.data.get(&addr) {
            Some(name) if addr >= 0x80 => format!("BANKMASK({name})"),
            Some(name) => name.clone(),
            None => format!("{f:#04x}"),
        }
    }

    fn bit(&self, f: u8, bank: u8, bit: u8) -> String {
        let addr = Self::address(f, bank);
        for reg in &self.pack.registers.registers {
            if reg.addresses.iter().any(|a| a.0 as u16 == addr) {
                if let Some(Some(b)) = reg.bits.get(bit as usize) {
                    let symbol = format!("{}_{}_POSN", reg.name, b);
                    if self.has_symbol(&symbol) {
                        return symbol;
                    }
                }
                break;
            }
        }
        bit.to_string()
    }
}

fn dest(d: Dest) -> &'static str {
    if d == Dest::W {
        "W"
    } else {
        "F"
    }
}

/// La instrucción con sus operandos por nombre.
fn render(word: u16, inst: Inst, bank: u8, names: &Names, label: Option<&str>) -> String {
    use Inst::*;
    // lo que no se escribe igual al ensamblar de vuelta (otras codificaciones, CLRW) se queda como PIC-AS lo exprese
    if inst.encode().ok() != Some(word) || matches!(inst, Clrw) {
        return pic_as_word(word);
    }
    let m = inst.mnemonic();
    match inst {
        Addwf(r, d) | Andwf(r, d) | Comf(r, d) | Decf(r, d) | Decfsz(r, d) | Incf(r, d) | Incfsz(r, d) | Iorwf(r, d) | Movf(r, d) | Rlf(r, d) | Rrf(r, d) | Subwf(r, d) | Swapf(r, d) | Xorwf(r, d) => {
            format!("{m} {},{}", names.file(r, bank), dest(d))
        }
        Clrf(r) | Movwf(r) => format!("{m} {}", names.file(r, bank)),
        Bcf(r, b) | Bsf(r, b) | Btfsc(r, b) | Btfss(r, b) => format!("{m} {},{}", names.file(r, bank), names.bit(r, bank, b)),
        Call(k) | Goto(k) => match label {
            Some(l) => format!("{m} {l}"),
            None => format!("{m} {k:#06x}"),
        },
        _ => inst.to_string(),
    }
}

/// `CONFIG AJUSTE = VALOR, ...` con los nombres del pack si reproducen la palabra exacta; si no, el valor numérico.
fn config_lines(pack: &DevicePack, image: &Image) -> Vec<String> {
    let mut out = Vec::new();
    for word in &pack.config.words {
        let Some(value) = image.get(word.address.0) else { continue };
        let mut rebuilt = word.default.0 as u16;
        let mut parts = Vec::new();
        let mut all_named = true;
        for field in &word.fields {
            let mut v = 0u64;
            for (i, p) in field.positions().enumerate() {
                v |= u64::from((value >> p) & 1) << i;
            }
            let name = field.names.iter().chain(field.aliases.iter()).find(|(_, n)| n.parse::<u64>().ok() == Some(v)).map(|(k, _)| k.clone());
            match name {
                Some(n) => {
                    rebuilt = field.insert(rebuilt, v);
                    parts.push(format!("{} = {n}", field.name));
                }
                None => all_named = false,
            }
        }
        if all_named && rebuilt == value && !parts.is_empty() {
            out.push(format!("CONFIG {}", parts.join(", ")));
        } else {
            out.push(format!("CONFIG {} = {value:#06x}", word.name));
        }
    }
    for id in &pack.config.id_locations {
        if let Some(value) = image.get(id.address.0) {
            if u32::from(value) & !id.mask.0 == 0 {
                out.push(format!("CONFIG {} = {value:#06x}", id.name));
            }
        }
    }
    out
}

pub fn emit(source_name: &str, src: &str, compiled: &Compiled, pack: &DevicePack) -> Result<String, String> {
    let debug = compiled.debug.clone().unwrap_or_default();
    let device = pack.device.name.strip_prefix("PIC").unwrap_or(&pack.device.name).to_string();
    let program_end = pack.memory.program.words;
    let reserved_set: BTreeSet<String> = pack.xc_inc.iter().flat_map(|x| x.symbols.keys().chain(x.macros.keys())).map(|s| s.to_ascii_uppercase()).collect();
    let reserved = |n: &str| reserved_set.contains(&n.to_ascii_uppercase());
    let mut taken: BTreeSet<String> = BTreeSet::new();

    // registros del dispositivo por dirección
    let mut data: BTreeMap<u16, String> = BTreeMap::new();
    for r in &pack.registers.registers {
        for a in &r.addresses {
            data.entry(a.0 as u16).or_insert_with(|| r.name.clone());
        }
    }
    // datos globales y arreglos del programa
    let mut equs: Vec<(String, u16)> = Vec::new();
    for v in debug.variables.iter().filter(|v| v.function.is_none() && matches!(v.kind, pyxpic_pic14::debuginfo::VariableKind::Global | pyxpic_pic14::debuginfo::VariableKind::Array)) {
        if data.contains_key(&v.address) {
            continue;
        }
        let name = identifier(&v.name, &mut taken, &reserved, "v_");
        data.insert(v.address, name.clone());
        equs.push((name, v.address));
    }
    let names = Names { pack, data };

    // etiquetas: funciones y destinos de CALL/GOTO (solo los de la página 0, donde la dirección es la del operando)
    let mut label_names: HashMap<u32, String> = HashMap::new();
    for f in &debug.functions {
        label_names.entry(f.start).or_insert_with(|| identifier(&f.name, &mut taken, &reserved, "f_"));
    }
    let words: Vec<(u32, u16)> = compiled.image.iter().filter(|(a, _)| *a < program_end).collect();
    let present: BTreeSet<u32> = words.iter().map(|(a, _)| *a).collect();
    for &(addr, w) in &words {
        if addr < 0x800 {
            if let Some(Inst::Call(k) | Inst::Goto(k)) = Inst::decode(w) {
                let k = u32::from(k);
                if k < 0x800 && present.contains(&k) && !label_names.contains_key(&k) {
                    let n = format!("L_{k:04X}");
                    taken.insert(n.to_ascii_uppercase());
                    label_names.insert(k, n);
                }
            }
        }
    }
    for (addr, fallback) in [(pack.memory.program.reset_vector.0, "pyxpic_reset"), (pack.memory.program.interrupt_vector.0, "pyxpic_interrupt")] {
        if present.contains(&addr) && !label_names.contains_key(&addr) {
            label_names.insert(addr, identifier(fallback, &mut taken, &reserved, "x_"));
        }
    }

    let mut out = String::new();
    out.push_str(&format!("; Generado por `pyxpic build --emit asm` desde {source_name}. Es lo que se programa: ensamblado con `pyxpic asm` (o pic-as) da el mismo .hex.\n"));
    out.push_str("; El codigo de alto nivel no garantiza una secuencia ni ciclos fijos: lo que fija el comportamiento es este listado, no el programa.\n");
    out.push_str(&format!("PROCESSOR {device}\n#include <xc.inc>\n\n"));
    for l in config_lines(pack, &compiled.image) {
        out.push_str(&l);
        out.push('\n');
    }
    if !equs.is_empty() {
        out.push_str("\n; datos globales (direccion de datos de 9 bits)\n");
        for (n, a) in &equs {
            out.push_str(&format!("{n} EQU {a:#04x}\n"));
        }
    }
    out.push_str("\nPSECT pyxpic_code,class=CODE,delta=2,abs\n");

    let mut file_cache: HashMap<String, Vec<String>> = HashMap::new();
    let source_lines = |path: &str, line: u32, cache: &mut HashMap<String, Vec<String>>| -> Option<String> {
        let lines = cache.entry(path.to_string()).or_insert_with(|| {
            let text = if path == source_name { Some(src.to_string()) } else { std::fs::read_to_string(path).ok() };
            text.map(|t| t.lines().map(str::to_string).collect()).unwrap_or_default()
        });
        lines.get(line.checked_sub(1)? as usize).map(|l| l.trim().to_string()).filter(|l| !l.is_empty())
    };
    let line_starts: HashMap<u32, (u16, u32)> = debug.lines.iter().map(|l| (l.start, (l.file, l.line))).collect();

    let (mut prev, mut bank) = (None::<u32>, 0u8);
    for &(addr, word) in &words {
        if prev.is_none_or(|p| p + 1 != addr) {
            out.push_str(&format!("    ORG {addr:#06x}\n"));
        }
        prev = Some(addr);
        if let Some(l) = label_names.get(&addr) {
            if let Some(f) = debug.functions.iter().find(|f| f.start == addr) {
                out.push_str(&format!("\n; funcion {}{}\n", f.name, if f.is_interrupt { " (interrupcion)" } else { "" }));
            }
            out.push_str(&format!("{l}:\n"));
            bank = 0; // invariante de la ABI: el banco es 0 en cada etiqueta
        }
        if let Some(&(file, line)) = line_starts.get(&addr) {
            let path = debug.files.get(file as usize).cloned().unwrap_or_default();
            let base = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(path.clone());
            let text = source_lines(&path, line, &mut file_cache).unwrap_or_default();
            out.push_str(&format!("    ; {base}:{line}  {text}\n"));
        }
        let inst = Inst::decode(word);
        let target = match inst {
            Some(Inst::Call(k) | Inst::Goto(k)) if addr < 0x800 && u32::from(k) < 0x800 => label_names.get(&u32::from(k)).map(String::as_str),
            _ => None,
        };
        let text = match inst {
            Some(i) => render(word, i, bank, &names, target),
            None => pic_as_word(word),
        };
        out.push_str(&format!("    {text}\n"));
        // el banco que sigue: BSF/BCF STATUS,RP0/RP1
        if let Some(Inst::Bsf(3, b) | Inst::Bcf(3, b)) = inst {
            let on = matches!(inst, Some(Inst::Bsf(..)));
            let mask = match b {
                5 => 1,
                6 => 2,
                _ => 0,
            };
            bank = if on { bank | mask } else { bank & !mask };
        }
    }
    out.push_str("END\n");

    // comprobacion: el listado, ensamblado, da la misma imagen
    let env = pyxpic_pic14::AsmEnv::from_pack(pack);
    match pyxpic_pic14::assemble_with(&out, &env) {
        Ok(asm) if asm.image == compiled.image => Ok(out),
        Ok(_) => Err("error interno: el .s exportado no da la misma imagen que el compilador (no se escribe)".to_string()),
        Err(errors) => Err(format!("error interno: el .s exportado no ensambla:\n{}", pyxpic_pic14::render_errors(&errors, "<exportado>"))),
    }
}
