//! Conversor de programas de MPASM a la sintaxis de PIC-AS (`pyxpic asm --from-mpasm`, #56).
//!
//! Traduce linea a linea un programa **absoluto** de MPASM (el habitual en PIC16: `org`, `cblock`, `__CONFIG`) a un `.s` que `pyxpic asm` (y `pic-as`)
//! ensamblan. Lo que cambia entre los dos lenguajes y por eso hay que traducir:
//!
//! * **Los numeros sin prefijo son hexadecimales** en MPASM (`movlw 10` carga 0x10) salvo `radix dec`/`list r=dec`; PIC-AS usa decimal. Se aplica el
//!   `radix` del programa y se escribe todo con prefijo (`0x10`).
//! * Literales `h'FF'`, `d'10'`, `b'101'`, `o'17'`, `a'A'`, `.10`, `0FFh`.
//! * `LIST p=...` y `#include <p16f887.inc>` -> `PROCESSOR` y `#include <xc.inc>`.
//! * `__CONFIG _CONFIG1, _WDT_OFF & ...` -> `CONFIG CONFIG1 = 0x....`: la palabra se calcula **como MPASM** (los ajustes no nombrados quedan en 1,
//!   el valor de la memoria borrada); en PIC-AS un ajuste no nombrado toma el valor por defecto del pack y el HEX saldria distinto.
//! * `cblock`/`endc` -> `nombre EQU 0x..` (misma direccion absoluta). `org` -> un `PSECT ...,abs` con `ORG`.
//! * Nombres de bit: `STATUS,RP0` -> `STATUS,STATUS_RP0_POSN`. Registros de bancos altos: `BANKMASK(TRISD)`.
//! * Pseudoinstrucciones de MPASM (`movfw`, `clrc`, `setc`, `skpz`, `bz`, `negf`...) -> las instrucciones reales.
//!
//! Lo que no se sabe convertir (programas relocatables con `udata`/`code`, `lcall`, `HIGH`/`LOW`, directivas raras) se deja como comentario
//! `; MPASM sin convertir:` y se avisa: nunca se descarta en silencio.

use std::collections::HashMap;

use pyxpic_device::DevicePack;

pub struct Conversion {
    pub text: String,
    /// Avisos con su linea (`linea N: ...`).
    pub warnings: Vec<String>,
    /// Lineas que no se supieron convertir (quedan comentadas).
    pub unconverted: usize,
}

/// El dispositivo que declara el programa: `LIST p=16F887`, `PROCESSOR 16f887` o `#include <p16f887.inc>`.
pub fn declared_device(src: &str) -> Option<String> {
    for raw in src.lines() {
        let low = strip_comment(raw).0.trim().to_ascii_lowercase();
        if let Some(rest) = low.strip_prefix("processor") {
            if rest.starts_with(char::is_whitespace) {
                return Some(rest.trim().to_ascii_uppercase());
            }
        }
        if let Some(rest) = low.strip_prefix("list") {
            if rest.starts_with(char::is_whitespace) {
                for part in rest.split(|c: char| c == ',' || c.is_whitespace()) {
                    if let Some(p) = part.strip_prefix("p=") {
                        return Some(p.to_ascii_uppercase());
                    }
                }
            }
        }
        if let Some(rest) = low.strip_prefix("#include") {
            let name = rest.trim().trim_matches(|c| c == '<' || c == '>' || c == '"');
            if let Some(dev) = name.strip_prefix('p').and_then(|n| n.strip_suffix(".inc")) {
                return Some(dev.to_ascii_uppercase());
            }
        }
    }
    None
}

