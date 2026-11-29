//! La expresion constante de `#if` y `#elif`: enteros de 64 bits con las reglas de signo de C.

use crate::lexer::{Kind, Token};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Value {
    pub bits: u64,
    pub unsigned: bool,
}

impl Value {
    fn signed(v: i64) -> Value {
        Value { bits: v as u64, unsigned: false }
    }
    fn truth(self) -> bool {
        self.bits != 0
    }
}

pub fn evaluate(tokens: &[Token]) -> Result<Value, String> {
    let mut p = Parser { t: tokens, i: 0 };
    let v = p.conditional(true)?;
    match p.t.get(p.i) {
        None => Ok(v),
        Some(t) => Err(format!("sobra '{}' en la expresion", t.text)),
    }
}

struct Parser<'a> {
    t: &'a [Token],
    i: usize,
}

const LEVELS: &[&[&str]] = &[&["||"], &["&&"], &["|"], &["^"], &["&"], &["==", "!="], &["<", ">", "<=", ">="], &["<<", ">>"], &["+", "-"], &["*", "/", "%"]];

impl Parser<'_> {
    fn peek(&self, p: &str) -> bool {
        self.t.get(self.i).is_some_and(|t| t.is(p))
    }
    fn eat(&mut self, p: &str) -> bool {
        let yes = self.peek(p);
        if yes {
            self.i += 1;
        }
        yes
    }

    /// `live` es falso en el lado que no se evalua: alli una division por cero no es un error.
    fn conditional(&mut self, live: bool) -> Result<Value, String> {
        let c = self.binary(0, live)?;
        if !self.eat("?") {
            return Ok(c);
        }
        let a = self.conditional(live && c.truth())?;
        if !self.eat(":") {
            return Err("falta ':' de '?'".into());
        }
        let b = self.conditional(live && !c.truth())?;
        let unsigned = a.unsigned || b.unsigned;
        Ok(Value { unsigned, ..if c.truth() { a } else { b } })
    }

    fn binary(&mut self, level: usize, live: bool) -> Result<Value, String> {
        if level == LEVELS.len() {
            return self.unary(live);
        }
        let mut left = self.binary(level + 1, live)?;
        loop {
            let Some(op) = LEVELS[level].iter().find(|op| self.peek(op)).copied() else { return Ok(left) };
            self.i += 1;
            let right_live = live && !(op == "||" && left.truth()) && !(op == "&&" && !left.truth());
            let right = self.binary(level + 1, right_live)?;
            left = apply(op, left, right, right_live)?;
        }
    }

    fn unary(&mut self, live: bool) -> Result<Value, String> {
        let Some(t) = self.t.get(self.i) else { return Err("falta un operando".into()) };
        self.i += 1;
        match (t.kind, t.text.as_str()) {
            (Kind::Punct, "+") => self.unary(live),
            (Kind::Punct, "-") => self.unary(live).map(|v| Value { bits: v.bits.wrapping_neg(), ..v }),
            (Kind::Punct, "~") => self.unary(live).map(|v| Value { bits: !v.bits, ..v }),
            (Kind::Punct, "!") => self.unary(live).map(|v| Value::signed(i64::from(!v.truth()))),
            (Kind::Punct, "(") => {
                let v = self.conditional(live)?;
                if !self.eat(")") {
                    return Err("falta ')'".into());
                }
                Ok(v)
            }
            (Kind::Number, text) => number(text),
            (Kind::Char, text) => character(text),
            // todo identificador que queda tras expandir vale 0 (C99 6.10.1)
            (Kind::Ident, _) => Ok(Value::signed(0)),
            (_, text) => Err(format!("'{text}' no vale en una expresion de preprocesador")),
        }
    }
}

fn apply(op: &str, a: Value, b: Value, live: bool) -> Result<Value, String> {
    let unsigned = a.unsigned || b.unsigned;
    let (x, y) = (a.bits, b.bits);
    let (sx, sy) = (x as i64, y as i64);
    let boolean = |v: bool| Ok(Value::signed(i64::from(v)));
    let value = |bits: u64| Ok(Value { bits, unsigned });
    match op {
        "||" => boolean(x != 0 || y != 0),
        "&&" => boolean(x != 0 && y != 0),
        "|" => value(x | y),
        "^" => value(x ^ y),
        "&" => value(x & y),
        "==" => boolean(x == y),
        "!=" => boolean(x != y),
        "<" => boolean(if unsigned { x < y } else { sx < sy }),
        ">" => boolean(if unsigned { x > y } else { sx > sy }),
        "<=" => boolean(if unsigned { x <= y } else { sx <= sy }),
        ">=" => boolean(if unsigned { x >= y } else { sx >= sy }),
        "<<" => Ok(Value { bits: x.wrapping_shl(y as u32), unsigned: a.unsigned }),
        ">>" => Ok(Value { bits: if a.unsigned { x.wrapping_shr(y as u32) } else { sx.wrapping_shr(y as u32) as u64 }, unsigned: a.unsigned }),
        "+" => value(x.wrapping_add(y)),
        "-" => value(x.wrapping_sub(y)),
        "*" => value(x.wrapping_mul(y)),
        "/" | "%" if y == 0 => {
            if live {
                Err("division por cero".into())
            } else {
                value(0)
            }
        }
        "/" => value(if unsigned { x / y } else { sx.wrapping_div(sy) as u64 }),
        "%" => value(if unsigned { x % y } else { sx.wrapping_rem(sy) as u64 }),
        _ => Err(format!("operador '{op}' desconocido")),
    }
}

pub fn number(text: &str) -> Result<Value, String> {
    let lower = text.to_ascii_lowercase();
    let digits = lower.trim_end_matches(['u', 'l']);
    let suffix = &lower[digits.len()..];
    let (radix, body) = if let Some(h) = digits.strip_prefix("0x") {
        (16, h)
    } else if let Some(b) = digits.strip_prefix("0b") {
        (2, b)
    } else if digits.len() > 1 && digits.starts_with('0') {
        (8, &digits[1..])
    } else {
        (10, digits)
    };
    let bits = u64::from_str_radix(body, radix).map_err(|_| format!("'{text}' no es un entero valido"))?;
    Ok(Value { bits, unsigned: suffix.contains('u') || bits > i64::MAX as u64 })
}

fn character(text: &str) -> Result<Value, String> {
    let inner = text.trim_start_matches(['L', 'u', 'U', '8']).trim_matches('\'');
    let mut chars = inner.chars();
    let v = match chars.next() {
        Some('\\') => match chars.next() {
            Some('n') => 10,
            Some('t') => 9,
            Some('r') => 13,
            Some('a') => 7,
            Some('b') => 8,
            Some('f') => 12,
            Some('v') => 11,
            Some('x') => i64::from_str_radix(chars.as_str(), 16).map_err(|_| format!("escape invalido en {text}"))?,
            Some(c) if c.is_digit(8) => i64::from_str_radix(&inner[1..], 8).map_err(|_| format!("escape invalido en {text}"))?,
            Some(c) => c as i64,
            None => return Err(format!("escape invalido en {text}")),
        },
        Some(c) => c as i64,
        None => return Err("literal de caracter vacio".into()),
    };
    Ok(Value::signed(v))
}
