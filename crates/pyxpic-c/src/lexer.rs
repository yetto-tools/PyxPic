//! Fases 1 a 3 de la traduccion de C: lineas empalmadas, comentarios y tokens de preprocesado.

use std::collections::BTreeSet;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ident,
    Number,
    Str,
    Char,
    Punct,
    /// Un `#pragma` entero, que pasa a la salida sin expandir.
    Pragma,
    Other,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: Kind,
    pub text: String,
    /// Habia un espacio o un comentario delante.
    pub space: bool,
    pub line: u32,
    pub file: Rc<str>,
    /// Macros que ya no se expanden en este token (evita la recursion).
    pub(crate) hide: Rc<BTreeSet<String>>,
}

impl Token {
    pub(crate) fn new(kind: Kind, text: impl Into<String>, space: bool, line: u32, file: Rc<str>) -> Token {
        Token { kind, text: text.into(), space, line, file, hide: Rc::default() }
    }

    pub fn is(&self, punct: &str) -> bool {
        self.kind == Kind::Punct && self.text == punct
    }
}

/// De mas largo a mas corto: el lexer toma el primero que coincide.
const PUNCTUATORS: &[&str] = &[
    "...", "<<=", ">>=", "->", "++", "--", "<<", ">>", "<=", ">=", "==", "!=", "&&", "||", "*=", "/=", "%=", "+=", "-=", "&=", "^=", "|=", "##", "[", "]", "(", ")", "{", "}", ".", "&", "*", "+", "-",
    "~", "!", "/", "%", "<", ">", "^", "|", "?", ":", ";", "=", ",", "#",
];

/// El texto sin los `\` de fin de linea ni comentarios, con la linea de origen de cada caracter.
fn clean(source: &str) -> (Vec<(char, u32)>, Option<u32>) {
    let mut spliced = Vec::with_capacity(source.len());
    let chars: Vec<char> = source.chars().filter(|&c| c != '\r').collect();
    let (mut i, mut line) = (0, 1u32);
    while i < chars.len() {
        if chars[i] == '\\' && chars.get(i + 1) == Some(&'\n') {
            i += 2;
            line += 1;
            continue;
        }
        spliced.push((chars[i], line));
        if chars[i] == '\n' {
            line += 1;
        }
        i += 1;
    }
    let mut out = Vec::with_capacity(spliced.len());
    let mut i = 0;
    let mut quote: Option<char> = None;
    while i < spliced.len() {
        let (c, line) = spliced[i];
        let next = spliced.get(i + 1).map(|x| x.0);
        if let Some(q) = quote {
            out.push((c, line));
            if c == '\\' && i + 1 < spliced.len() {
                out.push(spliced[i + 1]);
                i += 2;
                continue;
            }
            if c == q || c == '\n' {
                quote = None;
            }
            i += 1;
        } else if c == '/' && next == Some('/') {
            while i < spliced.len() && spliced[i].0 != '\n' {
                i += 1;
            }
            out.push((' ', line));
        } else if c == '/' && next == Some('*') {
            let mut j = i + 2;
            while j + 1 < spliced.len() && !(spliced[j].0 == '*' && spliced[j + 1].0 == '/') {
                j += 1;
            }
            if j + 1 >= spliced.len() {
                return (out, Some(line)); // comentario sin cerrar
            }
            out.push((' ', line));
            i = j + 2;
        } else {
            if c == '"' || c == '\'' {
                quote = Some(c);
            }
            out.push((c, line));
            i += 1;
        }
    }
    (out, None)
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$'
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// Las lineas logicas de un archivo, cada una con sus tokens. El segundo valor es la linea de un comentario sin cerrar.
pub fn lines(source: &str, file: Rc<str>) -> (Vec<Vec<Token>>, Option<u32>) {
    let (chars, open_comment) = clean(source);
    let mut all = Vec::new();
    let mut current = Vec::new();
    let mut space = false;
    let mut i = 0;
    let at = |i: usize| chars.get(i).map_or('\0', |x| x.0);
    while i < chars.len() {
        let (c, line) = chars[i];
        if c == '\n' {
            all.push(std::mem::take(&mut current));
            space = false;
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            space = true;
            i += 1;
            continue;
        }
        let start = i;
        let kind;
        // literales de caracter y de cadena, con sus prefijos
        let prefix = if matches!(c, 'L' | 'u' | 'U') {
            if matches!(at(i + 1), '"' | '\'') {
                Some(1)
            } else if c == 'u' && at(i + 1) == '8' && matches!(at(i + 2), '"' | '\'') {
                Some(2)
            } else {
                None
            }
        } else if matches!(c, '"' | '\'') {
            Some(0)
        } else {
            None
        };
        if let Some(p) = prefix {
            let q = at(i + p);
            i += p + 1;
            while i < chars.len() && at(i) != q && at(i) != '\n' {
                i += if at(i) == '\\' { 2 } else { 1 };
            }
            if at(i) == q {
                i += 1;
                kind = if q == '"' { Kind::Str } else { Kind::Char };
            } else {
                kind = Kind::Other; // sin cerrar: legal en una rama no activa
            }
        } else if is_ident_start(c) {
            while is_ident_char(at(i)) {
                i += 1;
            }
            kind = Kind::Ident;
        } else if c.is_ascii_digit() || (c == '.' && at(i + 1).is_ascii_digit()) {
            // pp-number: tambien traga sufijos y exponentes (1.5e+3, 0x1p-2, 10UL)
            i += 1;
            loop {
                if matches!(at(i), 'e' | 'E' | 'p' | 'P') && matches!(at(i + 1), '+' | '-') {
                    i += 2;
                } else if is_ident_char(at(i)) || at(i) == '.' {
                    i += 1;
                } else {
                    break;
                }
            }
            kind = Kind::Number;
        } else if let Some(p) = PUNCTUATORS.iter().find(|p| p.chars().enumerate().all(|(k, pc)| at(i + k) == pc)) {
            i += p.len();
            kind = Kind::Punct;
        } else {
            i += 1;
            kind = Kind::Other;
        }
        let text: String = chars[start..i.min(chars.len())].iter().map(|x| x.0).collect();
        current.push(Token::new(kind, text, space, line, file.clone()));
        space = false;
    }
    if !current.is_empty() {
        all.push(current);
    }
    (all, open_comment)
}
