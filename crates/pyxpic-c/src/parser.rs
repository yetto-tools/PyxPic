//! Analizador sintactico del subconjunto de C. Lo que no se admite es un error con su linea (`PYC2001`), nunca se ignora.
//! Las declaraciones de registros del encabezado del dispositivo se saltan: sus nombres salen de `decls`.

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::*;
use crate::expr;
use crate::lexer::{Kind, Token};
use crate::pp::Diagnostic;

/// Lo que lee un declarador: tipo, nombre y el tamano de arreglo si ya se leyo.
type Declarator = (CType, String, Option<Option<Box<Expr>>>);

pub struct Parser<'a> {
    t: &'a [Token],
    i: usize,
    typedefs: BTreeMap<String, CType>,
    /// Los `typedef union {...}` del dispositivo: solo se usan en las declaraciones que se saltan.
    opaque: BTreeSet<String>,
    /// Etiquetas de `struct`/`union` -> numero en `unit.structs`.
    tags: BTreeMap<String, u16>,
    unit: Unit,
}

#[derive(Clone, Copy, Default)]
struct Specifiers {
    is_static: bool,
    is_const: bool,
    is_extern: bool,
    is_typedef: bool,
    is_interrupt: bool,
    is_persistent: bool,
    is_eeprom: bool,
}

type Result<T> = std::result::Result<T, Diagnostic>;

const KEYWORDS: &[&str] = &[
    "auto",
    "break",
    "case",
    "char",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extern",
    "float",
    "for",
    "goto",
    "if",
    "inline",
    "int",
    "long",
    "register",
    "restrict",
    "return",
    "short",
    "signed",
    "sizeof",
    "static",
    "struct",
    "switch",
    "typedef",
    "union",
    "unsigned",
    "void",
    "volatile",
    "while",
    "_Bool",
    "_Noreturn",
    "__bit",
    "__int24",
    "__uint24",
    "__interrupt",
    "__at",
    "__persistent",
    "__near",
    "__far",
    "__bank",
    "__section",
    "__attribute__",
    "__ram",
    "__rom",
    "__eeprom",
    "__EEPROM_DATA",
    "__reentrant",
    "__nonreentrant",
    "__pack",
    "asm",
    "__asm",
];

pub fn parse(tokens: &[Token]) -> std::result::Result<Unit, Diagnostic> {
    let mut p = Parser { t: tokens, i: 0, typedefs: BTreeMap::new(), opaque: BTreeSet::new(), tags: BTreeMap::new(), unit: Unit::default() };
    while p.i < p.t.len() {
        p.external()?;
    }
    Ok(p.unit)
}

