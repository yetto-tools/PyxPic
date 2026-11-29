//! Fase 4 de la traduccion: directivas, macros e inclusiones (C99 6.10).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::expr;
use crate::lexer::{self, Kind, Token};

/// Inclusiones anidadas como mucho (un `#include` de si mismo sin guarda no se queda colgado).
const MAX_DEPTH: usize = 100;
/// Tokens que puede producir una sola expansion antes de darla por desbocada.
const MAX_TOKENS: usize = 4_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub file: String,
    pub line: u32,
    pub code: &'static str,
    pub message: String,
    pub warning: bool,
}

impl std::fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: {}[{}]: {}", self.file, self.line, if self.warning { "warning" } else { "error" }, self.code, self.message)
    }
}

#[derive(Clone, Debug)]
struct Macro {
    /// `None` en una macro sin argumentos.
    params: Option<Vec<String>>,
    variadic: bool,
    body: Vec<Token>,
}

/// De donde salen los encabezados.
#[derive(Default, Clone)]
pub struct Includes {
    /// Carpetas de `-I`, en orden.
    pub dirs: Vec<PathBuf>,
    /// Encabezados del compilador y del dispositivo: se buscan despues de las carpetas.
    pub builtin: BTreeMap<String, String>,
}

pub struct Preprocessor {
    includes: Includes,
    macros: BTreeMap<String, Macro>,
    once: BTreeSet<String>,
    output: Vec<Token>,
    /// Tokens de lineas normales aun sin expandir (una llamada a una macro puede ocupar varias lineas).
    pending: Vec<Token>,
    pub diagnostics: Vec<Diagnostic>,
    depth: usize,
    date: (String, String),
    counter: u32,
}

/// Lo que produce un `#if` abierto.
struct Cond {
    active: bool,
    taken: bool,
    parent: bool,
    seen_else: bool,
    line: u32,
}

impl Preprocessor {
    pub fn new(includes: Includes) -> Preprocessor {
        Preprocessor { includes, macros: BTreeMap::new(), once: BTreeSet::new(), output: Vec::new(), pending: Vec::new(), diagnostics: Vec::new(), depth: 0, date: now(), counter: 0 }
    }

    /// `-D NOMBRE`, `-D NOMBRE=valor` o `-D 'F(x)=x'`.
    pub fn define(&mut self, text: &str) {
        let (name, value) = text.split_once('=').unwrap_or((text, "1"));
        let line = format!("{name} {value}");
        let (lines, _) = lexer::lines(&line, Rc::from("<linea de comandos>"));
        if let Some(tokens) = lines.into_iter().next() {
            self.directive_define(&tokens, 0, "<linea de comandos>");
        }
    }

    pub fn is_defined(&self, name: &str) -> bool {
        self.macros.contains_key(name) || matches!(name, "__FILE__" | "__LINE__" | "__DATE__" | "__TIME__" | "__COUNTER__")
    }

    /// Preprocesa `source` (que se llama `name`) y devuelve los tokens resultantes.
    pub fn run(&mut self, name: &str, source: &str) -> Vec<Token> {
        self.file(name, source, None);
        self.flush();
        std::mem::take(&mut self.output)
    }

