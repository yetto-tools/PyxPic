//! Las declaraciones del encabezado del dispositivo: registros (`extern volatile unsigned char X __at(a)`), bits sueltos (`__bit`) y las
//! `union`/`struct` de campos (`PORTBbits.RB0`). Lee solo esas formas; el analizador de C completo es la etapa 2.

use std::collections::BTreeMap;

use crate::expr;
use crate::lexer::{Kind, Token};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Register {
    /// Direccion de 9 bits.
    pub address: u16,
    /// Bytes que ocupa.
    pub size: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    /// Primer bit, contado desde el byte bajo de la variable.
    pub offset: u8,
    pub width: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceSymbols {
    /// `PORTB`, `CCPR1`...
    pub registers: BTreeMap<String, Register>,
    /// `PORTBbits` -> su direccion y sus campos.
    pub structs: BTreeMap<String, (u16, Vec<Field>)>,
    /// `RB0` (`__bit`) -> direccion de bit (direccion del registro * 8 + numero de bit).
    pub bits: BTreeMap<String, u16>,
}

impl DeviceSymbols {
    /// `PORTBbits.RB0` -> (direccion del byte, bit, ancho).
    pub fn field(&self, variable: &str, name: &str) -> Option<(u16, u8, u8)> {
        let (address, fields) = self.structs.get(variable)?;
        let f = fields.iter().find(|f| f.name == name)?;
        Some((address + u16::from(f.offset / 8), f.offset % 8, f.width))
    }
}

struct Reader<'a> {
    t: &'a [Token],
    i: usize,
}

impl Reader<'_> {
    fn text(&self, at: usize) -> &str {
        self.t.get(self.i + at).map_or("", |t| t.text.as_str())
    }
    fn next(&mut self) -> Option<&Token> {
        let t = self.t.get(self.i);
        self.i += 1;
        t
    }
    fn expect(&mut self, text: &str) -> Result<(), String> {
        match self.next() {
            Some(t) if t.text == text => Ok(()),
            Some(t) => Err(format!("{}:{}: se esperaba '{text}' y hay '{}'", t.file, t.line, t.text)),
            None => Err(format!("se esperaba '{text}' al final del archivo")),
        }
    }
    /// Hasta el `;` de este nivel, incluido; un cuerpo `{...}` de funcion tambien termina la declaracion.
    fn skip_declaration(&mut self) {
        let mut depth = 0i32;
        while let Some(t) = self.next() {
            match t.text.as_str() {
                "(" | "{" | "[" => depth += 1,
                ")" | "]" => depth -= 1,
                "}" => {
                    depth -= 1;
                    if depth <= 0 && self.text(0) != ";" && !matches!(self.t.get(self.i).map(|t| t.kind), Some(Kind::Ident)) {
                        return;
                    }
                }
                ";" if depth <= 0 => return,
                _ => {}
            }
        }
    }

    /// El cuerpo de una `union` o `struct` (tras `{`): los campos y cuantos bits ocupa.
    fn aggregate(&mut self, union: bool) -> Result<(Vec<Field>, u16), String> {
        let mut fields = Vec::new();
        let (mut at, mut size) = (0u16, 0u16);
        while self.text(0) != "}" {
            let (mut inner, used) = if matches!(self.text(0), "struct" | "union") {
                let is_union = self.text(0) == "union";
                self.i += 1;
                self.expect("{")?;
                let r = self.aggregate(is_union)?;
                if self.t.get(self.i).is_some_and(|t| t.kind == Kind::Ident) {
                    self.i += 1;
                }
                self.expect(";")?;
                r
            } else {
                // `unsigned [int|char|short] [nombre] [: ancho];`
                let mut unit = 16u16;
                while matches!(self.text(0), "unsigned" | "signed" | "int" | "char" | "short" | "volatile") {
                    if self.text(0) == "char" {
                        unit = 8;
                    }
                    self.i += 1;
                }
                let name = match self.t.get(self.i) {
                    Some(t) if t.kind == Kind::Ident => {
                        self.i += 1;
                        Some(t.text.clone())
                    }
                    _ => None,
                };
                let width = if self.text(0) == ":" {
                    self.i += 1;
                    let Some(n) = self.next() else { return Err("falta el ancho de un campo de bits".into()) };
                    expr::number(&n.text)?.bits as u16
                } else {
                    unit
                };
                self.expect(";")?;
                (name.map(|n| vec![Field { name: n, offset: 0, width: width as u8 }]).unwrap_or_default(), width)
            };
            for f in &mut inner {
                f.offset += at as u8;
            }
            fields.append(&mut inner);
            if union {
                size = size.max(used);
            } else {
                at += used;
                size = at;
            }
        }
        self.expect("}")?;
        Ok((fields, size))
    }
}

/// Lee las declaraciones del dispositivo de la salida del preprocesador.
pub fn read(tokens: &[Token]) -> Result<DeviceSymbols, String> {
    let mut r = Reader { t: tokens, i: 0 };
    let mut out = DeviceSymbols::default();
    let mut types: BTreeMap<String, (Vec<Field>, u16)> = BTreeMap::new();
    while let Some(t) = r.t.get(r.i) {
        if t.kind == Kind::Pragma {
            r.i += 1;
            continue;
        }
        if t.text == "typedef" && matches!(r.text(1), "union" | "struct") && r.text(2) == "{" {
            let union = r.text(1) == "union";
            r.i += 3;
            let body = r.aggregate(union)?;
            let Some(name) = r.next().map(|t| t.text.clone()) else { return Err("typedef sin nombre".into()) };
            r.expect(";")?;
            types.insert(name, body);
            continue;
        }
        if t.text == "extern" && r.text(1) == "volatile" {
            let start = r.i;
            r.i += 2;
            let mut words = Vec::new();
            while !matches!(r.text(0), "__at" | ";" | "(" | "") {
                words.push(r.text(0).to_string());
                r.i += 1;
            }
            if r.text(0) == "__at" && r.text(1) == "(" && words.len() >= 2 {
                let address = expr::number(r.text(2))?.bits as u16;
                r.i += 3;
                r.expect(")")?;
                r.expect(";")?;
                let name = words.pop().expect("comprobado");
                let ty = words.join(" ");
                match ty.as_str() {
                    "__bit" => {
                        out.bits.insert(name, address);
                    }
                    "unsigned char" => {
                        out.registers.insert(name, Register { address, size: 1 });
                    }
                    "unsigned short" => {
                        out.registers.insert(name, Register { address, size: 2 });
                    }
                    _ => match types.get(&ty) {
                        Some((fields, _)) => {
                            out.structs.insert(name, (address, fields.clone()));
                        }
                        None => return Err(format!("tipo '{ty}' desconocido en la declaracion de {name}")),
                    },
                }
                continue;
            }
            r.i = start;
        }
        r.skip_declaration();
    }
    Ok(out)
}