impl Parser<'_> {
    fn text(&self) -> &str {
        self.at(0)
    }
    fn at(&self, k: usize) -> &str {
        self.t.get(self.i + k).map_or("", |t| t.text.as_str())
    }
    fn line(&self) -> u32 {
        self.t.get(self.i).or(self.t.last()).map_or(0, |t| t.line)
    }
    fn error<T>(&self, message: impl Into<String>) -> Result<T> {
        let t = self.t.get(self.i).or(self.t.last());
        Err(Diagnostic { file: t.map_or(String::new(), |t| t.file.to_string()), line: t.map_or(0, |t| t.line), code: "PYC2001", message: message.into(), warning: false })
    }
    fn unsupported<T>(&self, what: &str) -> Result<T> {
        self.error(format!("PyPxic todavia no admite {what} en C (docs/plan-c.md)"))
    }
    fn eat(&mut self, text: &str) -> bool {
        let yes = self.text() == text;
        if yes {
            self.i += 1;
        }
        yes
    }
    fn expect(&mut self, text: &str) -> Result<()> {
        if self.eat(text) {
            Ok(())
        } else {
            let found = if self.i < self.t.len() { format!("'{}'", self.text()) } else { "el final del archivo".to_string() };
            self.error(format!("se esperaba '{text}' y hay {found}"))
        }
    }
    fn identifier(&mut self) -> Result<String> {
        match self.t.get(self.i) {
            Some(t) if t.kind == Kind::Ident && !KEYWORDS.contains(&t.text.as_str()) => {
                self.i += 1;
                Ok(t.text.clone())
            }
            _ => self.error(format!("se esperaba un nombre y hay '{}'", self.text())),
        }
    }
    /// Salta un grupo que empieza en `(`, `[` o `{`.
    fn skip_group(&mut self) {
        let mut depth = 0i32;
        while self.i < self.t.len() {
            match self.text() {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth -= 1,
                _ => {}
            }
            self.i += 1;
            if depth <= 0 {
                return;
            }
        }
    }

    fn pragma(&mut self) -> Result<()> {
        let t = &self.t[self.i];
        let line = t.line;
        let body = t.text.trim_start_matches("#pragma").trim().to_string();
        if let Some(rest) = body.strip_prefix("config") {
            // `#pragma config A = B, C = D`
            for part in rest.split(',') {
                let Some((name, value)) = part.split_once('=') else {
                    return self.error(format!("#pragma config se escribe NOMBRE = VALOR, no '{}'", part.trim()));
                };
                let clean = |s: &str| s.split_whitespace().collect::<String>();
                self.unit.config.push((clean(name), clean(value), line));
            }
        }
        // los demas #pragma son avisos para XC8 (warning, intrinsic...): no cambian el programa
        self.i += 1;
        Ok(())
    }

    // ---- declaraciones ------------------------------------------------------------------------------

    fn is_type_start(&self) -> bool {
        matches!(
            self.text(),
            "void"
                | "char"
                | "short"
                | "int"
                | "long"
                | "signed"
                | "unsigned"
                | "float"
                | "double"
                | "const"
                | "volatile"
                | "static"
                | "extern"
                | "register"
                | "auto"
                | "typedef"
                | "struct"
                | "union"
                | "enum"
                | "_Bool"
                | "__bit"
                | "__int24"
                | "__uint24"
                | "inline"
                | "_Noreturn"
                | "__interrupt"
                | "__persistent"
                | "__near"
                | "__far"
                | "__bank"
                | "__section"
                | "__attribute__"
                | "__ram"
                | "__rom"
                | "__reentrant"
                | "__nonreentrant"
        ) || self.typedefs.contains_key(self.text())
    }

    fn specifiers(&mut self) -> Result<(Specifiers, CType)> {
        let mut s = Specifiers::default();
        let (mut base, mut named): (Option<&str>, Option<CType>) = (None, None);
        let (mut longs, mut short, mut signed, mut unsigned) = (0u8, false, false, false);
        loop {
            match self.text() {
                "static" => s.is_static = true,
                "extern" => s.is_extern = true,
                "typedef" => s.is_typedef = true,
                "const" => s.is_const = true,
                "__persistent" => s.is_persistent = true,
                "volatile" | "register" | "auto" | "inline" | "_Noreturn" | "restrict" | "__near" | "__far" | "__ram" | "__rom" | "__reentrant" | "__nonreentrant" | "__pack" => {}
                // con `-maddrqual=ignore` (el valor por omision de XC8) estos calificadores no tienen efecto y no dan error ni aviso
                "__bank" | "__section" | "__attribute__" => {
                    self.i += 1;
                    if self.text() == "(" {
                        self.skip_group();
                    }
                    continue;
                }
                "__interrupt" => {
                    s.is_interrupt = true;
                    self.i += 1;
                    if self.text() == "(" {
                        self.skip_group();
                    }
                    continue;
                }
                "void" => base = Some("void"),
                "char" => base = Some("char"),
                "int" => base = base.or(Some("int")),
                "_Bool" => named = Some(CType::Bool),
                "__bit" => named = Some(CType::Bit),
                "short" => short = true,
                "long" => longs += 1,
                "signed" => signed = true,
                "unsigned" => unsigned = true,
                "float" | "double" => named = Some(CType::Float),
                // enteros de 24 bits de XC8 (guia de C 5.3.1); `unsigned __int24` tambien vale
                "__int24" => named = Some(CType::Int { bits: 24, signed: true }),
                "__uint24" => named = Some(CType::Int { bits: 24, signed: false }),
                "struct" | "union" => {
                    named = Some(self.struct_specifier()?);
                    continue;
                }
                "__eeprom" => s.is_eeprom = true,
                "enum" => {
                    named = Some(self.enum_specifier()?);
                    continue;
                }
                name => match self.typedefs.get(name) {
                    Some(&ty) if base.is_none() && named.is_none() && longs == 0 && !short && !signed && !unsigned => named = Some(ty),
                    _ => break,
                },
            }
            self.i += 1;
        }
        let ty = if let Some(t) = named {
            t
        } else if base == Some("void") {
            CType::Void
        } else if base == Some("char") {
            if signed {
                SCHAR
            } else {
                UCHAR
            }
        } else if longs >= 1 {
            // `long long` mide 32 bits en estos PIC (XC8 lo limita igual fuera de PIC18 y gama media mejorada)
            if unsigned {
                ULONG
            } else {
                LONG
            }
        } else if base == Some("int") || short || signed || unsigned {
            if unsigned {
                UINT
            } else {
                INT
            }
        } else {
            return self.error(format!("se esperaba un tipo y hay '{}'", self.text()));
        };
        Ok((s, ty))
    }

    fn enum_specifier(&mut self) -> Result<CType> {
        self.expect("enum")?;
        if self.t.get(self.i).is_some_and(|t| t.kind == Kind::Ident) {
            self.i += 1;
        }
        if self.eat("{") {
            let mut previous: Option<String> = None;
            while !self.eat("}") {
                let line = self.line();
                let name = self.identifier()?;
                let value = if self.eat("=") {
                    self.conditional()?
                } else {
                    match &previous {
                        Some(p) => Expr {
                            kind: ExprKind::Binary(BinaryOp::Add, Box::new(Expr { kind: ExprKind::Ident(p.clone()), line }), Box::new(Expr { kind: ExprKind::Int { value: 1, ty: INT }, line })),
                            line,
                        },
                        None => Expr { kind: ExprKind::Int { value: 0, ty: INT }, line },
                    }
                };
                self.unit.enumerators.push((name.clone(), value));
                previous = Some(name);
                if !self.eat(",") {
                    self.expect("}")?;
                    break;
                }
            }
        }
        Ok(INT)
    }

    /// Lo que no se admite en un declarador.
    /// El `*` de un puntero: solo a bytes `const` (viven en la memoria de programa).
    fn pointer(&mut self, ty: CType, is_const: bool) -> Result<CType> {
        while matches!(self.text(), "const" | "volatile") {
            self.i += 1;
        }
        if self.text() != "*" {
            return Ok(ty);
        }
        self.i += 1;
        while matches!(self.text(), "const" | "volatile") {
            self.i += 1;
        }
        if self.text() == "*" {
            // `char **`: un puntero a una variable que guarda un puntero a RAM (dos niveles, de enteros)
            self.i += 1;
            while matches!(self.text(), "const" | "volatile") {
                self.i += 1;
            }
            if self.text() == "*" {
                return self.unsupported("punteros de tres niveles (char ***)");
            }
            return match self.pointer_to(ty, is_const)? {
                CType::Ptr { bits, signed } => Ok(CType::PtrPtr { bits, signed }),
                _ => self.unsupported("punteros a punteros de const char (tablas de textos), de struct o de otro tipo"),
            };
        }
        self.pointer_to(ty, is_const)
    }

    /// El tipo "puntero a `ty`": `const char *` y `const uint8_t *` apuntan a la memoria de programa; los demas, a la RAM de datos.
    fn pointer_to(&self, ty: CType, is_const: bool) -> Result<CType> {
        Ok(match ty {
            CType::Int { bits: 8, signed } if is_const => CType::Text { signed },
            CType::Int { bits, signed } => CType::Ptr { bits, signed },
            CType::Void => CType::Ptr { bits: 8, signed: false },
            CType::Struct { id, size } => CType::StructPtr { id, size },
            CType::Float => return self.unsupported("punteros a float"),
            _ => return self.unsupported("punteros a _Bool"),
        })
    }

    /// El valor entero constante de una expresion de literales (largos de arreglo y anchos de campo de bits).
    fn const_value(&self, e: &Expr) -> Option<i128> {
        Some(match &e.kind {
            ExprKind::Int { value, .. } => *value,
            ExprKind::Cast(_, a) | ExprKind::Unary(UnaryKind::Plus, a) => self.const_value(a)?,
            ExprKind::Unary(UnaryKind::Neg, a) => -self.const_value(a)?,
            ExprKind::Binary(op, a, b) => {
                let (x, y) = (self.const_value(a)?, self.const_value(b)?);
                match op {
                    BinaryOp::Add => x + y,
                    BinaryOp::Sub => x - y,
                    BinaryOp::Mul => x * y,
                    BinaryOp::Div if y != 0 => x / y,
                    BinaryOp::Shl => x << y,
                    _ => return None,
                }
            }
            ExprKind::Ident(name) => self.unit.enumerators.iter().find(|(n, _)| n == name).and_then(|(_, v)| self.const_value(v))?,
            _ => return None,
        })
    }

    /// `struct etiqueta { miembros }`, `union ...` o solo `struct etiqueta`. Los miembros van uno tras otro sin relleno; en una `union`, todos en 0.
    fn struct_specifier(&mut self) -> Result<CType> {
        let is_union = self.text() == "union";
        self.i += 1;
        let tag = if self.t.get(self.i).is_some_and(|t| t.kind == Kind::Ident) {
            let n = self.text().to_string();
            self.i += 1;
            Some(n)
        } else {
            None
        };
        let id = match tag.as_ref().and_then(|t| self.tags.get(t)) {
            Some(&id) => id,
            None => {
                self.unit.structs.push(StructDef { name: tag.clone(), is_union, ..StructDef::default() });
                let id = (self.unit.structs.len() - 1) as u16;
                if let Some(t) = &tag {
                    self.tags.insert(t.clone(), id);
                }
                id
            }
        };
        if self.eat("{") {
            if self.unit.structs[id as usize].complete {
                return self.error("el struct o union ya esta definido");
            }
            let mut members: Vec<Member> = Vec::new();
            let (mut at, mut size) = (0u32, 0u32);
            // el byte con campos de bits abiertos: (posicion del byte, bits usados)
            let mut open: Option<(u32, u8)> = None;
            while !self.eat("}") {
                if self.i >= self.t.len() {
                    return self.error("falta '}' al final del struct");
                }
                let (s, base) = self.specifiers()?;
                if self.eat(";") {
                    // `union { ... };` sin nombre: sus miembros pasan al contenedor
                    let CType::Struct { id: inner, .. } = base else { return self.error("declaracion sin nombre en un struct") };
                    let inner = self.unit.structs[inner as usize].clone();
                    let base_at = if is_union { 0 } else { at };
                    for m in &inner.members {
                        members.push(Member { offset: base_at + m.offset, ..m.clone() });
                    }
                    open = None;
                    if is_union {
                        size = size.max(inner.size);
                    } else {
                        at += inner.size;
                    }
                    continue;
                }
                loop {
                    let (ty, name, pre) = if self.text() == ":" { (self.pointer(base, s.is_const)?, String::new(), None) } else { self.declarator(base, s.is_const)? };
                    if ty == CType::Bit {
                        return self.error("un miembro de struct o union no puede ser __bit (usa un campo de bits)");
                    }
                    let len = if let Some(Some(e)) = &pre {
                        match self.const_value(e) {
                            Some(n) if (1..=255).contains(&n) => Some(n as u32),
                            _ => return self.error("el largo de un arreglo dentro de un struct tiene que ser una constante de 1 a 255"),
                        }
                    } else if pre.is_none() && self.eat("[") {
                        let e = self.conditional()?;
                        self.expect("]")?;
                        match self.const_value(&e) {
                            Some(n) if (1..=255).contains(&n) => Some(n as u32),
                            _ => return self.error("el largo de un arreglo dentro de un struct tiene que ser una constante de 1 a 255"),
                        }
                    } else {
                        None
                    };
                    if len.is_some() && self.text() == "[" {
                        return self.unsupported("arreglos de mas de una dimension");
                    }
                    let width = if self.eat(":") {
                        let e = self.conditional()?;
                        match self.const_value(&e) {
                            Some(w) if (0..=8).contains(&w) && matches!(ty, CType::Int { .. } | CType::Bool) && len.is_none() => Some(w as u8),
                            _ => return self.unsupported("campos de bits de mas de 8 bits o de un tipo que no es entero"),
                        }
                    } else {
                        None
                    };
                    if let Some(w) = width {
                        // campos de bits: de menos a mas significativo; si no caben en el byte abierto, empieza otro
                        let (byte, bit) = match (is_union, open) {
                            (false, Some((byte, used))) if used + w <= 8 => (byte, used),
                            _ => {
                                let byte = if is_union { 0 } else { at };
                                if !is_union {
                                    at += 1;
                                }
                                (byte, 0)
                            }
                        };
                        open = Some((byte, bit + w));
                        size = size.max(byte + 1);
                        if !name.is_empty() {
                            members.push(Member { name, ty, offset: byte, len: None, bits: Some((bit, w)) });
                        }
                    } else {
                        open = None;
                        if matches!(ty, CType::Struct { .. })
                            && self.unit.structs[match ty {
                                CType::Struct { id, .. } => id as usize,
                                _ => 0,
                            }]
                            .size
                                == 0
                        {
                            return self.error("un struct dentro de otro tiene que estar completo");
                        }
                        let bytes = ty.size() * len.unwrap_or(1);
                        let offset = if is_union { 0 } else { at };
                        if !is_union {
                            at += bytes;
                        }
                        size = size.max(offset + bytes);
                        members.push(Member { name, ty, offset, len, bits: None });
                    }
                    if !self.eat(",") {
                        break;
                    }
                }
                self.expect(";")?;
            }
            let def = &mut self.unit.structs[id as usize];
            def.is_union = is_union;
            def.members = members;
            def.size = if is_union { size } else { at.max(size) };
            def.complete = true;
        }
        let size = self.unit.structs[id as usize].size;
        Ok(CType::Struct { id, size: size as u16 })
    }

    /// Una firma de puntero a funcion, sin repetir.
    fn intern_sig(&mut self, ret: CType, params: Vec<CType>) -> u16 {
        let sig = FnSig { ret, params };
        match self.unit.fn_sigs.iter().position(|s| *s == sig) {
            Some(i) => i as u16,
            None => {
                self.unit.fn_sigs.push(sig);
                (self.unit.fn_sigs.len() - 1) as u16
            }
        }
    }

    /// `( parametros )` de una funcion o de un puntero a funcion: (nombre, tipo) de cada uno y si termina en `...`.
    fn param_list(&mut self) -> Result<(Vec<(String, CType)>, bool)> {
        self.expect("(")?;
        let mut params = Vec::new();
        let mut variadic = false;
        if self.text() == "void" && self.at(1) == ")" {
            self.i += 1;
        }
        while !self.eat(")") {
            if self.text() == "..." {
                if params.is_empty() {
                    return self.error("una funcion con argumentos variables necesita al menos un parametro antes de '...'");
                }
                self.i += 1;
                variadic = true;
                self.expect(")")?;
                break;
            }
            let (s, ty) = self.specifiers()?;
            let (ty, pname, pre) = self.declarator(ty, s.is_const)?;
            let ty = if pre.is_none() && self.eat("[") {
                // `uint8_t buf[]` o `buf[8]` como parametro es un puntero
                while !matches!(self.text(), "]" | "") {
                    self.i += 1;
                }
                self.expect("]")?;
                self.pointer_to(ty, s.is_const)?
            } else {
                ty
            };
            params.push((pname, ty));
            if !self.eat(",") {
                self.expect(")")?;
                break;
            }
        }
        Ok((params, variadic))
    }

    /// El `*`, el nombre y lo que sigue: un puntero a funcion `ret (*nombre)(parametros)` (con `[N]` si es un arreglo) o un nombre simple.
    /// El nombre puede faltar en un parametro (`void (*)(void)`). El ultimo valor es el tamano de arreglo ya leido.
    fn declarator(&mut self, base: CType, is_const: bool) -> Result<Declarator> {
        let declared = self.pointer(base, is_const)?;
        if self.text() == "(" && self.at(1) == "*" {
            self.i += 2;
            while matches!(self.text(), "const" | "volatile") {
                self.i += 1;
            }
            let name = if self.t.get(self.i).is_some_and(|t| t.kind == Kind::Ident) {
                let n = self.text().to_string();
                self.i += 1;
                n
            } else {
                String::new()
            };
            let array = if self.eat("[") {
                let e = if self.text() == "]" { None } else { Some(Box::new(self.conditional()?)) };
                self.expect("]")?;
                Some(e)
            } else {
                None
            };
            self.expect(")")?;
            if self.text() != "(" {
                return self.unsupported("punteros a punteros o a arreglos");
            }
            let (list, variadic) = self.param_list()?;
            if variadic {
                return self.unsupported("punteros a funciones con argumentos variables");
            }
            let params: Vec<CType> = list.into_iter().map(|p| p.1).collect();
            let sig = self.intern_sig(declared, params);
            return Ok((CType::FnPtr { sig }, name, array));
        }
        // un parametro puede no tener nombre (`uint8_t f(uint8_t);`)
        let name = if matches!(self.text(), "," | ")") { String::new() } else { self.declarator_name()? };
        self.skip_attributes();
        Ok((declared, name, None))
    }

    /// `__attribute__((...))` o `__section("...")` tras un declarador: sin efecto.
    fn skip_attributes(&mut self) {
        while matches!(self.text(), "__attribute__" | "__section" | "__bank") && self.at(1) == "(" {
            self.i += 1;
            self.skip_group();
        }
    }

    fn declarator_name(&mut self) -> Result<String> {
        while matches!(self.text(), "const" | "volatile") {
            self.i += 1;
        }
        if self.text() == "*" {
            return self.unsupported("punteros");
        }
        if self.eat("__interrupt") {
            return self.error("__interrupt va antes del tipo o entre el tipo y el nombre");
        }
        if self.text() == "(" {
            return self.unsupported("punteros a funcion");
        }
        self.identifier()
    }

    fn external(&mut self) -> Result<()> {
        let t = &self.t[self.i];
        if t.kind == Kind::Pragma {
            return self.pragma();
        }
        if self.eat(";") {
            return Ok(());
        }
        if matches!(self.text(), "__IDLOC" | "__CONFIG") && self.at(1) == "(" {
            // XC8 4.00 avisa "(1374) the compiler feature ... is no longer supported" y no escribe nada
            let (file, line, name) = (self.t[self.i].file.to_string(), self.line(), self.text().to_string());
            self.i += 1;
            self.skip_group();
            self.eat(";");
            self.unit.ignored.push((file, line, name));
            return Ok(());
        }
        if self.text() == "__EEPROM_DATA" && self.at(1) == "(" {
            let line = self.line();
            self.i += 2;
            let mut values = Vec::new();
            while !self.eat(")") {
                values.push(self.assignment()?);
                if !self.eat(",") {
                    self.expect(")")?;
                    break;
                }
            }
            self.unit.eeprom_data.push((line, values));
            self.eat(";");
            return Ok(());
        }
        if matches!(self.text(), "asm" | "__asm") && self.at(1) == "(" {
            // el encabezado del dispositivo declara `asm("PORTA equ 05h");` para el ensamblador
            self.i += 1;
            self.skip_group();
            self.expect(";")?;
            return Ok(());
        }
        // `typedef union { ... } PORTAbits_t;` y `extern volatile ... __at(a)` del encabezado del dispositivo
        let in_device_header = {
            let file = self.t[self.i].file.replace('\\', "/");
            file.rsplit('/').next().is_some_and(|n| n.to_ascii_lowercase().starts_with("pic"))
        };
        if in_device_header && self.text() == "typedef" && matches!(self.at(1), "union" | "struct") && self.at(2) == "{" {
            self.i += 2;
            self.skip_group();
            let name = self.identifier()?;
            self.opaque.insert(name);
            return self.expect(";");
        }
        if self.text() == "extern" {
            let mut k = 0;
            while !matches!(self.at(k), ";" | "" | "{") {
                if self.at(k) == "__at" {
                    while !matches!(self.text(), ";" | "") {
                        self.i += 1;
                    }
                    return self.expect(";");
                }
                k += 1;
            }
        }
        // prototipos de los intrinsecos de <xc.h>
        if self.text() == "extern" && self.at(1) == "void" && matches!(self.at(2), "__nop" | "_delay" | "__clrwdt" | "__sleep") {
            while !matches!(self.text(), ";" | "") {
                self.i += 1;
            }
            return self.expect(";");
        }
        let line = self.line();
        let (mut s, ty) = self.specifiers()?;
        if self.eat(";") {
            return Ok(()); // `enum { ... };`
        }
        loop {
            if self.text() == "__interrupt" {
                s.is_interrupt = true;
                self.i += 1;
                if self.text() == "(" {
                    self.skip_group();
                }
            }
            let (declared, name, pre) = self.declarator(ty, s.is_const)?;
            if self.text() == "(" {
                if declared != ty && !matches!(declared, CType::Ptr { .. } | CType::StructPtr { .. }) {
                    return self.unsupported("funciones que devuelven un puntero a la memoria de programa");
                }
                return self.function(name, declared, s, line);
            }
            let mut decl = self.variable(name, declared, s, line, pre)?;
            // en `const char *p` lo constante es el texto, no la variable `p`
            if matches!(declared, CType::Text { .. }) {
                if decl.array.is_some() {
                    return self.unsupported("arreglos de punteros");
                }
                decl.is_const = false;
            }
            if s.is_typedef {
                if decl.array.is_some() {
                    return self.unsupported("typedef de arreglos");
                }
                self.typedefs.insert(decl.name.clone(), declared);
            } else {
                self.unit.items.push(Item::Var(decl));
            }
            if !self.eat(",") {
                return self.expect(";");
            }
        }
    }

    fn variable(&mut self, name: String, ty: CType, s: Specifiers, line: u32, pre: Option<Option<Box<Expr>>>) -> Result<VarDecl> {
        let mut array = pre;
        if array.is_none() && self.eat("[") {
            array = Some(if self.text() == "]" { None } else { Some(Box::new(self.conditional()?)) });
            self.expect("]")?;
            if self.text() == "[" {
                return self.unsupported("arreglos de mas de una dimension");
            }
        }
        // direccion fija: `x __at(0x30)` o `x @ 0x30`
        let at = if self.text() == "__at" && self.at(1) == "(" {
            self.i += 2;
            let e = self.conditional()?;
            self.expect(")")?;
            Some(e)
        } else if self.text() == "@" {
            self.i += 1;
            Some(self.conditional()?)
        } else {
            None
        };
        let init = if self.eat("=") {
            if self.eat("{") {
                let entries = self.init_entries()?;
                Some(Initializer::List(self.positional(entries, ty, array.is_some())?))
            } else {
                Some(Initializer::Expr(self.assignment()?))
            }
        } else {
            None
        };
        Ok(VarDecl { name, ty, line, is_static: s.is_static, is_const: s.is_const, is_extern: s.is_extern, is_persistent: s.is_persistent, is_eeprom: s.is_eeprom, at, array, init })
    }

    /// Los valores de una lista `{...}` ya abierta, hasta su `}`; las listas anidadas se aplanan (C permite omitir esas llaves).
    fn init_list(&mut self, out: &mut Vec<Expr>) -> Result<()> {
        while !self.eat("}") {
            if self.text() == "." || self.text() == "[" {
                return self.unsupported("inicializadores designados dentro de llaves anidadas");
            }
            if self.eat("{") {
                self.init_list(out)?;
            } else {
                out.push(self.assignment()?);
            }
            if !self.eat(",") {
                self.expect("}")?;
                break;
            }
        }
        Ok(())
    }

    /// La lista `{...}` de una variable (ya abierta), con sus designadores `.campo =` y `[indice] =` si los hay: cada entrada es (designador, valores).
    fn init_entries(&mut self) -> Result<Vec<(Option<Designator>, Vec<Expr>)>> {
        let mut entries = Vec::new();
        while !self.eat("}") {
            let designator = if self.eat(".") {
                let field = self.declarator_name()?;
                if matches!(self.text(), "." | "[") {
                    return self.unsupported("inicializadores designados de campos dentro de campos (.a.b = ...)");
                }
                self.expect("=")?;
                Some(Designator::Field(field))
            } else if self.text() == "[" {
                self.i += 1;
                let e = self.conditional()?;
                let Some(index) = self.const_value(&e) else { return self.error("el indice de un inicializador designado tiene que ser constante") };
                self.expect("]")?;
                if matches!(self.text(), "." | "[") {
                    return self.unsupported("inicializadores designados anidados ([i].campo = ...)");
                }
                self.expect("=")?;
                Some(Designator::Index(index as usize))
            } else {
                None
            };
            let mut values = Vec::new();
            if self.eat("{") {
                self.init_list(&mut values)?;
            } else {
                values.push(self.assignment()?);
            }
            entries.push((designator, values));
            if !self.eat(",") {
                self.expect("}")?;
                break;
            }
        }
        Ok(entries)
    }

    /// Cuantos valores de la lista plana ocupa un miembro de `struct`: sus elementos y, si es un `struct`, los de sus miembros (igual que al bajarlo).
    fn slots_of(&self, ty: CType, len: Option<u32>) -> usize {
        let one = match ty {
            CType::Struct { id, .. } => self.struct_slot_count(id),
            _ => 1,
        };
        one * len.unwrap_or(1) as usize
    }

    fn struct_slot_count(&self, id: u16) -> usize {
        let def = &self.unit.structs[id as usize];
        let members: Vec<&Member> = if def.is_union { def.members.iter().take(1).collect() } else { def.members.iter().collect() };
        members.iter().map(|m| self.slots_of(m.ty, m.len)).sum()
    }

    /// La lista plana de valores, en el orden de los miembros o los elementos, con los huecos de los designadores a cero: `{ .y = 2, .x = 1 }` y
    /// `{ [2] = 5 }`. Un valor sin designador sigue al anterior, como en C.
    fn positional(&self, entries: Vec<(Option<Designator>, Vec<Expr>)>, ty: CType, is_array: bool) -> Result<Vec<Expr>> {
        if entries.iter().all(|e| e.0.is_none()) {
            return Ok(entries.into_iter().flat_map(|e| e.1).collect());
        }
        let line = self.t.get(self.i.saturating_sub(1)).map_or(0, |t| t.line);
        let zero = Expr { kind: ExprKind::Int { value: 0, ty: INT }, line };
        let mut out: Vec<Expr> = Vec::new();
        let mut cursor = 0usize;
        for (designator, values) in entries {
            if let Some(d) = designator {
                cursor = match (d, ty) {
                    (Designator::Index(i), _) if is_array => {
                        let per = if let CType::Struct { id, .. } = ty { self.struct_slot_count(id) } else { 1 };
                        i * per
                    }
                    (Designator::Index(_), _) => return self.error("un indice designado ([i] = ...) solo se usa en un arreglo"),
                    (Designator::Field(name), CType::Struct { id, .. }) if !is_array => {
                        let def = &self.unit.structs[id as usize];
                        if def.is_union {
                            return self.unsupported("inicializadores designados de una union");
                        }
                        let Some(at) = def.members.iter().position(|m| m.name == name) else { return self.error(format!("el struct no tiene el campo '{name}'")) };
                        def.members[..at].iter().map(|m| self.slots_of(m.ty, m.len)).sum()
                    }
                    (Designator::Field(_), _) => return self.error("un campo designado (.campo = ...) solo se usa en un struct"),
                };
            }
            for v in values {
                while out.len() < cursor {
                    out.push(zero.clone());
                }
                if cursor < out.len() {
                    out[cursor] = v;
                } else {
                    out.push(v);
                }
                cursor += 1;
            }
        }
        Ok(out)
    }

    fn function(&mut self, name: String, ret: CType, s: Specifiers, line: u32) -> Result<()> {
        let (params, variadic) = self.param_list()?;
        self.skip_attributes();
        let body = if self.eat(";") {
            None
        } else {
            self.expect("{")?;
            let mut v = Vec::new();
            while !self.eat("}") {
                if self.i >= self.t.len() {
                    return self.error(format!("falta '}}' al final de la funcion '{name}'"));
                }
                v.push(self.statement()?);
            }
            Some(v)
        };
        self.unit.items.push(Item::Function(FunctionDef { name, ret, line, params, variadic, is_interrupt: s.is_interrupt, is_static: s.is_static, body }));
        Ok(())
    }

    // ---- sentencias ---------------------------------------------------------------------------------

    fn statement(&mut self) -> Result<Stmt> {
        while self.t.get(self.i).is_some_and(|t| t.kind == Kind::Pragma) {
            self.pragma()?;
        }
        let line = self.line();
        let kind = match self.text() {
            ";" => {
                self.i += 1;
                StmtKind::Empty
            }
            "{" => {
                self.i += 1;
                let mut v = Vec::new();
                while !self.eat("}") {
                    if self.i >= self.t.len() {
                        return self.error("falta '}'");
                    }
                    v.push(self.statement()?);
                }
                StmtKind::Block(v)
            }
            "if" => {
                self.i += 1;
                let cond = self.parenthesized()?;
                let then = Box::new(self.statement()?);
                let other = if self.eat("else") { Some(Box::new(self.statement()?)) } else { None };
                StmtKind::If(cond, then, other)
            }
            "while" => {
                self.i += 1;
                let cond = self.parenthesized()?;
                StmtKind::While(cond, Box::new(self.statement()?))
            }
            "do" => {
                self.i += 1;
                let body = Box::new(self.statement()?);
                self.expect("while")?;
                let cond = self.parenthesized()?;
                self.expect(";")?;
                StmtKind::DoWhile(body, cond)
            }
            "for" => {
                self.i += 1;
                self.expect("(")?;
                let init = if self.eat(";") {
                    None
                } else if self.is_type_start() {
                    Some(Box::new(Stmt { kind: StmtKind::Decl(self.local_declaration()?), line }))
                } else {
                    let e = self.expression()?;
                    self.expect(";")?;
                    Some(Box::new(Stmt { kind: StmtKind::Expr(e), line }))
                };
                let cond = if self.text() == ";" { None } else { Some(self.expression()?) };
                self.expect(";")?;
                let step = if self.text() == ")" { None } else { Some(self.expression()?) };
                self.expect(")")?;
                StmtKind::For { init, cond, step, body: Box::new(self.statement()?) }
            }
            "switch" => {
                self.i += 1;
                let value = self.parenthesized()?;
                StmtKind::Switch(value, Box::new(self.statement()?))
            }
            "case" => {
                self.i += 1;
                let value = self.conditional()?;
                self.expect(":")?;
                StmtKind::Case(value, Box::new(self.statement()?))
            }
            "default" => {
                self.i += 1;
                self.expect(":")?;
                StmtKind::Default(Box::new(self.statement()?))
            }
            "break" => {
                self.i += 1;
                self.expect(";")?;
                StmtKind::Break
            }
            "continue" => {
                self.i += 1;
                self.expect(";")?;
                StmtKind::Continue
            }
            "return" => {
                self.i += 1;
                let value = if self.text() == ";" { None } else { Some(self.expression()?) };
                self.expect(";")?;
                StmtKind::Return(value)
            }
            "goto" => {
                self.i += 1;
                let name = self.text().to_string();
                if !self.t.get(self.i).is_some_and(|t| t.kind == Kind::Ident) {
                    return self.error("goto espera el nombre de una etiqueta");
                }
                self.i += 1;
                self.expect(";")?;
                StmtKind::Goto(name)
            }
            "asm" | "__asm" => {
                self.i += 1;
                self.expect("(")?;
                let mut bytes = Vec::new();
                if !self.t.get(self.i).is_some_and(|t| t.kind == Kind::Str) {
                    return self.error("asm() espera una cadena de texto con ensamblador");
                }
                while let Some(s) = self.t.get(self.i).filter(|t| t.kind == Kind::Str) {
                    self.string(&s.text, &mut bytes)?;
                    self.i += 1;
                }
                self.expect(")")?;
                self.expect(";")?;
                StmtKind::Asm(String::from_utf8_lossy(&bytes).into_owned())
            }
            _ if self.is_type_start() => StmtKind::Decl(self.local_declaration()?),
            _ => {
                if self.t.get(self.i).is_some_and(|t| t.kind == Kind::Ident) && self.at(1) == ":" {
                    let name = self.text().to_string();
                    self.i += 2;
                    let inner = if self.text() == "}" { Stmt { kind: StmtKind::Empty, line } } else { self.statement()? };
                    return Ok(Stmt { kind: StmtKind::Label(name, Box::new(inner)), line });
                }
                let e = self.expression()?;
                self.expect(";")?;
                StmtKind::Expr(e)
            }
        };
        Ok(Stmt { kind, line })
    }

    fn local_declaration(&mut self) -> Result<Vec<VarDecl>> {
        let line = self.line();
        let (s, ty) = self.specifiers()?;
        let mut out = Vec::new();
        if self.eat(";") {
            return Ok(out);
        }
        loop {
            let (declared, name, pre) = self.declarator(ty, s.is_const)?;
            if self.text() == "(" {
                return self.unsupported("prototipos dentro de una funcion");
            }
            let mut decl = self.variable(name, declared, s, line, pre)?;
            if matches!(declared, CType::Text { .. }) {
                if decl.array.is_some() {
                    return self.unsupported("arreglos de punteros");
                }
                decl.is_const = false;
            }
            if s.is_typedef {
                return self.unsupported("typedef dentro de una funcion");
            }
            out.push(decl);
            if !self.eat(",") {
                self.expect(";")?;
                return Ok(out);
            }
        }
    }

    fn parenthesized(&mut self) -> Result<Expr> {
        self.expect("(")?;
        let e = self.expression()?;
        self.expect(")")?;
        Ok(e)
    }

    // ---- expresiones --------------------------------------------------------------------------------

    fn expression(&mut self) -> Result<Expr> {
        let mut e = self.assignment()?;
        while self.text() == "," {
            let line = self.line();
            self.i += 1;
            let right = self.assignment()?;
            e = Expr { kind: ExprKind::Comma(Box::new(e), Box::new(right)), line };
        }
        Ok(e)
    }

    fn assignment(&mut self) -> Result<Expr> {
        let target = self.conditional()?;
        let op = match self.text() {
            "=" => None,
            "+=" => Some(BinaryOp::Add),
            "-=" => Some(BinaryOp::Sub),
            "*=" => Some(BinaryOp::Mul),
            "/=" => Some(BinaryOp::Div),
            "%=" => Some(BinaryOp::Mod),
            "<<=" => Some(BinaryOp::Shl),
            ">>=" => Some(BinaryOp::Shr),
            "&=" => Some(BinaryOp::And),
            "|=" => Some(BinaryOp::Or),
            "^=" => Some(BinaryOp::Xor),
            _ => return Ok(target),
        };
        let line = self.line();
        self.i += 1;
        let value = self.assignment()?;
        Ok(Expr { kind: ExprKind::Assign { op, target: Box::new(target), value: Box::new(value) }, line })
    }

    fn conditional(&mut self) -> Result<Expr> {
        let cond = self.binary(0)?;
        if self.text() != "?" {
            return Ok(cond);
        }
        let line = self.line();
        self.i += 1;
        let a = self.expression()?;
        self.expect(":")?;
        let b = self.conditional()?;
        Ok(Expr { kind: ExprKind::Conditional(Box::new(cond), Box::new(a), Box::new(b)), line })
    }

    fn binary(&mut self, level: usize) -> Result<Expr> {
        use BinaryOp::*;
        const LEVELS: &[&[(&str, BinaryOp)]] = &[
            &[("||", LogicalOr)],
            &[("&&", LogicalAnd)],
            &[("|", Or)],
            &[("^", Xor)],
            &[("&", And)],
            &[("==", Eq), ("!=", Ne)],
            &[("<", Lt), (">", Gt), ("<=", Le), (">=", Ge)],
            &[("<<", Shl), (">>", Shr)],
            &[("+", Add), ("-", Sub)],
            &[("*", Mul), ("/", Div), ("%", Mod)],
        ];
        if level == LEVELS.len() {
            return self.unary();
        }
        let mut left = self.binary(level + 1)?;
        while let Some(&(_, op)) = LEVELS[level].iter().find(|(t, _)| *t == self.text()) {
            let line = self.line();
            self.i += 1;
            let right = self.binary(level + 1)?;
            left = Expr { kind: ExprKind::Binary(op, Box::new(left), Box::new(right)), line };
        }
        Ok(left)
    }

    /// El `(tipo)` de una conversion o de `sizeof`, si lo que sigue al `(` es un tipo.
    fn type_in_parentheses(&mut self) -> Result<Option<CType>> {
        if self.text() != "(" {
            return Ok(None);
        }
        self.i += 1;
        if !self.is_type_start() {
            self.i -= 1;
            return Ok(None);
        }
        let (s, ty) = self.specifiers()?;
        let ty = self.pointer(ty, s.is_const)?;
        self.expect(")")?;
        Ok(Some(ty))
    }

    fn unary(&mut self) -> Result<Expr> {
        let line = self.line();
        let make = |kind| Ok(Expr { kind, line });
        match self.text() {
            "++" | "--" => {
                let delta = if self.text() == "++" { 1 } else { -1 };
                self.i += 1;
                let target = Box::new(self.unary()?);
                make(ExprKind::Step { target, delta, postfix: false })
            }
            "+" | "-" | "~" | "!" => {
                let op = match self.text() {
                    "+" => UnaryKind::Plus,
                    "-" => UnaryKind::Neg,
                    "~" => UnaryKind::Invert,
                    _ => UnaryKind::Not,
                };
                self.i += 1;
                let e = Box::new(self.unary()?);
                make(ExprKind::Unary(op, e))
            }
            "&" => {
                self.i += 1;
                let e = Box::new(self.unary()?);
                make(ExprKind::Unary(UnaryKind::AddrOf, e))
            }
            "*" => {
                self.i += 1;
                let pointer = Box::new(self.unary()?);
                let zero = Box::new(Expr { kind: ExprKind::Int { value: 0, ty: INT }, line });
                make(ExprKind::Index(pointer, zero))
            }
            "sizeof" => {
                self.i += 1;
                match self.type_in_parentheses()? {
                    Some(ty) => make(ExprKind::SizeofType(ty)),
                    None => {
                        let e = Box::new(self.unary()?);
                        make(ExprKind::Sizeof(e))
                    }
                }
            }
            "(" => match self.type_in_parentheses()? {
                Some(ty) => {
                    let e = Box::new(self.unary()?);
                    make(ExprKind::Cast(ty, e))
                }
                None => self.postfix(),
            },
            _ => self.postfix(),
        }
    }

    fn postfix(&mut self) -> Result<Expr> {
        let mut e = self.primary()?;
        loop {
            let line = self.line();
            match self.text() {
                "(" => {
                    let callee = e;
                    self.i += 1;
                    let mut args = Vec::new();
                    while !self.eat(")") {
                        args.push(self.assignment()?);
                        if !self.eat(",") {
                            self.expect(")")?;
                            break;
                        }
                    }
                    e = match callee.kind {
                        ExprKind::Ident(name) => Expr { kind: ExprKind::Call(name, args), line },
                        _ => Expr { kind: ExprKind::CallPtr(Box::new(callee), args), line },
                    };
                }
                "[" => {
                    self.i += 1;
                    let index = self.expression()?;
                    self.expect("]")?;
                    e = Expr { kind: ExprKind::Index(Box::new(e), Box::new(index)), line };
                }
                "." => {
                    self.i += 1;
                    let field = self.identifier()?;
                    e = Expr { kind: ExprKind::Member(Box::new(e), field), line };
                }
                "->" => {
                    // `p->m` es `(*p).m`
                    self.i += 1;
                    let field = self.identifier()?;
                    let zero = Box::new(Expr { kind: ExprKind::Int { value: 0, ty: INT }, line });
                    let whole = Expr { kind: ExprKind::Index(Box::new(e), zero), line };
                    e = Expr { kind: ExprKind::Member(Box::new(whole), field), line };
                }
                "++" | "--" => {
                    let delta = if self.text() == "++" { 1 } else { -1 };
                    self.i += 1;
                    e = Expr { kind: ExprKind::Step { target: Box::new(e), delta, postfix: true }, line };
                }
                _ => return Ok(e),
            }
        }
    }

    /// `va_arg(ap, tipo)` (`ap` es un `va_list`, un `uint8_t *` que apunta al area de los argumentos variables): lee el valor siguiente y avanza
    /// `ap`. Es una forma del lenguaje porque su segundo operando es un tipo; se reduce a expresiones de C:
    /// `*(tipo *)((ap = ap + sizeof(tipo)), ap - sizeof(tipo))`. Los argumentos de mas se pasan con las promociones de C (`char` y `short` como `int`).
    fn va_arg(&mut self) -> Result<Expr> {
        let line = self.line();
        self.i += 2; // va_arg (
        let ap = self.assignment()?;
        self.expect(",")?;
        if !self.is_type_start() {
            return self.error("va_arg(ap, tipo): falta el tipo del argumento");
        }
        let (s, ty) = self.specifiers()?;
        let ty = self.pointer(ty, s.is_const)?;
        self.expect(")")?;
        let (load, is_pointer) = match ty {
            CType::Int { bits, signed } => (CType::Ptr { bits, signed }, false),
            CType::Ptr { .. } | CType::StructPtr { .. } => (CType::Ptr { bits: 16, signed: false }, true),
            _ => return self.unsupported("va_arg de ese tipo (admite enteros y punteros a RAM; un float o un texto de la memoria de programa no viajan por los argumentos variables)"),
        };
        let e = |kind| Expr { kind, line };
        let size = || Box::new(e(ExprKind::SizeofType(ty)));
        let ap_of = || Box::new(ap.clone());
        let advance = e(ExprKind::Assign { op: None, target: ap_of(), value: Box::new(e(ExprKind::Binary(BinaryOp::Add, ap_of(), size()))) });
        let rewind = e(ExprKind::Binary(BinaryOp::Sub, ap_of(), size()));
        let pointer = e(ExprKind::Comma(Box::new(advance), Box::new(rewind)));
        let zero = Box::new(e(ExprKind::Int { value: 0, ty: INT }));
        let read = e(ExprKind::Index(Box::new(e(ExprKind::Cast(load, Box::new(pointer)))), zero));
        Ok(if is_pointer { e(ExprKind::Cast(ty, Box::new(read))) } else { read })
    }

    fn primary(&mut self) -> Result<Expr> {
        let line = self.line();
        let Some(t) = self.t.get(self.i) else { return self.error("falta una expresion") };
        let make = |kind| Ok(Expr { kind, line });
        match t.kind {
            Kind::Number => {
                let kind = self.number(&t.text)?;
                self.i += 1;
                make(kind)
            }
            Kind::Char => {
                let v = expr::evaluate(std::slice::from_ref(t)).or_else(|e| self.error(e))?;
                self.i += 1;
                // un literal de caracter es `int`; su valor es el del `char` (sin signo)
                make(ExprKind::Int { value: i128::from(v.bits as u8), ty: INT })
            }
            Kind::Str => {
                let mut bytes = Vec::new();
                while let Some(s) = self.t.get(self.i).filter(|t| t.kind == Kind::Str) {
                    self.string(&s.text, &mut bytes)?;
                    self.i += 1;
                }
                make(ExprKind::Str(bytes))
            }
            Kind::Ident if t.text == "va_arg" && self.at(1) == "(" => self.va_arg(),
            Kind::Ident if !KEYWORDS.contains(&t.text.as_str()) => {
                self.i += 1;
                make(ExprKind::Ident(t.text.clone()))
            }
            _ if t.text == "(" => self.parenthesized(),
            _ => self.error(format!("no se esperaba '{}' en una expresion", t.text)),
        }
    }

    /// El tipo de una constante entera sigue C99 6.4.4.1 con `int` de 16 bits.
    fn number(&self, text: &str) -> Result<ExprKind> {
        let lower = text.to_ascii_lowercase();
        let hex = lower.starts_with("0x");
        if !hex && !lower.starts_with("0b") && (lower.contains('.') || lower.contains('e')) {
            let body = lower.trim_end_matches(['f', 'l']);
            return match body.parse::<f64>() {
                Ok(v) => Ok(ExprKind::Float(v)),
                Err(_) => self.error(format!("'{text}' no es un numero valido")),
            };
        }
        let v = expr::number(text).or_else(|e| self.error(e))?;
        let suffix = &lower[lower.trim_end_matches(['u', 'l']).len()..];
        let unsigned = suffix.contains('u');
        let long = suffix.contains('l');
        let decimal = !lower.starts_with('0');
        let value = i128::from(v.bits);
        let fits = |ty: CType| ty.wrap(value) == value;
        let mut candidates = Vec::new();
        for (ty, is_long) in [(INT, false), (UINT, false), (LONG, true), (ULONG, true)] {
            if (long && !is_long) || (unsigned && ty.signed()) || (decimal && !unsigned && !ty.signed()) {
                continue;
            }
            candidates.push(ty);
        }
        // como XC8: un decimal sin sufijo que no cabe en `long` es `unsigned long`
        candidates.push(ULONG);
        match candidates.into_iter().find(|&t| fits(t)) {
            Some(ty) => Ok(ExprKind::Int { value, ty }),
            None => self.error(format!("la constante {text} no cabe en 32 bits")),
        }
    }

    fn string(&self, text: &str, out: &mut Vec<u8>) -> Result<()> {
        let Some(inner) = text.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else { return self.unsupported("cadenas anchas (L\"...\")") };
        let mut chars = inner.chars().peekable();
        while let Some(c) = chars.next() {
            if c != '\\' {
                let mut buffer = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buffer).as_bytes());
                continue;
            }
            let byte = match chars.next() {
                Some('n') => 10,
                Some('t') => 9,
                Some('r') => 13,
                Some('a') => 7,
                Some('b') => 8,
                Some('f') => 12,
                Some('v') => 11,
                Some('x') => {
                    let mut v = 0u32;
                    while let Some(d) = chars.peek().and_then(|d| d.to_digit(16)) {
                        v = v * 16 + d;
                        chars.next();
                    }
                    v as u8
                }
                Some(d) if d.is_digit(8) => {
                    let mut v = d.to_digit(8).unwrap_or(0);
                    for _ in 0..2 {
                        let Some(n) = chars.peek().and_then(|d| d.to_digit(8)) else { break };
                        v = v * 8 + n;
                        chars.next();
                    }
                    v as u8
                }
                Some(other) => other as u8,
                None => return self.error("cadena con '\\' al final"),
            };
            out.push(byte);
        }
        Ok(())
    }
}