const FILE_REG: &[&str] = &["addwf", "andwf", "clrf", "comf", "decf", "decfsz", "incf", "incfsz", "iorwf", "movf", "movwf", "rlf", "rrf", "subwf", "swapf", "xorwf", "bcf", "bsf", "btfsc", "btfss"];
const BIT_OPS: &[&str] = &["bcf", "bsf", "btfsc", "btfss"];
const LITERAL: &[&str] = &["addlw", "andlw", "iorlw", "movlw", "retlw", "sublw", "xorlw"];
const PLAIN: &[&str] = &["clrw", "clrwdt", "nop", "retfie", "return", "sleep", "option"];
const BRANCH: &[&str] = &["call", "goto"];
const PSEUDO: &[&str] = &["movfw", "clrc", "setc", "clrz", "setz", "skpc", "skpnc", "skpz", "skpnz", "tstf", "bc", "bnc", "bz", "bnz", "negf", "addcf", "subcf"];
/// Directivas que se escriben igual (o casi) y no cambian de significado.
const DIRECTIVES: &[&str] = &[
    "list",
    "radix",
    "org",
    "end",
    "equ",
    "set",
    "cblock",
    "endc",
    "db",
    "dw",
    "dt",
    "de",
    "banksel",
    "pagesel",
    "if",
    "ifdef",
    "ifndef",
    "else",
    "endif",
    "macro",
    "endm",
    "include",
    "errorlevel",
    "title",
    "subtitle",
    "page",
    "space",
    "nolist",
    "processor",
    "__config",
    "constant",
    "variable",
    "res",
    "udata",
    "udata_shr",
    "code",
    "idata",
    "exitm",
    "messg",
    "error",
    "local",
    "fill",
    "__idlocs",
    "lcall",
    "lgoto",
    "pagesel",
];

fn is_known(mn: &str) -> bool {
    FILE_REG.contains(&mn) || LITERAL.contains(&mn) || PLAIN.contains(&mn) || BRANCH.contains(&mn) || PSEUDO.contains(&mn) || DIRECTIVES.contains(&mn)
}

/// (codigo, comentario sin el `;`): el `;` dentro de una cadena entre comillas dobles no cuenta.
fn strip_comment(line: &str) -> (&str, &str) {
    let mut in_str = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_str = !in_str,
            ';' if !in_str => return (&line[..i], &line[i + 1..]),
            _ => {}
        }
    }
    (line, "")
}