    /// Lo que vale la macro `name` al final del archivo, ya expandida (`_XTAL_FREQ`).
    pub fn value_of(&mut self, name: &str) -> Option<Vec<Token>> {
        let body = self.macros.get(name).filter(|m| m.params.is_none())?.body.clone();
        Some(self.expand(body.into(), name))
    }

    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(|d| !d.warning)
    }

    fn error(&mut self, file: &str, line: u32, code: &'static str, message: impl Into<String>) {
        self.diagnostics.push(Diagnostic { file: file.to_string(), line, code, message: message.into(), warning: false });
    }

    fn warn(&mut self, file: &str, line: u32, code: &'static str, message: impl Into<String>) {
        self.diagnostics.push(Diagnostic { file: file.to_string(), line, code, message: message.into(), warning: true });
    }

    fn file(&mut self, name: &str, source: &str, dir: Option<&Path>) {
        let file: Rc<str> = Rc::from(name);
        let dir = dir.map(Path::to_path_buf).or_else(|| Path::new(name).parent().map(Path::to_path_buf));
        let (lines, open_comment) = lexer::lines(source, file);
        if let Some(line) = open_comment {
            self.error(name, line, "PYC1001", "comentario /* sin cerrar");
        }
        let mut conds: Vec<Cond> = Vec::new();
        for mut line in lines {
            let Some(first) = line.first() else { continue };
            let n = first.line;
            let active = conds.last().is_none_or(|c| c.active);
            if !(first.is("#")) {
                if active {
                    self.pending.append(&mut line);
                }
                continue;
            }
            let Some(directive) = line.get(1).cloned() else { continue };
            let rest: Vec<Token> = line.split_off(2.min(line.len()));
            match directive.text.as_str() {
                "if" | "ifdef" | "ifndef" => {
                    let taken = active
                        && match directive.text.as_str() {
                            "if" => {
                                self.flush();
                                self.condition(&rest, name, n)
                            }
                            kind => match rest.first() {
                                Some(t) if t.kind == Kind::Ident => self.is_defined(&t.text) == (kind == "ifdef"),
                                _ => {
                                    self.error(name, n, "PYC1002", format!("#{kind} necesita un nombre"));
                                    false
                                }
                            },
                        };
                    conds.push(Cond { active: taken, taken, parent: active, seen_else: false, line: n });
                }
                "elif" => {
                    let Some(c) = conds.last_mut() else {
                        self.error(name, n, "PYC1003", "#elif sin #if");
                        continue;
                    };
                    let (parent, taken, seen_else) = (c.parent, c.taken, c.seen_else);
                    if seen_else {
                        self.error(name, n, "PYC1003", "#elif despues de #else");
                    }
                    let now_active = parent && !taken && {
                        self.flush();
                        self.condition(&rest, name, n)
                    };
                    if let Some(c) = conds.last_mut() {
                        c.active = now_active;
                        c.taken |= now_active;
                    }
                }
                "else" => match conds.last_mut() {
                    Some(c) if !c.seen_else => {
                        c.active = c.parent && !c.taken;
                        c.taken = true;
                        c.seen_else = true;
                    }
                    Some(_) => self.error(name, n, "PYC1003", "dos #else para el mismo #if"),
                    None => self.error(name, n, "PYC1003", "#else sin #if"),
                },
                "endif" => {
                    if conds.pop().is_none() {
                        self.error(name, n, "PYC1003", "#endif sin #if");
                    }
                }
                _ if !active => {}
                "define" => {
                    self.flush();
                    self.directive_define(&rest, n, name);
                }
                "undef" => {
                    self.flush();
                    match rest.first() {
                        Some(t) if t.kind == Kind::Ident => {
                            self.macros.remove(&t.text);
                        }
                        _ => self.error(name, n, "PYC1002", "#undef necesita un nombre"),
                    }
                }
                "include" => {
                    self.flush();
                    self.include(rest, name, n, dir.as_deref());
                }
                "error" => {
                    let text = render_line(&rest);
                    self.error(name, n, "PYC1010", format!("#error {text}"));
                }
                "warning" => {
                    let text = render_line(&rest);
                    self.warn(name, n, "PYC1011", format!("#warning {text}"));
                }
                "pragma" => {
                    if rest.first().is_some_and(|t| t.text == "once") {
                        self.once.insert(name.to_string());
                    } else {
                        self.flush();
                        self.output.push(Token::new(Kind::Pragma, format!("#pragma {}", render_line(&rest)), false, n, directive.file.clone()));
                    }
                }
                "line" => self.warn(name, n, "PYC1012", "#line se ignora: los avisos dan la linea real del archivo"),
                other => self.error(name, n, "PYC1004", format!("directiva '#{other}' desconocida")),
            }
        }
        for c in conds {
            self.error(name, c.line, "PYC1003", "#if sin #endif");
        }
    }

    // ---- directivas -------------------------------------------------------------------------------

    fn directive_define(&mut self, rest: &[Token], line: u32, file: &str) {
        let Some(name) = rest.first().filter(|t| t.kind == Kind::Ident) else {
            return self.error(file, line, "PYC1002", "#define necesita un nombre");
        };
        if name.text == "defined" {
            return self.error(file, line, "PYC1002", "'defined' no puede ser una macro");
        }
        let mut i = 1;
        let mut params = None;
        let mut variadic = false;
        // es una funcion solo si el '(' va pegado al nombre
        if rest.get(1).is_some_and(|t| t.is("(") && !t.space) {
            let mut list = Vec::new();
            i = 2;
            loop {
                match rest.get(i) {
                    Some(t) if t.is(")") => break,
                    Some(t) if t.kind == Kind::Ident && !variadic => {
                        list.push(t.text.clone());
                        if rest.get(i + 1).is_some_and(|d| d.is("...")) {
                            variadic = true; // la forma GNU `nombre...`
                            i += 1;
                        }
                    }
                    Some(t) if t.is("...") && !variadic => {
                        list.push("__VA_ARGS__".into());
                        variadic = true;
                    }
                    _ => return self.error(file, line, "PYC1002", format!("parametros mal escritos en la macro '{}'", name.text)),
                }
                i += 1;
                if rest.get(i).is_some_and(|t| t.is(",")) {
                    i += 1;
                } else if !rest.get(i).is_some_and(|t| t.is(")")) {
                    return self.error(file, line, "PYC1002", format!("falta ')' en los parametros de '{}'", name.text));
                }
            }
            i += 1;
            params = Some(list);
        }
        let mut body: Vec<Token> = rest[i.min(rest.len())..].to_vec();
        if let Some(first) = body.first_mut() {
            first.space = false;
        }
        if body.first().is_some_and(|t| t.is("##")) || body.last().is_some_and(|t| t.is("##")) {
            return self.error(file, line, "PYC1005", "'##' no puede estar al principio ni al final de una macro");
        }
        if let Some(p) = &params {
            for (k, t) in body.iter().enumerate() {
                if t.is("#") && !body.get(k + 1).is_some_and(|n| p.contains(&n.text)) {
                    return self.error(file, line, "PYC1005", "'#' debe ir seguido de un parametro de la macro");
                }
            }
        }
        let new = Macro { params, variadic, body };
        if let Some(old) = self.macros.get(&name.text) {
            let same =
                old.params == new.params && old.variadic == new.variadic && old.body.len() == new.body.len() && old.body.iter().zip(&new.body).all(|(a, b)| a.text == b.text && a.space == b.space);
            if !same {
                self.warn(file, line, "PYC1013", format!("la macro '{}' se vuelve a definir con otro valor", name.text));
            }
        }
        self.macros.insert(name.text.clone(), new);
    }

    fn include(&mut self, rest: Vec<Token>, file: &str, line: u32, dir: Option<&Path>) {
        // la forma `#include MACRO` se expande antes
        let rest = match rest.first() {
            Some(t) if t.kind == Kind::Ident => self.expand(rest.into(), file),
            _ => rest,
        };
        let (target, quoted) = match rest.first() {
            Some(t) if t.kind == Kind::Str => (t.text.trim_matches('"').to_string(), true),
            Some(t) if t.is("<") => match rest.iter().position(|t| t.is(">")) {
                Some(end) => (rest[1..end].iter().map(|t| t.text.as_str()).collect(), false),
                None => return self.error(file, line, "PYC1006", "falta '>' en #include"),
            },
            _ => return self.error(file, line, "PYC1006", "#include espera \"archivo\" o <archivo>"),
        };
        let mut candidates: Vec<PathBuf> = Vec::new();
        if quoted {
            if let Some(d) = dir {
                candidates.push(d.join(&target));
            }
        }
        candidates.extend(self.includes.dirs.iter().map(|d| d.join(&target)));
        let (name, text, from) = match candidates.iter().find_map(|p| std::fs::read(p).ok().map(|b| (p.clone(), b))) {
            Some((path, bytes)) => {
                let parent = path.parent().map(Path::to_path_buf);
                (path.to_string_lossy().replace('\\', "/"), String::from_utf8_lossy(&bytes).into_owned(), parent)
            }
            None => match self.includes.builtin.get(&target) {
                Some(text) => (format!("<{target}>"), text.clone(), None),
                None => return self.error(file, line, "PYC1007", format!("no se encuentra el archivo '{target}' de #include")),
            },
        };
        if self.once.contains(&name) {
            return;
        }
        if self.depth >= MAX_DEPTH {
            return self.error(file, line, "PYC1008", format!("'{target}': demasiados #include anidados (se incluye a si mismo?)"));
        }
        self.depth += 1;
        self.file(&name, &text, from.as_deref());
        self.flush();
        self.depth -= 1;
    }

    fn condition(&mut self, rest: &[Token], file: &str, line: u32) -> bool {
        // `defined X` y `defined(X)` se resuelven antes de expandir
        let mut tokens = Vec::new();
        let mut i = 0;
        while i < rest.len() {
            if rest[i].kind == Kind::Ident && rest[i].text == "defined" {
                let paren = rest.get(i + 1).is_some_and(|t| t.is("("));
                let at = i + if paren { 2 } else { 1 };
                match rest.get(at) {
                    Some(t) if t.kind == Kind::Ident && (!paren || rest.get(at + 1).is_some_and(|c| c.is(")"))) => {
                        let v = if self.is_defined(&t.text) { "1" } else { "0" };
                        tokens.push(Token::new(Kind::Number, v, true, t.line, t.file.clone()));
                        i = at + if paren { 2 } else { 1 };
                        continue;
                    }
                    _ => {
                        self.error(file, line, "PYC1009", "'defined' necesita un nombre");
                        return false;
                    }
                }
            }
            tokens.push(rest[i].clone());
            i += 1;
        }
        let expanded = self.expand(tokens.into(), file);
        match expr::evaluate(&expanded) {
            Ok(v) => v.bits != 0,
            Err(e) => {
                self.error(file, line, "PYC1009", format!("#if: {e}"));
                false
            }
        }
    }

    // ---- expansion de macros ----------------------------------------------------------------------

    fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let pending: VecDeque<Token> = std::mem::take(&mut self.pending).into();
        let file = pending[0].file.clone();
        let mut out = self.expand(pending, &file);
        self.output.append(&mut out);
    }

    fn expand(&mut self, mut input: VecDeque<Token>, file: &str) -> Vec<Token> {
        let mut out = Vec::new();
        let mut steps = 0usize;
        while let Some(t) = input.pop_front() {
            steps += 1;
            if steps > MAX_TOKENS {
                self.error(file, t.line, "PYC1014", "la expansion de macros no termina");
                break;
            }
            if t.kind != Kind::Ident || t.hide.contains(&t.text) {
                out.push(t);
                continue;
            }
            if let Some(builtin) = self.builtin(&t) {
                out.push(builtin);
                continue;
            }
            let Some(m) = self.macros.get(&t.text).cloned() else {
                out.push(t);
                continue;
            };
            let (replacement, hide) = match &m.params {
                None => {
                    let mut hide = (*t.hide).clone();
                    hide.insert(t.text.clone());
                    (self.substitute(&m, &[], &t, file), hide)
                }
                Some(params) => {
                    if !input.front().is_some_and(|n| n.is("(")) {
                        out.push(t); // el nombre de una macro con argumentos sin '(' no se expande
                        continue;
                    }
                    input.pop_front();
                    let mut args: Vec<Vec<Token>> = vec![Vec::new()];
                    let mut level = 0;
                    let close = loop {
                        let Some(a) = input.pop_front() else {
                            self.error(file, t.line, "PYC1015", format!("falta ')' en la llamada a la macro '{}'", t.text));
                            return out;
                        };
                        if a.is(")") && level == 0 {
                            break a;
                        }
                        if a.is("(") {
                            level += 1;
                        } else if a.is(")") {
                            level -= 1;
                        }
                        // en una macro variable, las comas sobrantes son parte del ultimo argumento
                        if a.is(",") && level == 0 && !(m.variadic && args.len() == params.len()) {
                            args.push(Vec::new());
                        } else {
                            args.last_mut().expect("hay al menos uno").push(a);
                        }
                    };
                    if params.is_empty() && args.len() == 1 && args[0].is_empty() {
                        args.clear();
                    }
                    if m.variadic && args.len() + 1 == params.len() {
                        args.push(Vec::new());
                    }
                    if args.len() != params.len() {
                        self.error(file, t.line, "PYC1015", format!("la macro '{}' espera {} argumentos y recibe {}", t.text, params.len(), args.len()));
                        out.push(t);
                        continue;
                    }
                    let mut hide: BTreeSet<String> = t.hide.intersection(&close.hide).cloned().collect();
                    hide.insert(t.text.clone());
                    (self.substitute(&m, &args, &t, file), hide)
                }
            };
            for (k, mut r) in replacement.into_iter().enumerate().rev() {
                let mut h = (*r.hide).clone();
                h.extend(hide.iter().cloned());
                r.hide = Rc::new(h);
                r.line = t.line;
                r.file = t.file.clone();
                if k == 0 {
                    r.space = t.space;
                }
                input.push_front(r);
            }
        }
        out
    }

    fn builtin(&mut self, t: &Token) -> Option<Token> {
        let (kind, text) = match t.text.as_str() {
            "__LINE__" => (Kind::Number, t.line.to_string()),
            "__FILE__" => (Kind::Str, quote(&t.file)),
            "__DATE__" => (Kind::Str, quote(&self.date.0)),
            "__TIME__" => (Kind::Str, quote(&self.date.1)),
            "__COUNTER__" => {
                let n = self.counter;
                self.counter += 1;
                (Kind::Number, n.to_string())
            }
            _ => return None,
        };
        Some(Token::new(kind, text, t.space, t.line, t.file.clone()))
    }

    /// El cuerpo de la macro con los argumentos puestos, resueltos `#` y `##`.
    fn substitute(&mut self, m: &Macro, args: &[Vec<Token>], call: &Token, file: &str) -> Vec<Token> {
        let params = m.params.as_deref().unwrap_or(&[]);
        let index = |t: &Token| if t.kind == Kind::Ident { params.iter().position(|p| *p == t.text) } else { None };
        let body = &m.body;
        let mut out: Vec<Token> = Vec::new();
        // el operando izquierdo del siguiente '##' fue un argumento vacio
        let mut empty_left = false;
        let mut i = 0;
        while i < body.len() {
            let t = &body[i];
            if t.is("#") && m.params.is_some() {
                if let Some(p) = body.get(i + 1).and_then(index) {
                    out.push(Token::new(Kind::Str, stringize(&args[p]), t.space, call.line, call.file.clone()));
                    i += 2;
                    empty_left = false;
                    continue;
                }
            }
            if t.is("##") {
                let right = &body[i + 1];
                let right_arg = index(right);
                let mut tokens: Vec<Token> = match right_arg {
                    Some(p) => args[p].clone(),
                    None if right.is("#") && m.params.is_some() => {
                        let p = body.get(i + 2).and_then(index).expect("comprobado al definir");
                        i += 1;
                        vec![Token::new(Kind::Str, stringize(&args[p]), false, call.line, call.file.clone())]
                    }
                    None => vec![right.clone()],
                };
                // extension GNU: `, ## __VA_ARGS__` quita la coma si no hay argumentos
                let gnu_comma = m.variadic && right_arg == Some(params.len() - 1) && out.last().is_some_and(|l| l.is(",")) && body[i - 1].is(",");
                if gnu_comma {
                    if tokens.is_empty() {
                        out.pop();
                    }
                    out.append(&mut tokens);
                } else if !tokens.is_empty() {
                    if empty_left || out.is_empty() {
                        out.append(&mut tokens);
                    } else {
                        let left = out.pop().expect("no vacio");
                        let first = tokens.remove(0);
                        let glued = format!("{}{}", left.text, first.text);
                        let (lines, _) = lexer::lines(&glued, call.file.clone());
                        match lines.into_iter().next() {
                            Some(mut l) if l.len() == 1 => {
                                let mut new = l.remove(0);
                                new.space = left.space;
                                out.push(new);
                            }
                            _ => {
                                self.error(file, call.line, "PYC1016", format!("'{}' y '{}' no forman un solo token con '##'", left.text, first.text));
                                out.push(left);
                                out.push(first);
                            }
                        }
                        out.append(&mut tokens);
                    }
                    empty_left = false;
                }
                i += 2;
                continue;
            }
            let before_paste = body.get(i + 1).is_some_and(|n| n.is("##"));
            match index(t) {
                Some(p) => {
                    // junto a '##' el argumento va tal cual; en el resto, ya expandido
                    let mut tokens = if before_paste { args[p].clone() } else { self.expand(args[p].clone().into(), file) };
                    empty_left = tokens.is_empty();
                    if let Some(first) = tokens.first_mut() {
                        first.space = t.space;
                    }
                    out.append(&mut tokens);
                }
                None => {
                    out.push(t.clone());
                    empty_left = false;
                }
            }
            i += 1;
        }
        out
    }
}

fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// El operador `#`: el argumento escrito como cadena.
fn stringize(tokens: &[Token]) -> String {
    let mut s = String::from("\"");
    for (k, t) in tokens.iter().enumerate() {
        if k > 0 && t.space {
            s.push(' ');
        }
        if matches!(t.kind, Kind::Str | Kind::Char) {
            s.push_str(&t.text.replace('\\', "\\\\").replace('"', "\\\""));
        } else {
            s.push_str(&t.text);
        }
    }
    s.push('"');
    s
}

fn render_line(tokens: &[Token]) -> String {
    let mut s = String::new();
    for (k, t) in tokens.iter().enumerate() {
        if k > 0 && t.space {
            s.push(' ');
        }
        s.push_str(&t.text);
    }
    s
}

/// El texto preprocesado: cada linea del fuente en su linea, sin juntar tokens que se leerian distinto.
pub fn render(tokens: &[Token]) -> String {
    let mut out = String::new();
    let mut previous: Option<&Token> = None;
    for t in tokens {
        if let Some(p) = previous {
            if p.line != t.line || p.file != t.file || t.kind == Kind::Pragma || p.kind == Kind::Pragma {
                out.push('\n');
            } else if t.space || glues(p, t) {
                out.push(' ');
            }
        }
        out.push_str(&t.text);
        previous = Some(t);
    }
    if previous.is_some() {
        out.push('\n');
    }
    out
}

fn glues(a: &Token, b: &Token) -> bool {
    let (lines, _) = lexer::lines(&format!("{}{}", a.text, b.text), a.file.clone());
    !matches!(lines.first().map(Vec::as_slice), Some([x, y]) if x.text == a.text && y.text == b.text)
}

/// `__DATE__` ("Nov 29 2026") y `__TIME__` ("12:34:56"), en UTC.
fn now() -> (String, String) {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    // dias desde 1970-01-01 a fecha civil
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let names = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    (format!("{} {day:2} {year}", names[(month - 1) as usize]), format!("{:02}:{:02}:{:02}", rem / 3600, rem / 60 % 60, rem % 60))
}