/// Parte por comas que no estan dentro de parentesis ni de comillas.
fn split_args(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut depth, mut quote) = (Vec::new(), String::new(), 0i32, false);
    for c in s.chars() {
        match c {
            '"' | '\'' => {
                quote = !quote;
                cur.push(c);
            }
            '(' if !quote => {
                depth += 1;
                cur.push(c);
            }
            ')' if !quote => {
                depth -= 1;
                cur.push(c);
            }
            ',' if !quote && depth == 0 => out.push(std::mem::take(&mut cur).trim().to_string()),
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() || !out.is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

struct Conv<'a> {
    pack: &'a DevicePack,
    hex_default: bool,
    out: Vec<String>,
    warnings: Vec<String>,
    unconverted: usize,
    line_no: usize,
    abs_open: bool,
    processor_emitted: bool,
    cblock: Option<i64>,
    cblock_next: i64,
    ifs: Vec<bool>,
    /// MAYUSCULAS -> (nombre en el pack, valor): registros y nombres de `<xc.inc>`.
    syms: HashMap<String, (String, i64)>,
    /// Constantes del programa (cblock, equ) con su valor.
    equs: HashMap<String, i64>,
    /// Palabras de configuracion ya emitidas, para no repetir.
    warned_high_low: bool,
}

impl<'a> Conv<'a> {
    fn new(pack: &'a DevicePack) -> Self {
        let mut syms = HashMap::new();
        if let Some(xc) = &pack.xc_inc {
            for (k, v) in &xc.symbols {
                syms.insert(k.to_ascii_uppercase(), (k.clone(), *v));
            }
        }
        Conv {
            pack,
            hex_default: true,
            out: Vec::new(),
            warnings: Vec::new(),
            unconverted: 0,
            line_no: 0,
            abs_open: false,
            processor_emitted: false,
            cblock: None,
            cblock_next: 0x20,
            ifs: Vec::new(),
            syms,
            equs: HashMap::new(),
            warned_high_low: false,
        }
    }

    fn warn(&mut self, msg: impl Into<String>) {
        self.warnings.push(format!("linea {}: {}", self.line_no, msg.into()));
    }

    fn unconv(&mut self, original: &str, why: &str, lines: &mut Vec<String>) {
        self.unconverted += 1;
        self.warn(why.to_string());
        lines.push(format!("; MPASM sin convertir: {}", original.trim()));
    }

    // ------------------------------------------------------------------------------------------ expresiones y numeros
    fn number(&self, tok: &str) -> Option<(String, i64)> {
        let t = tok;
        let parse = |digits: &str, radix: u32| i64::from_str_radix(digits, radix).ok();
        if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
            return parse(h, 16).map(|v| (format!("0x{}", h.to_ascii_uppercase()), v));
        }
        if t.len() > 1 && (t.ends_with('h') || t.ends_with('H')) && t[..t.len() - 1].chars().all(|c| c.is_ascii_hexdigit()) {
            let d = &t[..t.len() - 1];
            return parse(d, 16).map(|v| (format!("0x{}", d.to_ascii_uppercase()), v));
        }
        if t.chars().all(|c| c.is_ascii_digit()) {
            return if self.hex_default { parse(t, 16).map(|v| (format!("0x{}", t.to_ascii_uppercase()), v)) } else { parse(t, 10).map(|v| (t.to_string(), v)) };
        }
        if self.hex_default && t.chars().all(|c| c.is_ascii_hexdigit()) && t.starts_with(|c: char| c.is_ascii_digit()) {
            return parse(t, 16).map(|v| (format!("0x{}", t.to_ascii_uppercase()), v));
        }
        None
    }

    /// Convierte los literales de una expresion de MPASM a PIC-AS.
    fn expr(&mut self, s: &str) -> String {
        let b: Vec<char> = s.chars().collect();
        let (mut out, mut i) = (String::new(), 0usize);
        while i < b.len() {
            let c = b[i];
            if c.is_ascii_alphabetic() && i + 1 < b.len() && b[i + 1] == '\'' && "hdboaHDBOA".contains(c) {
                if let Some(rel) = b[i + 2..].iter().position(|&x| x == '\'') {
                    let body: String = b[i + 2..i + 2 + rel].iter().collect();
                    i += rel + 3;
                    match c.to_ascii_lowercase() {
                        'h' => out.push_str(&format!("0x{}", body.to_ascii_uppercase())),
                        'd' => out.push_str(&body),
                        'b' => out.push_str(&format!("0b{body}")),
                        'o' => out.push_str(&i64::from_str_radix(&body, 8).map(|v| v.to_string()).unwrap_or_else(|_| body.clone())),
                        _ => out.push_str(&format!("'{body}'")),
                    }
                    continue;
                }
            }
            if c == '.' && i + 1 < b.len() && b[i + 1].is_ascii_digit() {
                i += 1;
                while i < b.len() && b[i].is_ascii_digit() {
                    out.push(b[i]);
                    i += 1;
                }
                continue;
            }
            if c.is_ascii_digit() {
                let start = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == '_') {
                    i += 1;
                }
                let tok: String = b[start..i].iter().collect();
                match self.number(&tok) {
                    Some((text, _)) => out.push_str(&text),
                    None => out.push_str(&tok),
                }
                continue;
            }
            if c.is_ascii_alphabetic() || c == '_' || c == '?' {
                let start = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == '_' || b[i] == '?') {
                    i += 1;
                }
                let id: String = b[start..i].iter().collect();
                if matches!(id.to_ascii_lowercase().as_str(), "high" | "low" | "upper") && !self.warned_high_low {
                    self.warned_high_low = true;
                    self.warn(format!("el operador {} de MPASM no se convierte: compruébalo (en PIC-AS se escribe {}(expr))", id.to_ascii_uppercase(), id.to_ascii_lowercase()));
                }
                out.push_str(&id);
                continue;
            }
            out.push(c);
            i += 1;
        }
        out
    }

    /// Valor de una expresion sencilla (un numero o un nombre ya conocido).
    fn value(&self, s: &str) -> Option<i64> {
        let t = s.trim();
        if let Some((_, v)) = self.number(t) {
            return Some(v);
        }
        if let Some(rest) = t.strip_prefix(['h', 'H']).and_then(|r| r.strip_prefix('\'')).and_then(|r| r.strip_suffix('\'')) {
            return i64::from_str_radix(rest, 16).ok();
        }
        if let Some(rest) = t.strip_prefix(['d', 'D']).and_then(|r| r.strip_prefix('\'')).and_then(|r| r.strip_suffix('\'')) {
            return rest.parse().ok();
        }
        if let Some(rest) = t.strip_prefix('.') {
            return rest.parse().ok();
        }
        let up = t.to_ascii_uppercase();
        self.equs.get(&up).copied().or_else(|| self.syms.get(&up).map(|(_, v)| *v))
    }

    /// Operando de registro de archivo: con `BANKMASK(...)` si el registro esta en un banco alto.
    fn file_operand(&mut self, op: &str) -> String {
        let e = self.expr(op);
        match self.value(op) {
            Some(v) if v >= 0x80 => format!("BANKMASK({e})"),
            _ => e,
        }
    }

    /// Operando de bit: el nombre `RP0` de `STATUS,RP0` pasa a `STATUS_RP0_POSN`.
    fn bit_operand(&mut self, reg: &str, bit: &str) -> String {
        let b = bit.trim();
        if b.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && self.value(b).is_none_or(|_| true) && !b.chars().all(|c| c.is_ascii_digit()) {
            let key = format!("{}_{}_POSN", reg.trim().to_ascii_uppercase(), b.to_ascii_uppercase());
            if let Some((name, _)) = self.syms.get(&key) {
                return name.clone();
            }
            self.warn(format!("el bit '{b}' de '{}' no tiene equivalente {}_{}_POSN en el pack: se deja igual", reg.trim(), reg.trim().to_ascii_uppercase(), b.to_ascii_uppercase()));
        }
        self.expr(b)
    }

    // ------------------------------------------------------------------------------------------ salida
    fn open_abs(&mut self, with_org0: bool, lines: &mut Vec<String>) {
        if !self.abs_open {
            self.abs_open = true;
            lines.push("PSECT mpasm_abs,class=CODE,delta=2,abs".to_string());
            if with_org0 {
                lines.push("    ORG 0x0000".to_string());
            }
        }
    }

    fn ensure_processor(&mut self, device: &str, lines: &mut Vec<String>) {
        if !self.processor_emitted {
            self.processor_emitted = true;
            lines.push(format!("PROCESSOR {device}"));
        }
    }

    fn device_name(&self) -> String {
        self.pack.device.name.trim_start_matches("PIC").to_string()
    }

    fn config(&mut self, ops: &[String], lines: &mut Vec<String>, original: &str) {
        // `_CONFIGn, a & b & c` o solo `a & b & c`
        let (mut word_name, mut rest): (Option<String>, Vec<String>) = (None, ops.to_vec());
        if let Some(first) = rest.first() {
            let up = first.to_ascii_uppercase();
            if up.starts_with("_CONFIG") && rest.len() > 1 {
                word_name = Some(up.trim_start_matches('_').to_string());
                rest.remove(0);
            }
        }
        let expr = rest.join(",");
        let mut words: Vec<(String, u16, Vec<String>)> = Vec::new();
        let default_word = self.pack.config.words.first().map(|w| w.name.clone()).unwrap_or_else(|| "CONFIG".to_string());
        let target = word_name.clone().unwrap_or_else(|| default_word.clone());
        for tok in expr.split('&') {
            let t = tok.trim();
            if t.is_empty() {
                continue;
            }
            if let Some(v) = self.value(t) {
                let name = target.clone();
                let slot = self.word_slot(&mut words, &name);
                words[slot].1 = v as u16;
                words[slot].2.push(format!("valor {t}"));
                continue;
            }
            let alias = self.pack.mpasm.as_ref().and_then(|m| m.config.get(&t.to_ascii_uppercase()).or_else(|| m.config.get(t)));
            let Some(a) = alias.cloned() else {
                self.unconverted += 1;
                self.warn(format!("el nombre de configuracion '{t}' no esta en mpasm.json del {}: no se convierte", self.pack.device.name));
                lines.push(format!("; MPASM sin convertir: {t} (en {original})"));
                continue;
            };
            let name = word_name.clone().unwrap_or_else(|| a.word.clone());
            let slot = self.word_slot(&mut words, &name);
            let field = self.pack.config.words.iter().find(|w| w.name == name).and_then(|w| w.fields.iter().find(|f| f.name == a.setting));
            let value = field.and_then(|f| f.names.get(&a.value).or_else(|| f.aliases.get(&a.value)).and_then(|v| v.parse::<u64>().ok()).map(|v| (f.clone(), v)));
            match value {
                Some((f, v)) => {
                    words[slot].1 = f.insert(words[slot].1, v);
                    words[slot].2.push(format!("{} = {}", a.setting, a.value));
                }
                None => {
                    self.unconverted += 1;
                    self.warn(format!("el ajuste {} = {} ('{t}') no esta en config.json del {}", a.setting, a.value, self.pack.device.name));
                    lines.push(format!("; MPASM sin convertir: {t}"));
                }
            }
        }
        for (name, value, parts) in words {
            lines.push(format!("CONFIG {name} = 0x{value:04X}    ; {}", parts.join(", ")));
        }
    }

    /// Palabra de configuracion `name` en construccion (empieza en el valor borrado, todo unos, como MPASM).
    fn word_slot(&self, words: &mut Vec<(String, u16, Vec<String>)>, name: &str) -> usize {
        if let Some(i) = words.iter().position(|w| w.0 == name) {
            return i;
        }
        let erased = self.pack.config.words.iter().find(|w| w.name == name).map(|w| w.default.0 as u16).unwrap_or(0x3FFF);
        words.push((name.to_string(), erased, Vec::new()));
        words.len() - 1
    }

    // ------------------------------------------------------------------------------------------ una linea
    fn line(&mut self, n: usize, raw: &str) {
        self.line_no = n;
        let (code, comment) = strip_comment(raw);
        let comment = comment.trim_end();
        let mut lines: Vec<String> = Vec::new();
        let body = code.trim_end();
        let indented = body.starts_with([' ', '\t']);
        let text = body.trim();
        if text.is_empty() {
            if !comment.is_empty() {
                self.out.push(format!(";{comment}"));
            } else {
                self.out.push(String::new());
            }
            return;
        }
        if text.starts_with('#') {
            self.preprocessor(text, &mut lines);
        } else if self.cblock.is_some() && !text.to_ascii_lowercase().starts_with("endc") {
            self.cblock_line(text, &mut lines);
        } else {
            // etiqueta: en la columna 1, salvo que sea una directiva o una instruccion
            let mut label: Option<String> = None;
            let mut rest = text.to_string();
            if !indented {
                let (first, tail) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
                let low = first.trim_end_matches(':').to_ascii_lowercase();
                let colon = first.ends_with(':');
                if colon || !is_known(&low) {
                    label = Some(first.trim_end_matches(':').to_string());
                    rest = tail.trim().to_string();
                }
            }
            let (mn_raw, ops_str) = rest.split_once(char::is_whitespace).unwrap_or((rest.as_str(), ""));
            let mn = mn_raw.to_ascii_lowercase();
            let ops = split_args(ops_str.trim());
            self.statement(label.as_deref(), &mn, &ops, ops_str.trim(), text, &mut lines);
        }
        if !comment.is_empty() {
            match lines.last_mut() {
                Some(last) if !last.starts_with(';') => last.push_str(&format!("    ;{comment}")),
                _ => lines.push(format!(";{comment}")),
            }
        }
        self.out.extend(lines);
    }

    fn preprocessor(&mut self, text: &str, lines: &mut Vec<String>) {
        let low = text.to_ascii_lowercase();
        if let Some(rest) = low.strip_prefix("#include") {
            let name = rest.trim().trim_matches(|c| c == '<' || c == '>' || c == '"').to_string();
            if name.starts_with('p') && name.ends_with(".inc") {
                let dev = self.device_name();
                self.ensure_processor(&dev, lines);
                lines.push("#include <xc.inc>".to_string());
            } else {
                lines.push(format!("#include \"{name}\""));
            }
        } else if low.starts_with("#define") {
            let body = text["#define".len()..].trim();
            let (name, value) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
            let value = self.expr(value.trim());
            lines.push(format!("#define {name} {value}").trim_end().to_string());
        } else {
            lines.push(text.to_string());
        }
    }

    fn cblock_line(&mut self, text: &str, lines: &mut Vec<String>) {
        let mut addr = self.cblock.unwrap_or(self.cblock_next);
        for item in text.split(',') {
            let item = item.trim();
            if item.is_empty() {
                continue;
            }
            let (name, size) = item.split_once(':').unwrap_or((item, "1"));
            let size = self.value(size).unwrap_or(1);
            lines.push(format!("{} EQU 0x{:02X}", name.trim(), addr));
            self.equs.insert(name.trim().to_ascii_uppercase(), addr);
            addr += size;
        }
        self.cblock = Some(addr);
    }

    fn statement(&mut self, label: Option<&str>, mn: &str, ops: &[String], ops_str: &str, original: &str, lines: &mut Vec<String>) {
        // directivas que llevan la etiqueta como nombre (no se escribe con ':')
        match mn {
            "equ" | "set" => {
                let name = label.unwrap_or("");
                let value = self.expr(ops_str);
                if let Some(v) = self.value(ops_str) {
                    self.equs.insert(name.to_ascii_uppercase(), v);
                }
                lines.push(format!("{name} {} {value}", mn.to_ascii_uppercase()));
                return;
            }
            "macro" => {
                lines.push(format!("{} MACRO {}", label.unwrap_or(""), ops_str).trim_end().to_string());
                return;
            }
            _ => {}
        }
        // una etiqueta sola o delante de una instruccion
        let emits_code = !mn.is_empty() && (FILE_REG.contains(&mn) || LITERAL.contains(&mn) || PLAIN.contains(&mn) || BRANCH.contains(&mn) || PSEUDO.contains(&mn) || matches!(mn, "db" | "dw" | "dt"));
        if label.is_some() && (mn.is_empty() || emits_code) {
            self.open_abs(true, lines);
        }
        if let Some(l) = label {
            lines.push(format!("{l}:"));
        }
        if mn.is_empty() {
            return;
        }
        if emits_code {
            self.open_abs(true, lines);
        }
        match mn {
            m if FILE_REG.contains(&m) => {
                let mut out = Vec::new();
                if let Some(first) = ops.first() {
                    out.push(self.file_operand(first));
                }
                if BIT_OPS.contains(&m) {
                    if let (Some(reg), Some(bit)) = (ops.first(), ops.get(1)) {
                        out.push(self.bit_operand(reg, bit));
                    }
                } else if let Some(dest) = ops.get(1) {
                    out.push(self.expr(dest).to_ascii_lowercase());
                }
                lines.push(format!("    {m} {}", out.join(",")));
            }
            m if LITERAL.contains(&m) || BRANCH.contains(&m) => {
                let e = self.expr(ops_str);
                lines.push(format!("    {m} {e}"));
            }
            m if PLAIN.contains(&m) => lines.push(format!("    {m}")),
            m if PSEUDO.contains(&m) => self.pseudo(m, ops, lines, original),
            "list" => self.list(ops_str, lines),
            "radix" => {
                self.hex_default = !matches!(ops_str.trim().to_ascii_lowercase().as_str(), "dec" | "decimal");
                lines.push(format!("; MPASM: radix {} (los numeros sin prefijo se escriben ya con prefijo)", ops_str.trim()));
            }
            "processor" => {
                let dev = ops_str.trim().to_ascii_uppercase();
                self.ensure_processor(&dev, lines);
            }
            "org" => {
                self.open_abs(false, lines);
                let e = self.expr(ops_str);
                lines.push(format!("    ORG {e}"));
            }
            "end" => lines.push("END".to_string()),
            "cblock" => {
                let start = if ops_str.trim().is_empty() { self.cblock_next } else { self.value(ops_str).unwrap_or(self.cblock_next) };
                self.cblock = Some(start);
            }
            "endc" => {
                if let Some(a) = self.cblock.take() {
                    self.cblock_next = a;
                }
            }
            "__config" => self.config(ops, lines, original),
            "db" | "dw" => {
                let e: Vec<String> = ops.iter().map(|o| self.expr(o)).collect();
                lines.push(format!("    {} {}", mn.to_ascii_uppercase(), e.join(",")));
            }
            "dt" => {
                for o in ops {
                    let e = self.expr(o);
                    lines.push(format!("    retlw {e}"));
                }
            }
            "banksel" | "pagesel" => {
                let e = self.expr(ops_str);
                lines.push(format!("    {} {e}", mn.to_ascii_uppercase()));
            }
            "ifdef" | "ifndef" => {
                self.ifs.push(true);
                lines.push(format!("#{mn} {ops_str}"));
            }
            "if" => {
                self.ifs.push(false);
                let e = self.expr(ops_str);
                lines.push(format!("IF {e}"));
            }
            "else" => lines.push(if self.ifs.last().copied().unwrap_or(false) { "#else".to_string() } else { "ELSE".to_string() }),
            "endif" => lines.push(if self.ifs.pop().unwrap_or(false) { "#endif".to_string() } else { "ENDIF".to_string() }),
            "endm" => lines.push("ENDM".to_string()),
            "include" => lines.push(format!("#include {ops_str}")),
            "errorlevel" | "title" | "subtitle" | "page" | "space" | "nolist" | "messg" => lines.push(format!("; MPASM: {original}")),
            "constant" => {
                for o in ops {
                    if let Some((n, v)) = o.split_once('=') {
                        let e = self.expr(v.trim());
                        if let Some(val) = self.value(v) {
                            self.equs.insert(n.trim().to_ascii_uppercase(), val);
                        }
                        lines.push(format!("{} EQU {e}", n.trim()));
                    }
                }
            }
            "res" | "udata" | "udata_shr" | "code" | "idata" | "de" | "fill" | "__idlocs" | "lcall" | "lgoto" | "variable" | "local" | "exitm" | "error" => {
                let why = match mn {
                    "res" | "udata" | "udata_shr" | "code" | "idata" => "programa relocatable (secciones de MPASM): este conversor solo trata programas absolutos (org/cblock)",
                    "lcall" | "lgoto" => "LCALL/LGOTO no se convierten: usa PAGESEL y CALL/GOTO, o fcall/ljmp de PIC-AS",
                    "de" | "__idlocs" => "datos de EEPROM e IDLOCS no se convierten todavia",
                    _ => "directiva de MPASM sin equivalente directo",
                };
                self.unconv(original, why, lines);
            }
            other => self.unconv(original, &format!("'{other}' no se reconoce como instruccion ni directiva de MPASM"), lines),
        }
    }

    fn list(&mut self, ops_str: &str, lines: &mut Vec<String>) {
        let mut device = None;
        let mut rest = Vec::new();
        for part in ops_str.split(',') {
            let p = part.trim();
            let low = p.to_ascii_lowercase();
            if let Some(d) = low.strip_prefix("p=") {
                device = Some(d.to_ascii_uppercase());
            } else if let Some(r) = low.strip_prefix("r=") {
                self.hex_default = !matches!(r, "dec" | "decimal");
            } else if !p.is_empty() {
                rest.push(p.to_string());
            }
        }
        if let Some(d) = device {
            self.ensure_processor(&d, lines);
        }
        if !rest.is_empty() {
            lines.push(format!("; MPASM: list {}", rest.join(", ")));
        }
    }

    fn pseudo(&mut self, m: &str, ops: &[String], lines: &mut Vec<String>, original: &str) {
        let c = self.bit_flag("C");
        let z = self.bit_flag("Z");
        let f = ops.first().map(|o| self.file_operand(o)).unwrap_or_default();
        let dest = ops.get(1).map(|d| self.expr(d).to_ascii_lowercase()).unwrap_or_else(|| "f".to_string());
        let target = ops.first().map(|o| self.expr(o)).unwrap_or_default();
        let mut push = |s: String| lines.push(format!("    {s}"));
        match m {
            "movfw" => push(format!("movf {f},w")),
            "clrc" => push(format!("bcf STATUS,{c}")),
            "setc" => push(format!("bsf STATUS,{c}")),
            "clrz" => push(format!("bcf STATUS,{z}")),
            "setz" => push(format!("bsf STATUS,{z}")),
            "skpc" => push(format!("btfss STATUS,{c}")),
            "skpnc" => push(format!("btfsc STATUS,{c}")),
            "skpz" => push(format!("btfss STATUS,{z}")),
            "skpnz" => push(format!("btfsc STATUS,{z}")),
            "tstf" => push(format!("movf {f},f")),
            "bc" | "bnc" | "bz" | "bnz" => {
                let (flag, skip) = match m {
                    "bc" => (&c, "btfsc"),
                    "bnc" => (&c, "btfss"),
                    "bz" => (&z, "btfsc"),
                    _ => (&z, "btfss"),
                };
                push(format!("{skip} STATUS,{flag}"));
                push(format!("goto {target}"));
            }
            "negf" => {
                if dest == "w" {
                    push(format!("comf {f},w"));
                    push("addlw 1".to_string());
                } else {
                    push(format!("comf {f},f"));
                    push(format!("incf {f},f"));
                }
            }
            "addcf" => {
                push(format!("btfsc STATUS,{c}"));
                push(format!("incf {f},{dest}"));
            }
            "subcf" => {
                push(format!("btfsc STATUS,{c}"));
                push(format!("decf {f},{dest}"));
            }
            _ => {
                let _ = original;
            }
        }
    }

    fn bit_flag(&self, flag: &str) -> String {
        self.syms.get(&format!("STATUS_{flag}_POSN")).map(|(n, _)| n.clone()).unwrap_or_else(|| (if flag == "C" { "0" } else { "2" }).to_string())
    }
}

/// Convierte el programa de MPASM `src` a PIC-AS con los datos del pack del dispositivo.
pub fn convert(src: &str, pack: &DevicePack) -> Conversion {
    let mut c = Conv::new(pack);
    // el radix puede venir en LIST r=dec antes de que se use: una pasada previa no hace falta, se sigue el orden del programa
    for (i, raw) in src.lines().enumerate() {
        c.line(i + 1, raw);
    }
    let mut text = String::new();
    text.push_str("; Convertido de MPASM a PIC-AS por `pyxpic asm --from-mpasm`. Revisa los avisos y las lineas «MPASM sin convertir».\n");
    text.push_str(&c.out.join("\n"));
    text.push('\n');
    Conversion { text, warnings: c.warnings, unconverted: c.unconverted }
}
