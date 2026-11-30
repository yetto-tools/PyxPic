//! Del arbol de C a la IR de PyxPic, con las reglas de C: promocion a `int`, conversiones aritmeticas usuales y aritmetica modular.
//! Cuando el resultado se va a truncar y la operacion lo permite (`+ - * & | ^ ~ <<`) se calcula en el ancho de destino: mismo valor, menos codigo.

use std::collections::{BTreeMap, BTreeSet};

use pyxpic_ir::ir::AsmBlock;
use pyxpic_ir::ir::{BinOp, Block, CmpOp, DelayUnit, Function, Global, Inst, Local, Module, Operand, Place, RegCall, RegOp, Terminator, Type, UnaryOp};

use crate::ast::*;
use crate::decls::DeviceSymbols;
use crate::pp::Diagnostic;

/// Niveles de la pila de retorno del PIC16.
const STACK_LEVELS: usize = 8;
/// Registros que usa el codigo generado: escribirlos desde C rompe el programa.
const RESERVED: &[(u16, &str)] = &[(0x00, "INDF"), (0x02, "PCL"), (0x03, "STATUS"), (0x04, "FSR"), (0x0A, "PCLATH")];

type Result<T> = std::result::Result<T, Diagnostic>;

fn ir_type(t: CType) -> Type {
    match t {
        CType::Void => Type::Void,
        CType::Bool => Type::Bool,
        CType::Int { bits, signed } => Type::Int { bits, signed },
        CType::Text { .. } => Type::Int { bits: 8, signed: false },
    }
}

/// Promocion entera: lo que es mas estrecho que `int` pasa a `int`.
fn promote(t: CType) -> CType {
    if t.bits() < 16 {
        INT
    } else {
        t
    }
}

/// Conversiones aritmeticas usuales (C99 6.3.1.8) entre dos tipos ya promovidos.
fn common(a: CType, b: CType) -> CType {
    // `c ? "si" : "no"` es un puntero: no se promueve como un entero
    if let CType::Text { .. } = a {
        return a;
    }
    if let CType::Text { .. } = b {
        return b;
    }
    let (a, b) = (promote(a), promote(b));
    if a == b {
        return a;
    }
    if a.signed() == b.signed() {
        return if a.bits() >= b.bits() { a } else { b };
    }
    let (u, s) = if a.signed() { (b, a) } else { (a, b) };
    if u.bits() >= s.bits() {
        u
    } else {
        s
    }
}

#[derive(Clone, Copy, Debug)]
enum Value {
    Const(i128, CType),
    Float(f64),
    Op(Operand, CType),
    Void,
}

#[derive(Clone, Debug)]
enum Symbol {
    Var(Place, CType),
    /// `const` escalar o enumerador: no ocupa RAM.
    Const(i128, CType),
    /// Arreglo de RAM.
    Array {
        index: usize,
        elem: CType,
        len: usize,
    },
    /// Tabla `const` en la memoria de programa.
    Rom {
        index: usize,
        elem: CType,
        len: usize,
    },
}

#[derive(Clone)]
enum LValue {
    Var(Place, CType),
    Register { name: String, address: u16, ty: CType },
    Field { name: String, address: u16, bit: u8, width: u8 },
    Element { array: usize, index: Operand, elem: CType },
}

impl LValue {
    fn ty(&self) -> CType {
        match self {
            LValue::Var(_, t) | LValue::Register { ty: t, .. } | LValue::Element { elem: t, .. } => *t,
            // un campo de bits se lee como `unsigned char`
            LValue::Field { .. } => UCHAR,
        }
    }
}

struct Signature {
    index: usize,
    ret: CType,
    params: Vec<CType>,
    is_interrupt: bool,
    defined: bool,
    line: u32,
}

struct Body {
    blocks: Vec<(Vec<Inst>, Option<Terminator>)>,
    current: usize,
    temps: Vec<Type>,
    locals: Vec<Local>,
    scopes: Vec<BTreeMap<String, Symbol>>,
    /// (destino de `break`, destino de `continue`); un `switch` no tiene `continue`.
    loops: Vec<(usize, Option<usize>)>,
    /// Los bloques de los `case` del `switch` en curso, en el orden en que aparecen.
    cases: Vec<std::collections::VecDeque<usize>>,
    ret: CType,
    name: String,
}

struct Lower<'a> {
    file: &'a str,
    symbols: &'a DeviceSymbols,
    module: Module,
    globals: BTreeMap<String, Symbol>,
    functions: BTreeMap<String, Signature>,
    /// Funciones auxiliares de intrinsecos (`CLRWDT`, `SLEEP`) ya creadas.
    intrinsics: BTreeMap<&'static str, usize>,
    pending_intrinsics: Vec<Function>,
    body: Body,
    line: u32,
    /// Poner `Inst::Line` al principio de cada sentencia.
    debug: bool,
    /// La tabla de textos a la que apuntan los `const char *`: su indice en `module.roms`.
    texts: Option<usize>,
}

impl Body {
    fn empty() -> Body {
        Body {
            blocks: vec![(Vec::new(), None)],
            current: 0,
            temps: Vec::new(),
            locals: Vec::new(),
            scopes: vec![BTreeMap::new()],
            loops: Vec::new(),
            cases: Vec::new(),
            ret: CType::Void,
            name: String::new(),
        }
    }
}

/// Baja la unidad de traduccion a un modulo de IR. `symbols` son los registros del dispositivo.
pub fn lower(file: &str, unit: &Unit, symbols: &DeviceSymbols, debug: bool) -> Result<Module> {
    let mut l = Lower {
        file,
        symbols,
        module: Module::default(),
        globals: BTreeMap::new(),
        functions: BTreeMap::new(),
        intrinsics: BTreeMap::new(),
        pending_intrinsics: Vec::new(),
        body: Body::empty(),
        line: 0,
        debug,
        texts: None,
    };
    if debug {
        l.module.files = vec![file.to_string()];
    }
    l.module.adc_acq_ns = 11_500;
    for (name, e) in &unit.enumerators {
        l.line = e.line;
        let v = l.constant_int(e, "el valor de un enum")?;
        l.globals.insert(name.clone(), Symbol::Const(INT.wrap(v), INT));
    }
    // las firmas primero: una funcion puede llamar a otra definida despues
    let mut order = Vec::new();
    for item in &unit.items {
        let Item::Function(f) = item else { continue };
        l.line = f.line;
        let params: Vec<CType> = f.params.iter().map(|p| p.1).collect();
        if params.contains(&CType::Void) {
            return l.error("PYC2002", format!("parametro void en '{}'", f.name));
        }
        match l.functions.get_mut(&f.name) {
            Some(s) => {
                if s.ret != f.ret || s.params != params {
                    return l.error("PYC2003", format!("'{}' se declara dos veces con tipos distintos", f.name));
                }
                if f.body.is_some() && s.defined {
                    return l.error("PYC2003", format!("la funcion '{}' se define dos veces", f.name));
                }
                s.defined |= f.body.is_some();
                s.is_interrupt |= f.is_interrupt;
            }
            None => {
                l.functions.insert(f.name.clone(), Signature { index: usize::MAX, ret: f.ret, params, is_interrupt: f.is_interrupt, defined: f.body.is_some(), line: f.line });
            }
        }
        if f.body.is_some() {
            order.push(f);
        }
    }
    for (k, f) in order.iter().enumerate() {
        if let Some(s) = l.functions.get_mut(&f.name) {
            s.index = k;
        }
    }
    for item in &unit.items {
        if let Item::Var(v) = item {
            l.global(v)?;
        }
    }
    let mut built = Vec::new();
    for f in &order {
        built.push(l.function(f)?);
    }
    l.module.functions = built;
    let extra = std::mem::take(&mut l.pending_intrinsics);
    l.module.functions.extend(extra);
    l.check_program()?;
    Ok(l.module)
}

impl Lower<'_> {
    fn error<T>(&self, code: &'static str, message: impl Into<String>) -> Result<T> {
        Err(Diagnostic { file: self.file.to_string(), line: self.line, code, message: message.into(), warning: false })
    }
    fn unsupported<T>(&self, what: &str) -> Result<T> {
        self.error("PYC2001", format!("PyxPic todavia no admite {what} en C (docs/plan-c.md)"))
    }

    // ---- constantes ---------------------------------------------------------------------------------

    fn lookup(&self, name: &str) -> Option<&Symbol> {
        self.body.scopes.iter().rev().find_map(|s| s.get(name)).or_else(|| self.globals.get(name))
    }

    /// El valor de una expresion constante, sin generar codigo. `None` si no es constante.
    fn evaluate(&self, e: &Expr) -> Result<Option<Value>> {
        Ok(match &e.kind {
            ExprKind::Int { value, ty } => Some(Value::Const(*value, *ty)),
            ExprKind::Float(v) => Some(Value::Float(*v)),
            ExprKind::Ident(name) => match self.lookup(name) {
                Some(Symbol::Const(v, t)) => Some(Value::Const(*v, *t)),
                _ => None,
            },
            ExprKind::SizeofType(t) => Some(Value::Const(i128::from(t.size()), UINT)),
            ExprKind::Sizeof(inner) => Some(Value::Const(i128::from(self.size_of(inner)?), UINT)),
            ExprKind::Cast(t, inner) => match self.evaluate(inner)? {
                Some(v) if *t != CType::Void => Some(Value::Const(self.constant_as(v, *t), *t)),
                _ => None,
            },
            ExprKind::Unary(op, inner) => {
                let Some(v) = self.evaluate(inner)? else { return Ok(None) };
                Some(match (op, v) {
                    (UnaryKind::Not, Value::Float(f)) => Value::Const(i128::from(f == 0.0), INT),
                    (UnaryKind::Not, Value::Const(v, _)) => Value::Const(i128::from(v == 0), INT),
                    (UnaryKind::Neg, Value::Float(f)) => Value::Float(-f),
                    (UnaryKind::Plus, Value::Float(f)) => Value::Float(f),
                    (UnaryKind::Neg, Value::Const(v, t)) => Value::Const(promote(t).wrap(-v), promote(t)),
                    (UnaryKind::Plus, Value::Const(v, t)) => Value::Const(v, promote(t)),
                    (UnaryKind::Invert, Value::Const(v, t)) => Value::Const(promote(t).wrap(!v), promote(t)),
                    _ => return Ok(None),
                })
            }
            ExprKind::Binary(op, a, b) => {
                let Some(x) = self.evaluate(a)? else { return Ok(None) };
                // `0 && f()` y `1 || f()` no evaluan el segundo operando
                if let (BinaryOp::LogicalAnd | BinaryOp::LogicalOr, Value::Const(v, _)) = (op, x) {
                    if (v != 0) == (*op == BinaryOp::LogicalOr) {
                        return Ok(Some(Value::Const(i128::from(v != 0), INT)));
                    }
                }
                let Some(y) = self.evaluate(b)? else { return Ok(None) };
                Some(self.fold(*op, x, y)?)
            }
            ExprKind::Conditional(c, a, b) => match self.evaluate(c)? {
                Some(Value::Const(v, _)) => self.evaluate(if v != 0 { a } else { b })?,
                _ => None,
            },
            _ => None,
        })
    }

    fn constant_as(&self, v: Value, t: CType) -> i128 {
        match v {
            Value::Const(v, _) => t.wrap(v),
            Value::Float(f) => {
                if t == CType::Bool {
                    i128::from(f != 0.0)
                } else {
                    t.wrap(f as i128)
                }
            }
            _ => 0,
        }
    }

    fn fold(&self, op: BinaryOp, a: Value, b: Value) -> Result<Value> {
        use BinaryOp::*;
        let truth = |v: Value| match v {
            Value::Const(v, _) => v != 0,
            Value::Float(f) => f != 0.0,
            _ => false,
        };
        if matches!(op, LogicalAnd | LogicalOr) {
            let r = if op == LogicalAnd { truth(a) && truth(b) } else { truth(a) || truth(b) };
            return Ok(Value::Const(i128::from(r), INT));
        }
        if let (Value::Float(_), _) | (_, Value::Float(_)) = (a, b) {
            let as_f = |v: Value| match v {
                Value::Float(f) => f,
                Value::Const(v, _) => v as f64,
                _ => 0.0,
            };
            let (x, y) = (as_f(a), as_f(b));
            let b = |r: bool| Value::Const(i128::from(r), INT);
            return Ok(match op {
                Add => Value::Float(x + y),
                Sub => Value::Float(x - y),
                Mul => Value::Float(x * y),
                Div => Value::Float(x / y),
                Eq => b(x == y),
                Ne => b(x != y),
                Lt => b(x < y),
                Le => b(x <= y),
                Gt => b(x > y),
                Ge => b(x >= y),
                _ => return self.error("PYC2004", "operacion no valida con decimales"),
            });
        }
        let (Value::Const(x, tx), Value::Const(y, ty)) = (a, b) else { return self.error("PYC2004", "operacion no valida") };
        let t = if matches!(op, Shl | Shr) { promote(tx) } else { common(tx, ty) };
        let (x, y) = (t.wrap(x), if matches!(op, Shl | Shr) { y } else { t.wrap(y) });
        if matches!(op, Div | Mod) && y == 0 {
            return self.error("PYC2005", "division por cero en una expresion constante");
        }
        let r = match op {
            Add => x + y,
            Sub => x - y,
            Mul => x.wrapping_mul(y),
            Div => x / y,
            Mod => x % y,
            Shl => x.wrapping_shl(y as u32),
            Shr => x >> y.clamp(0, 127),
            And => x & y,
            Or => x | y,
            Xor => x ^ y,
            _ => {
                let r = match op {
                    Eq => x == y,
                    Ne => x != y,
                    Lt => x < y,
                    Le => x <= y,
                    Gt => x > y,
                    _ => x >= y,
                };
                return Ok(Value::Const(i128::from(r), INT));
            }
        };
        Ok(Value::Const(t.wrap(r), t))
    }

    fn size_of(&self, e: &Expr) -> Result<u32> {
        Ok(match &e.kind {
            ExprKind::Ident(name) => match self.lookup(name) {
                Some(Symbol::Var(_, t)) | Some(Symbol::Const(_, t)) => t.size(),
                Some(Symbol::Array { elem, len, .. }) | Some(Symbol::Rom { elem, len, .. }) => elem.size() * *len as u32,
                None => match self.symbols.registers.get(name) {
                    Some(r) => u32::from(r.size),
                    None => return self.error("PYC2006", format!("'{name}' no esta declarado")),
                },
            },
            ExprKind::Int { ty, .. } => ty.size(),
            ExprKind::Cast(t, _) => t.size(),
            ExprKind::Str(s) => s.len() as u32 + 1,
            ExprKind::Index(base, _) => match &base.kind {
                ExprKind::Ident(name) => match self.lookup(name) {
                    Some(Symbol::Array { elem, .. }) | Some(Symbol::Rom { elem, .. }) => elem.size(),
                    _ => return self.unsupported("sizeof de esa expresion"),
                },
                _ => return self.unsupported("sizeof de esa expresion"),
            },
            _ => return self.unsupported("sizeof de esa expresion (usa sizeof(tipo))"),
        })
    }

    fn constant_int(&self, e: &Expr, what: &str) -> Result<i128> {
        match self.evaluate(e)? {
            Some(Value::Const(v, _)) => Ok(v),
            _ => self.error("PYC2007", format!("{what} tiene que ser una constante entera")),
        }
    }

    // ---- textos en la memoria de programa -----------------------------------------------------------

    fn text_table(&mut self) -> usize {
        match self.texts {
            Some(t) => t,
            None => {
                self.module.roms.push(("__textos".to_string(), Vec::new()));
                let t = self.module.roms.len() - 1;
                self.texts = Some(t);
                t
            }
        }
    }

    /// La posicion de `bytes` en la tabla de textos (un texto repetido se guarda una vez).
    fn intern(&mut self, bytes: &[u8]) -> Result<i128> {
        let table = self.text_table();
        let pool = &mut self.module.roms[table].1;
        if let Some(at) = pool.windows(bytes.len().max(1)).position(|w| w == bytes) {
            return Ok(at as i128);
        }
        let at = pool.len();
        if at + bytes.len() > 256 {
            return self.unsupported("mas de 256 bytes de textos y tablas usados por puntero");
        }
        pool.extend_from_slice(bytes);
        Ok(at as i128)
    }

    /// El valor de un puntero: una cadena, una tabla `const` por su nombre, otro puntero o puntero +- entero.
    fn pointer_value(&mut self, e: &Expr, target: CType) -> Result<Value> {
        self.line = e.line;
        match &e.kind {
            ExprKind::Str(s) => {
                let mut bytes = s.clone();
                bytes.push(0);
                Ok(Value::Const(self.intern(&bytes)?, target))
            }
            // `tabla + n`: el nombre de la tabla vale como puntero a su primer elemento
            ExprKind::Binary(op @ (BinaryOp::Add | BinaryOp::Sub), a, b) => {
                let (base, offset) = if self.is_pointer(a) {
                    (a, b)
                } else if *op == BinaryOp::Add && self.is_pointer(b) {
                    (b, a)
                } else {
                    return self.error("PYC2024", "aqui va un puntero a texto: una cadena, una tabla const u otro 'const char *'");
                };
                let base = self.pointer_value(base, target)?;
                let offset = self.expression(offset)?;
                self.arithmetic(*op, base, offset)
            }
            ExprKind::Ident(name) => match self.lookup(name).cloned() {
                Some(Symbol::Rom { index, .. }) => {
                    let bytes = self.module.roms[index].1.clone();
                    Ok(Value::Const(self.intern(&bytes)?, target))
                }
                Some(Symbol::Array { .. }) => self.unsupported("punteros a arreglos de RAM"),
                _ => self.pointer_result(e, target),
            },
            _ => self.pointer_result(e, target),
        }
    }

    /// La expresion vale como puntero: una cadena, el nombre de una tabla `const`, un puntero o puntero +- entero.
    fn is_pointer(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Str(_) => true,
            ExprKind::Ident(name) if matches!(self.lookup(name), Some(Symbol::Rom { .. })) => true,
            ExprKind::Binary(BinaryOp::Add | BinaryOp::Sub, a, b) => self.is_pointer(a) || self.is_pointer(b),
            _ => matches!(self.static_type(e), CType::Text { .. }),
        }
    }

    fn pointer_result(&mut self, e: &Expr, target: CType) -> Result<Value> {
        match self.expression(e)? {
            Value::Op(o, CType::Text { .. }) => Ok(Value::Op(o, target)),
            Value::Const(v, CType::Text { .. }) => Ok(Value::Const(v, target)),
            _ => self.error("PYC2024", "aqui va un puntero a texto: una cadena, una tabla const u otro 'const char *'"),
        }
    }

    // ---- declaraciones ------------------------------------------------------------------------------

    fn new_global(&mut self, name: String, ty: CType, init: i128) -> Place {
        self.module.globals.push(Global { name, ty: ir_type(ty), init, is_const: false });
        Place::Global((self.module.globals.len() - 1) as u32)
    }

    /// Una variable global (o `static` local, con `name` calificado).
    fn static_symbol(&mut self, v: &VarDecl, name: String) -> Result<Symbol> {
        if v.ty == CType::Void {
            return self.error("PYC2002", format!("'{}' no puede ser void", v.name));
        }
        if let Some(size) = &v.array {
            return self.array(v, name, size.as_deref());
        }
        if matches!(v.ty, CType::Text { .. }) {
            let init = match &v.init {
                None => 0,
                Some(Initializer::Expr(e)) => match self.pointer_value(e, v.ty)? {
                    Value::Const(at, _) => at,
                    _ => return self.error("PYC2007", format!("el valor inicial de '{}' tiene que ser constante", v.name)),
                },
                Some(Initializer::List(_)) => return self.error("PYC2002", format!("'{}' no es un arreglo", v.name)),
            };
            return Ok(Symbol::Var(self.new_global(name, v.ty, init), v.ty));
        }
        let init = match &v.init {
            None => 0,
            Some(Initializer::Expr(e)) => match self.evaluate(e)? {
                Some(x) => self.constant_as(x, v.ty),
                None => return self.error("PYC2007", format!("el valor inicial de '{}' tiene que ser constante", v.name)),
            },
            Some(Initializer::List(_)) => return self.error("PYC2002", format!("'{}' no es un arreglo", v.name)),
        };
        if v.is_const {
            return Ok(Symbol::Const(init, v.ty));
        }
        Ok(Symbol::Var(self.new_global(name, v.ty, init), v.ty))
    }

    fn array(&mut self, v: &VarDecl, name: String, size: Option<&Expr>) -> Result<Symbol> {
        if v.ty.bits() > 8 {
            return self.unsupported("arreglos de elementos de mas de un byte");
        }
        let values: Option<Vec<u8>> = match &v.init {
            None => None,
            Some(Initializer::List(list)) => {
                let mut out = Vec::new();
                for e in list {
                    match self.evaluate(e)? {
                        Some(x) => out.push(self.constant_as(x, v.ty) as u8),
                        None => return self.error("PYC2007", format!("los valores de '{}' tienen que ser constantes", v.name)),
                    }
                }
                Some(out)
            }
            Some(Initializer::Expr(Expr { kind: ExprKind::Str(s), .. })) => {
                let mut out = s.clone();
                out.push(0);
                Some(out)
            }
            Some(Initializer::Expr(_)) => return self.error("PYC2002", format!("'{}' necesita una lista {{...}} o una cadena", v.name)),
        };
        let declared = match size {
            Some(e) => Some(self.constant_int(e, "el tamaño de un arreglo")?),
            None => None,
        };
        let len = match (declared, &values) {
            (Some(n), Some(values)) => {
                // `char s[3] = "abc";` es valido: se pierde el 0 final
                let is_string = matches!(v.init, Some(Initializer::Expr(_)));
                if (values.len() as i128) > n + i128::from(is_string) {
                    return self.error("PYC2008", format!("'{}' tiene mas valores que elementos", v.name));
                }
                n
            }
            (Some(n), None) => n,
            (None, Some(values)) => values.len() as i128,
            (None, None) => return self.error("PYC2008", format!("'{}' no tiene tamaño", v.name)),
        };
        let max = if v.is_const { 256 } else { 255 };
        if !(1..=max).contains(&len) {
            return self.error("PYC2008", format!("'{}': un arreglo tiene de 1 a {max} elementos", v.name));
        }
        let len = len as usize;
        let mut values = values;
        if let Some(values) = &mut values {
            values.resize(len, 0);
        }
        if v.is_const {
            self.module.roms.push((name, values.unwrap_or_else(|| vec![0; len])));
            Ok(Symbol::Rom { index: self.module.roms.len() - 1, elem: v.ty, len })
        } else {
            self.module.arrays.push((name, len));
            self.module.array_inits.push(values.unwrap_or_default());
            Ok(Symbol::Array { index: self.module.arrays.len() - 1, elem: v.ty, len })
        }
    }

    fn global(&mut self, v: &VarDecl) -> Result<()> {
        self.line = v.line;
        if v.is_extern && v.init.is_none() {
            return self.unsupported("variables extern definidas en otro archivo");
        }
        if self.globals.contains_key(&v.name) || self.functions.contains_key(&v.name) {
            return self.error("PYC2003", format!("'{}' ya esta declarado", v.name));
        }
        let symbol = self.static_symbol(v, v.name.clone())?;
        self.globals.insert(v.name.clone(), symbol);
        Ok(())
    }

    fn function(&mut self, f: &FunctionDef) -> Result<Function> {
        self.line = f.line;
        self.body = Body::empty();
        self.body.ret = f.ret;
        self.body.name = f.name.clone();
        let is_interrupt = self.functions[&f.name].is_interrupt;
        if is_interrupt && (f.ret != CType::Void || !f.params.is_empty()) {
            return self.error("PYC2009", "la funcion __interrupt() es void y sin parametros");
        }
        if f.name == "main" && !f.params.is_empty() {
            return self.error("PYC2009", "main no tiene parametros");
        }
        for (name, ty) in &f.params {
            self.body.locals.push(Local { name: name.clone(), ty: ir_type(*ty), is_param: true });
            let place = Place::Local((self.body.locals.len() - 1) as u32);
            if !name.is_empty() && self.body.scopes[0].insert(name.clone(), Symbol::Var(place, *ty)).is_some() {
                return self.error("PYC2003", format!("el parametro '{name}' se repite"));
            }
        }
        for s in f.body.as_deref().unwrap_or_default() {
            self.statement(s)?;
        }
        // al final sin `return`: en una funcion con valor es indefinido en C; aqui devuelve 0
        let ret = self.body.ret;
        let end = (ret != CType::Void).then(|| Operand::Const { value: 0, ty: ir_type(ret) });
        self.terminate(Terminator::Return(end));
        let body = std::mem::replace(&mut self.body, Body::empty());
        Ok(Function {
            name: f.name.clone(),
            is_interrupt,
            is_init: false,
            num_params: f.params.len(),
            ret: ir_type(ret),
            locals: body.locals,
            temps: body.temps,
            blocks: body.blocks.into_iter().map(|(insts, term)| Block { insts, term: term.unwrap_or(Terminator::Unreachable) }).collect(),
            asm: None,
        })
    }

    // ---- bloques y temporales -----------------------------------------------------------------------

    fn emit(&mut self, inst: Inst) {
        let current = self.body.current;
        if self.body.blocks[current].1.is_none() {
            self.body.blocks[current].0.push(inst);
        }
    }
    fn block(&mut self) -> usize {
        self.body.blocks.push((Vec::new(), None));
        self.body.blocks.len() - 1
    }
    /// Cierra el bloque en curso (si aun no lo estaba).
    fn terminate(&mut self, term: Terminator) {
        let current = self.body.current;
        if self.body.blocks[current].1.is_none() {
            self.body.blocks[current].1 = Some(term);
        }
    }
    fn go(&mut self, to: usize) {
        self.terminate(Terminator::Jump(to));
    }
    /// Lo que sigue a un `break`, `return`...: codigo que no se alcanza.
    fn dead(&mut self) {
        self.body.current = self.block();
    }
    fn temp(&mut self, ty: CType) -> Place {
        self.body.temps.push(ir_type(ty));
        Place::Temp((self.body.temps.len() - 1) as u32)
    }

    // ---- conversiones -------------------------------------------------------------------------------

    fn convert(&mut self, v: Value, to: CType) -> Result<Value> {
        Ok(match v {
            _ if to == CType::Void => Value::Void,
            Value::Const(_, CType::Text { .. }) | Value::Op(_, CType::Text { .. }) if !matches!(to, CType::Text { .. }) => return self.error("PYC2024", "un puntero no se convierte a numero"),
            Value::Op(o, CType::Text { .. }) => Value::Op(o, to),
            Value::Const(..) | Value::Float(_) => Value::Const(self.constant_as(v, to), to),
            Value::Void => return self.error("PYC2010", "se usa el valor de una funcion void"),
            Value::Op(_, from) if from == to => v,
            Value::Op(src, from) => {
                let dst = self.temp(to);
                if to == CType::Bool {
                    self.emit(Inst::Compare { dst, op: CmpOp::Ne, lhs: src, rhs: Operand::Const { value: 0, ty: ir_type(from) } });
                } else {
                    self.emit(Inst::Cast { dst, src });
                }
                Value::Op(Operand::Place(dst), to)
            }
        })
    }

    fn operand(&mut self, v: Value, to: CType) -> Result<Operand> {
        match self.convert(v, to)? {
            Value::Const(value, ty) => Ok(Operand::Const { value, ty: ir_type(ty) }),
            Value::Op(o, _) => Ok(o),
            _ => self.error("PYC2010", "se usa el valor de una funcion void"),
        }
    }

    fn type_of_value(&self, v: Value) -> Result<CType> {
        match v {
            Value::Const(_, t) | Value::Op(_, t) => Ok(t),
            Value::Float(_) => self.unsupported("calculos de punto flotante en ejecucion"),
            Value::Void => self.error("PYC2010", "se usa el valor de una funcion void"),
        }
    }

    // ---- lugares ------------------------------------------------------------------------------------

    fn lvalue(&mut self, e: &Expr) -> Result<LValue> {
        self.line = e.line;
        match &e.kind {
            ExprKind::Ident(name) => match self.lookup(name).cloned() {
                Some(Symbol::Var(place, t)) => Ok(LValue::Var(place, t)),
                Some(Symbol::Const(..)) => self.error("PYC2011", format!("'{name}' es constante: no se puede cambiar")),
                Some(Symbol::Array { .. }) | Some(Symbol::Rom { .. }) => self.unsupported("usar un arreglo sin indice (es un puntero)"),
                None => {
                    if let Some(r) = self.symbols.registers.get(name) {
                        let ty = if r.size == 2 { UINT } else { UCHAR };
                        return Ok(LValue::Register { name: name.clone(), address: r.address, ty });
                    }
                    if let Some(&bit) = self.symbols.bits.get(name) {
                        return Ok(LValue::Field { name: name.clone(), address: bit / 8, bit: (bit % 8) as u8, width: 1 });
                    }
                    self.error("PYC2006", format!("'{name}' no esta declarado"))
                }
            },
            ExprKind::Member(base, field) => {
                let ExprKind::Ident(var) = &base.kind else { return self.unsupported("miembros de estructuras propias") };
                if !self.symbols.structs.contains_key(var) {
                    return self.error("PYC2006", format!("'{var}' no es una variable de campos del dispositivo (como PORTBbits)"));
                }
                match self.symbols.field(var, field) {
                    Some((address, bit, width)) if bit + width <= 8 => Ok(LValue::Field { name: format!("{var}.{field}"), address, bit, width }),
                    Some(_) => self.unsupported("campos de bits que cruzan dos bytes"),
                    None => self.error("PYC2006", format!("'{var}' no tiene el campo '{field}'")),
                }
            }
            ExprKind::Index(base, index) => {
                let ExprKind::Ident(name) = &base.kind else { return self.unsupported("indexar algo que no es un arreglo") };
                match self.lookup(name).cloned() {
                    Some(Symbol::Array { index: array, elem, len }) => {
                        let index = self.index(index, len)?;
                        Ok(LValue::Element { array, index, elem })
                    }
                    Some(Symbol::Rom { .. }) => self.error("PYC2011", format!("'{name}' es const: esta en la memoria de programa")),
                    Some(_) => self.unsupported("indexar algo que no es un arreglo (punteros)"),
                    None => self.error("PYC2006", format!("'{name}' no esta declarado")),
                }
            }
            _ => self.error("PYC2011", "a la izquierda de la asignacion no hay una variable"),
        }
    }

    /// El indice de un arreglo, como `uint8`.
    fn index(&mut self, e: &Expr, len: usize) -> Result<Operand> {
        if let Some(Value::Const(v, _)) = self.evaluate(e)? {
            if v < 0 || v >= len as i128 {
                return self.error("PYC2012", format!("el indice {v} esta fuera del arreglo (0..{})", len - 1));
            }
        }
        let v = self.expression(e)?;
        self.type_of_value(v)?;
        self.operand(v, UCHAR)
    }

    fn register(&mut self, name: &str, address: u16, bit: Option<u8>, op: RegOp, dst: Option<Place>, arg: Option<Operand>) {
        self.emit(Inst::Reg { call: RegCall { reg: name.to_string(), addr: address, bit, op }, dst, arg });
    }

    fn read_byte(&mut self, name: &str, address: u16) -> Operand {
        let dst = self.temp(UCHAR);
        self.register(name, address, None, RegOp::Read, Some(dst), None);
        Operand::Place(dst)
    }

    fn load(&mut self, lv: &LValue) -> Result<Value> {
        Ok(match lv {
            LValue::Var(p, t) => Value::Op(Operand::Place(*p), *t),
            LValue::Register { name, address, ty } => {
                if ty.size() == 1 {
                    Value::Op(self.read_byte(name, *address), UCHAR)
                } else {
                    let low = self.read_byte(name, *address);
                    let high = self.read_byte(name, *address + 1);
                    let low = self.operand(Value::Op(low, UCHAR), UINT)?;
                    let high = self.operand(Value::Op(high, UCHAR), UINT)?;
                    let shifted = self.binary_into(BinOp::Shl, high, Operand::Const { value: 8, ty: ir_type(UCHAR) }, UINT);
                    Value::Op(self.binary_into(BinOp::BitOr, shifted, low, UINT), UINT)
                }
            }
            LValue::Field { name, address, bit, width } => {
                if *width == 1 {
                    let dst = self.temp(UCHAR);
                    self.register(name, *address, Some(*bit), RegOp::Value, Some(dst), None);
                    Value::Op(Operand::Place(dst), UCHAR)
                } else {
                    let mut v = self.read_byte(name, *address);
                    if *bit > 0 {
                        v = self.binary_into(BinOp::Shr, v, Operand::Const { value: i128::from(*bit), ty: ir_type(UCHAR) }, UCHAR);
                    }
                    if bit + width < 8 {
                        v = self.binary_into(BinOp::BitAnd, v, Operand::Const { value: (1 << width) - 1, ty: ir_type(UCHAR) }, UCHAR);
                    }
                    Value::Op(v, UCHAR)
                }
            }
            LValue::Element { array, index, elem } => {
                let dst = self.temp(UCHAR);
                self.emit(Inst::ArrGet { dst, arr: *array, index: *index });
                let v = Value::Op(Operand::Place(dst), UCHAR);
                self.convert(v, *elem)?
            }
        })
    }

    /// Guarda `v` y devuelve el valor de la asignacion (el guardado).
    fn store(&mut self, lv: &LValue, v: Value) -> Result<Value> {
        self.type_of_value(match v {
            Value::Float(f) => Value::Const(f as i128, LONG),
            other => other,
        })?;
        if let LValue::Register { name, address, .. } | LValue::Field { name, address, .. } = lv {
            if let Some((_, reserved)) = RESERVED.iter().find(|r| r.0 == *address & 0x7F) {
                return self.error("PYC2013", format!("no se puede escribir {name}: {reserved} lo usa el codigo que genera el compilador"));
            }
        }
        Ok(match lv {
            LValue::Var(p, t) => {
                let o = self.operand(v, *t)?;
                if !self.retarget(o, *p) {
                    self.emit(Inst::Copy { dst: *p, src: o });
                }
                Value::Op(Operand::Place(*p), *t)
            }
            LValue::Register { name, address, ty } => {
                let o = self.operand(v, *ty)?;
                if ty.size() == 1 {
                    self.register(name, *address, None, RegOp::Write, None, Some(o));
                } else {
                    let low = self.operand(Value::Op(o, UINT), UCHAR)?;
                    let high = self.binary_into(BinOp::Shr, o, Operand::Const { value: 8, ty: ir_type(UCHAR) }, UINT);
                    let high = self.operand(Value::Op(high, UINT), UCHAR)?;
                    // el byte alto primero: el bajo es el que suele poner en marcha lo que se configura
                    self.register(name, *address + 1, None, RegOp::Write, None, Some(high));
                    self.register(name, *address, None, RegOp::Write, None, Some(low));
                }
                match o {
                    Operand::Const { value, .. } => Value::Const(value, *ty),
                    o => Value::Op(o, *ty),
                }
            }
            LValue::Field { name, address, bit, width } => {
                // un campo de bits guarda los bits bajos del valor
                let mask = (1i128 << width) - 1;
                let byte = match v {
                    Value::Const(..) | Value::Float(_) => {
                        let value = self.constant_as(v, LONG) & mask;
                        if *width == 1 {
                            let op = if value != 0 { RegOp::Set } else { RegOp::Clear };
                            self.register(name, *address, Some(*bit), op, None, None);
                            return Ok(Value::Const(value, UCHAR));
                        }
                        Operand::Const { value, ty: ir_type(UCHAR) }
                    }
                    _ => {
                        let o = self.operand(v, UCHAR)?;
                        self.binary_into(BinOp::BitAnd, o, Operand::Const { value: mask, ty: ir_type(UCHAR) }, UCHAR)
                    }
                };
                if *width == 1 {
                    let cond = self.operand(Value::Op(byte, UCHAR), CType::Bool)?;
                    let (set, clear, end) = (self.block(), self.block(), self.block());
                    self.terminate(Terminator::Branch { cond, then_bb: set, else_bb: clear });
                    for (block, op) in [(set, RegOp::Set), (clear, RegOp::Clear)] {
                        self.body.current = block;
                        self.register(name, *address, Some(*bit), op, None, None);
                        self.go(end);
                    }
                    self.body.current = end;
                } else {
                    let old = self.read_byte(name, *address);
                    let keep = !(mask << bit) & 0xFF;
                    let mut new = self.binary_into(BinOp::BitAnd, old, Operand::Const { value: keep, ty: ir_type(UCHAR) }, UCHAR);
                    let shifted = match byte {
                        Operand::Const { value, .. } => Operand::Const { value: value << bit, ty: ir_type(UCHAR) },
                        o if *bit > 0 => self.binary_into(BinOp::Shl, o, Operand::Const { value: i128::from(*bit), ty: ir_type(UCHAR) }, UCHAR),
                        o => o,
                    };
                    new = self.binary_into(BinOp::BitOr, new, shifted, UCHAR);
                    self.register(name, *address, None, RegOp::Write, None, Some(new));
                }
                match byte {
                    Operand::Const { value, .. } => Value::Const(value, UCHAR),
                    o => Value::Op(o, UCHAR),
                }
            }
            LValue::Element { array, index, elem } => {
                let o = self.operand(v, *elem)?;
                let byte = self.operand(
                    match o {
                        Operand::Const { value, .. } => Value::Const(value, *elem),
                        o => Value::Op(o, *elem),
                    },
                    UCHAR,
                )?;
                self.emit(Inst::ArrSet { arr: *array, index: *index, value: byte });
                match o {
                    Operand::Const { value, .. } => Value::Const(value, *elem),
                    o => Value::Op(o, *elem),
                }
            }
        })
    }

    /// Si `value` es el temporal que acaba de calcularse, la instruccion escribe directamente en `dst` (sin copia).
    fn retarget(&mut self, value: Operand, dst: Place) -> bool {
        let Operand::Place(t @ Place::Temp(_)) = value else { return false };
        let current = self.body.current;
        if self.body.blocks[current].1.is_some() {
            return false;
        }
        match self.body.blocks[current].0.last_mut() {
            // un desplazamiento copia primero su operando: la cantidad no puede estar en el destino
            Some(Inst::Binary { dst: d, op, rhs, .. }) if *d == t && !(matches!(op, BinOp::Shl | BinOp::Shr) && *rhs == Operand::Place(dst)) => {
                *d = dst;
                true
            }
            Some(Inst::Unary { dst: d, .. }) if *d == t => {
                *d = dst;
                true
            }
            Some(Inst::Call { dst: Some(d), .. }) if *d == t => {
                *d = dst;
                true
            }
            _ => false,
        }
    }

    fn binary_into(&mut self, op: BinOp, lhs: Operand, rhs: Operand, ty: CType) -> Operand {
        let dst = self.temp(ty);
        self.emit(Inst::Binary { dst, op, lhs, rhs });
        Operand::Place(dst)
    }

    // ---- expresiones --------------------------------------------------------------------------------

    /// El valor de `e` convertido a `target`, calculando en el ancho de `target` cuando el resultado es el mismo.
    fn expression_as(&mut self, e: &Expr, target: CType) -> Result<Value> {
        self.line = e.line;
        if matches!(target, CType::Text { .. }) {
            return self.pointer_value(e, target);
        }
        if let Some(v) = self.evaluate(e)? {
            return self.convert(v, target);
        }
        // solo si el destino no es mas ancho que el tipo de C de la expresion (`uint32 = uint16 + uint16` desborda a 16 bits) y sin decimales
        // dentro (`a * 1.5` no es `a * 1`)
        if matches!(target, CType::Int { .. }) && target.bits() <= self.static_type(e).bits() && !has_float(e) {
            match &e.kind {
                ExprKind::Binary(op @ (BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::And | BinaryOp::Or | BinaryOp::Xor), a, b) => {
                    let a = self.expression_as(a, target)?;
                    let a = self.operand(a, target)?;
                    let b = self.expression_as(b, target)?;
                    let b = self.operand(b, target)?;
                    return Ok(Value::Op(self.binary_into(ir_binary(*op), a, b, target), target));
                }
                ExprKind::Binary(BinaryOp::Shl, a, b) => {
                    if let Some(Value::Const(n, _)) = self.evaluate(b)? {
                        if (0..32).contains(&n) {
                            if n >= i128::from(target.bits()) {
                                let v = self.expression(a)?;
                                self.type_of_value(v)?;
                                return Ok(Value::Const(0, target));
                            }
                            let a = self.expression_as(a, target)?;
                            let a = self.operand(a, target)?;
                            let amount = Operand::Const { value: n, ty: ir_type(UCHAR) };
                            return Ok(Value::Op(self.binary_into(BinOp::Shl, a, amount, target), target));
                        }
                    }
                }
                ExprKind::Unary(UnaryKind::Invert, a) => {
                    let a = self.expression_as(a, target)?;
                    let src = self.operand(a, target)?;
                    let dst = self.temp(target);
                    self.emit(Inst::Unary { dst, op: UnaryOp::Invert, src });
                    return Ok(Value::Op(Operand::Place(dst), target));
                }
                _ => {}
            }
        }
        let v = self.expression(e)?;
        self.convert(v, target)
    }

    /// Evalua `e` por sus efectos, sin conservar el valor.
    fn discard(&mut self, e: &Expr) -> Result<()> {
        self.line = e.line;
        match &e.kind {
            ExprKind::Step { target, delta, .. } => {
                let lv = self.lvalue(target)?;
                self.compound(&lv, if *delta > 0 { BinaryOp::Add } else { BinaryOp::Sub }, None)?;
            }
            ExprKind::Comma(a, b) => {
                self.discard(a)?;
                self.discard(b)?;
            }
            ExprKind::Cast(CType::Void, inner) => self.discard(inner)?,
            _ => {
                self.expression(e)?;
            }
        }
        Ok(())
    }

    /// `lv op= value` (o `++`/`--` si `value` es `None`).
    fn compound(&mut self, lv: &LValue, op: BinaryOp, value: Option<&Expr>) -> Result<Value> {
        use BinaryOp::*;
        let ty = lv.ty();
        if let LValue::Field { name, address, bit, width: 1 } = lv {
            // `PORTBbits.RB0 ^= 1` invierte el bit con una instruccion
            if op == Xor {
                if let Some(Value::Const(1, _)) = value.map(|e| self.evaluate(e)).transpose()?.flatten() {
                    self.register(name, *address, Some(*bit), RegOp::Toggle, None, None);
                    return Ok(Value::Op(Operand::Const { value: 0, ty: ir_type(UCHAR) }, UCHAR));
                }
            }
        }
        let one = Expr { kind: ExprKind::Int { value: 1, ty: INT }, line: self.line };
        let value = value.unwrap_or(&one);
        // se calcula en el ancho del destino cuando el resultado truncado es el mismo
        if matches!(ty, CType::Text { .. }) {
            if !matches!(op, Add | Sub) {
                return self.error("PYC2024", "con un puntero solo vale sumar o restar un entero");
            }
            let old = self.load(lv)?;
            let rhs = self.expression(value)?;
            let result = self.arithmetic(op, old, rhs)?;
            return self.store(lv, result);
        }
        let narrow = matches!(op, Add | Sub | Mul | And | Or | Xor) && ty != CType::Bool && !has_float(value);
        if has_float(value) {
            return self.unsupported("calculos de punto flotante en ejecucion");
        }
        let old = self.load(lv)?;
        let result = if narrow {
            let rhs = self.expression_as(value, ty)?;
            let rhs = self.operand(rhs, ty)?;
            let lhs = self.operand(old, ty)?;
            Value::Op(self.binary_into(ir_binary(op), lhs, rhs, ty), ty)
        } else {
            let rhs = self.expression(value)?;
            self.arithmetic(op, old, rhs)?
        };
        self.store(lv, result)
    }

    /// Una operacion aritmetica o de bits con las conversiones de C.
    fn arithmetic(&mut self, op: BinaryOp, a: Value, b: Value) -> Result<Value> {
        use BinaryOp::*;
        let (ta, tb) = (self.type_of_value(a)?, self.type_of_value(b)?);
        if matches!(ta, CType::Text { .. }) || matches!(tb, CType::Text { .. }) {
            let (pointer, offset, t) = match (ta, tb, op) {
                (t @ CType::Text { .. }, CType::Int { .. } | CType::Bool, Add | Sub) => (a, b, t),
                (CType::Int { .. } | CType::Bool, t @ CType::Text { .. }, Add) => (b, a, t),
                _ => return self.error("PYC2024", "con un puntero solo vale sumar o restar un entero"),
            };
            let offset = self.operand(offset, UCHAR)?;
            let pointer = match pointer {
                Value::Const(v, _) => Operand::Const { value: v, ty: ir_type(UCHAR) },
                Value::Op(o, _) => o,
                _ => return self.error("PYC2024", "puntero no valido"),
            };
            return Ok(Value::Op(self.binary_into(ir_binary(op), pointer, offset, UCHAR), t));
        }
        if matches!(op, Shl | Shr) {
            let t = promote(ta);
            let lhs = self.operand(a, t)?;
            let rhs = match b {
                Value::Const(v, _) => {
                    if !(0..i128::from(t.bits())).contains(&v) {
                        return self.error("PYC2014", format!("desplazamiento de {v} bits fuera del ancho del tipo ({})", t.bits()));
                    }
                    Operand::Const { value: v, ty: ir_type(UCHAR) }
                }
                _ => self.operand(b, UCHAR)?,
            };
            return Ok(Value::Op(self.binary_into(ir_binary(op), lhs, rhs, t), t));
        }
        let t = common(ta, tb);
        let (lhs, rhs) = (self.operand(a, t)?, self.operand(b, t)?);
        Ok(Value::Op(self.binary_into(ir_binary(op), lhs, rhs, t), t))
    }

    fn compare(&mut self, op: BinaryOp, a: &Expr, b: &Expr) -> Result<Operand> {
        let a = self.expression(a)?;
        let b = self.expression(b)?;
        let (ta, tb) = (self.type_of_value(a)?, self.type_of_value(b)?);
        // dos bytes sin signo (o con signo) se comparan igual en 8 bits que promovidos a int
        let fits = |v: Value, t: CType, as_: CType| match v {
            Value::Const(v, _) => as_.wrap(v) == v,
            _ => t == as_ || (t == CType::Bool && as_ == UCHAR),
        };
        let t = if fits(a, ta, UCHAR) && fits(b, tb, UCHAR) {
            UCHAR
        } else if fits(a, ta, SCHAR) && fits(b, tb, SCHAR) {
            SCHAR
        } else {
            common(ta, tb)
        };
        let (lhs, rhs) = (self.operand(a, t)?, self.operand(b, t)?);
        let dst = self.temp(CType::Bool);
        let op = match op {
            BinaryOp::Eq => CmpOp::Eq,
            BinaryOp::Ne => CmpOp::Ne,
            BinaryOp::Lt => CmpOp::Lt,
            BinaryOp::Le => CmpOp::Le,
            BinaryOp::Gt => CmpOp::Gt,
            _ => CmpOp::Ge,
        };
        self.emit(Inst::Compare { dst, op, lhs, rhs });
        Ok(Operand::Place(dst))
    }

    /// Salta a `then_bb` si `e` es verdadera y a `else_bb` si no, con la evaluacion en cortocircuito de `&&` y `||`.
    fn condition(&mut self, e: &Expr, then_bb: usize, else_bb: usize) -> Result<()> {
        self.line = e.line;
        if let Some(v) = self.evaluate(e)? {
            let truth = self.constant_as(v, CType::Bool) != 0;
            self.go(if truth { then_bb } else { else_bb });
            return Ok(());
        }
        match &e.kind {
            ExprKind::Binary(BinaryOp::LogicalAnd, a, b) => {
                let middle = self.block();
                self.condition(a, middle, else_bb)?;
                self.body.current = middle;
                self.condition(b, then_bb, else_bb)
            }
            ExprKind::Binary(BinaryOp::LogicalOr, a, b) => {
                let middle = self.block();
                self.condition(a, then_bb, middle)?;
                self.body.current = middle;
                self.condition(b, then_bb, else_bb)
            }
            ExprKind::Unary(UnaryKind::Not, a) => self.condition(a, else_bb, then_bb),
            ExprKind::Binary(op, a, b) if op.is_comparison() => {
                let cond = self.compare(*op, a, b)?;
                self.terminate(Terminator::Branch { cond, then_bb, else_bb });
                Ok(())
            }
            _ => {
                let v = self.expression(e)?;
                self.type_of_value(v)?;
                let cond = self.operand(v, CType::Bool)?;
                self.terminate(Terminator::Branch { cond, then_bb, else_bb });
                Ok(())
            }
        }
    }

    /// El tipo de las dos ramas de `?:`.
    fn static_type(&self, e: &Expr) -> CType {
        match &e.kind {
            ExprKind::Int { ty, .. } => *ty,
            ExprKind::Str(_) => CType::Text { signed: false },
            ExprKind::Cast(t, _) => *t,
            ExprKind::Ident(name) => match self.lookup(name) {
                Some(Symbol::Var(_, t)) | Some(Symbol::Const(_, t)) => *t,
                _ => match self.symbols.registers.get(name) {
                    Some(r) if r.size == 2 => UINT,
                    Some(_) => UCHAR,
                    None => INT,
                },
            },
            ExprKind::Index(base, _) => match &base.kind {
                ExprKind::Ident(name) if matches!(self.lookup(name), Some(Symbol::Array { .. } | Symbol::Rom { .. })) => match self.lookup(name) {
                    Some(Symbol::Array { elem, .. }) | Some(Symbol::Rom { elem, .. }) => *elem,
                    _ => INT,
                },
                _ => match self.static_type(base) {
                    CType::Text { signed } => CType::Int { bits: 8, signed },
                    _ => INT,
                },
            },
            ExprKind::Call(name, _) => self.functions.get(name).map_or(INT, |s| s.ret),
            ExprKind::Member(..) => UCHAR,
            ExprKind::Binary(BinaryOp::Add | BinaryOp::Sub, a, b) if matches!(self.static_type(a), CType::Text { .. }) || matches!(self.static_type(b), CType::Text { .. }) => {
                let a = self.static_type(a);
                if matches!(a, CType::Text { .. }) {
                    a
                } else {
                    self.static_type(b)
                }
            }
            ExprKind::Binary(op, a, b) => match op {
                BinaryOp::Shl | BinaryOp::Shr => promote(self.static_type(a)),
                BinaryOp::LogicalAnd | BinaryOp::LogicalOr => INT,
                op if op.is_comparison() => INT,
                _ => common(self.static_type(a), self.static_type(b)),
            },
            ExprKind::Unary(UnaryKind::Not, _) => INT,
            ExprKind::Unary(_, a) => promote(self.static_type(a)),
            ExprKind::Assign { target, .. } => self.static_type(target),
            ExprKind::Step { target, .. } => self.static_type(target),
            ExprKind::Conditional(_, a, b) => common(self.static_type(a), self.static_type(b)),
            ExprKind::Comma(_, b) => self.static_type(b),
            _ => INT,
        }
    }

    fn expression(&mut self, e: &Expr) -> Result<Value> {
        self.line = e.line;
        if let Some(v) = self.evaluate(e)? {
            return Ok(v);
        }
        Ok(match &e.kind {
            ExprKind::Str(_) => return self.unsupported("cadenas fuera del inicializador de un arreglo (son punteros)"),
            ExprKind::Ident(name) if matches!(self.lookup(name), Some(Symbol::Array { .. } | Symbol::Rom { .. })) => return self.unsupported("usar un arreglo sin indice (es un puntero)"),
            ExprKind::Index(base, index) if matches!(self.static_type(base), CType::Text { .. }) => {
                let CType::Text { signed } = self.static_type(base) else { return self.error("PYC2024", "puntero no valido") };
                let pointer = self.pointer_value(base, CType::Text { signed })?;
                let pointer = match pointer {
                    Value::Const(v, _) => Operand::Const { value: v, ty: ir_type(UCHAR) },
                    Value::Op(o, _) => o,
                    _ => return self.error("PYC2024", "puntero no valido"),
                };
                let at = match self.evaluate(index)? {
                    Some(Value::Const(0, _)) => pointer,
                    _ => {
                        let i = self.expression_as(index, UCHAR)?;
                        let i = self.operand(i, UCHAR)?;
                        self.binary_into(BinOp::Add, pointer, i, UCHAR)
                    }
                };
                let rom = self.text_table();
                let dst = self.temp(UCHAR);
                self.emit(Inst::RomGet { dst, rom, index: at });
                self.convert(Value::Op(Operand::Place(dst), UCHAR), CType::Int { bits: 8, signed })?
            }
            ExprKind::Index(base, index) => {
                let rom = match &base.kind {
                    ExprKind::Ident(name) => match self.lookup(name) {
                        Some(Symbol::Rom { index, elem, len }) => Some((*index, *elem, *len)),
                        _ => None,
                    },
                    _ => None,
                };
                match rom {
                    Some((rom, elem, len)) => {
                        if let Some(Value::Const(v, _)) = self.evaluate(index)? {
                            if v < 0 || v >= len as i128 {
                                return self.error("PYC2012", format!("el indice {v} esta fuera de la tabla (0..{})", len - 1));
                            }
                            return Ok(Value::Const(elem.wrap(i128::from(self.module.roms[rom].1[v as usize])), elem));
                        }
                        let index = self.index(index, len)?;
                        let dst = self.temp(UCHAR);
                        self.emit(Inst::RomGet { dst, rom, index });
                        self.convert(Value::Op(Operand::Place(dst), UCHAR), elem)?
                    }
                    None => {
                        let lv = self.lvalue(e)?;
                        self.load(&lv)?
                    }
                }
            }
            ExprKind::Ident(_) | ExprKind::Member(..) => {
                let lv = self.lvalue(e)?;
                self.load(&lv)?
            }
            ExprKind::Unary(op, a) => match op {
                UnaryKind::Not => {
                    let v = self.expression(a)?;
                    let t = self.type_of_value(v)?;
                    let src = self.operand(v, t)?;
                    let dst = self.temp(CType::Bool);
                    self.emit(Inst::Compare { dst, op: CmpOp::Eq, lhs: src, rhs: Operand::Const { value: 0, ty: ir_type(t) } });
                    Value::Op(Operand::Place(dst), CType::Bool)
                }
                UnaryKind::Plus => {
                    let v = self.expression(a)?;
                    let t = promote(self.type_of_value(v)?);
                    self.convert(v, t)?
                }
                UnaryKind::Neg | UnaryKind::Invert => {
                    let v = self.expression(a)?;
                    let t = promote(self.type_of_value(v)?);
                    let src = self.operand(v, t)?;
                    if *op == UnaryKind::Neg && !t.signed() {
                        Value::Op(self.binary_into(BinOp::Sub, Operand::Const { value: 0, ty: ir_type(t) }, src, t), t)
                    } else {
                        let dst = self.temp(t);
                        let op = if *op == UnaryKind::Neg { UnaryOp::Neg } else { UnaryOp::Invert };
                        self.emit(Inst::Unary { dst, op, src });
                        Value::Op(Operand::Place(dst), t)
                    }
                }
            },
            ExprKind::Binary(op, a, b) => match op {
                BinaryOp::LogicalAnd | BinaryOp::LogicalOr => {
                    let result = self.temp(CType::Bool);
                    let (yes, no, end) = (self.block(), self.block(), self.block());
                    self.condition(e, yes, no)?;
                    for (block, value) in [(yes, 1), (no, 0)] {
                        self.body.current = block;
                        self.emit(Inst::Copy { dst: result, src: Operand::Const { value, ty: Type::Bool } });
                        self.go(end);
                    }
                    self.body.current = end;
                    Value::Op(Operand::Place(result), CType::Bool)
                }
                op if op.is_comparison() => Value::Op(self.compare(*op, a, b)?, CType::Bool),
                op => {
                    let x = self.expression(a)?;
                    let y = self.expression(b)?;
                    self.arithmetic(*op, x, y)?
                }
            },
            ExprKind::Assign { op, target, value } => {
                let lv = self.lvalue(target)?;
                match op {
                    None => {
                        let v = self.expression_as(value, lv.ty())?;
                        self.store(&lv, v)?
                    }
                    Some(op) => self.compound(&lv, *op, Some(value))?,
                }
            }
            ExprKind::Step { target, delta, postfix } => {
                let lv = self.lvalue(target)?;
                let op = if *delta > 0 { BinaryOp::Add } else { BinaryOp::Sub };
                if *postfix {
                    // el valor anterior se copia antes de cambiar la variable
                    let ty = lv.ty();
                    let old = self.load(&lv)?;
                    let old = self.operand(old, ty)?;
                    let copy = self.temp(ty);
                    self.emit(Inst::Copy { dst: copy, src: old });
                    let one = Operand::Const { value: 1, ty: ir_type(ty) };
                    if ty == CType::Bool {
                        return self.unsupported("++ y -- sobre un bool");
                    }
                    let one = match ty {
                        CType::Text { .. } => Operand::Const { value: 1, ty: ir_type(UCHAR) },
                        _ => one,
                    };
                    let new = self.binary_into(ir_binary(op), Operand::Place(copy), one, ty);
                    self.store(&lv, Value::Op(new, ty))?;
                    Value::Op(Operand::Place(copy), ty)
                } else {
                    self.compound(&lv, op, None)?
                }
            }
            ExprKind::Conditional(c, a, b) => {
                let (ta, tb) = (self.static_type(a), self.static_type(b));
                let t = if ta == CType::Void || tb == CType::Void { CType::Void } else { common(ta, tb) };
                let result = (t != CType::Void).then(|| self.temp(t));
                let (yes, no, end) = (self.block(), self.block(), self.block());
                self.condition(c, yes, no)?;
                for (block, branch) in [(yes, a), (no, b)] {
                    self.body.current = block;
                    match result {
                        Some(dst) => {
                            let v = self.expression_as(branch, t)?;
                            let src = self.operand(v, t)?;
                            self.emit(Inst::Copy { dst, src });
                        }
                        None => self.discard(branch)?,
                    }
                    self.go(end);
                }
                self.body.current = end;
                match result {
                    Some(p) => Value::Op(Operand::Place(p), t),
                    None => Value::Void,
                }
            }
            ExprKind::Comma(a, b) => {
                self.discard(a)?;
                self.expression(b)?
            }
            ExprKind::Cast(CType::Void, a) => {
                self.discard(a)?;
                Value::Void
            }
            ExprKind::Cast(t, a) => self.expression_as(a, *t)?,
            ExprKind::Call(name, args) => self.call(name, args)?,
            ExprKind::Int { .. } | ExprKind::Float(_) | ExprKind::SizeofType(_) | ExprKind::Sizeof(_) => return self.error("PYC2004", "expresion no valida"),
        })
    }

    /// Una funcion en ensamblador de una instruccion para un intrinseco sin equivalente en la IR.
    fn intrinsic(&mut self, name: &'static str, instruction: &str) -> usize {
        if let Some(&index) = self.intrinsics.get(name) {
            return index;
        }
        let index = self.functions.values().filter(|s| s.defined).count() + self.pending_intrinsics.len();
        self.pending_intrinsics.push(Function {
            name: name.to_string(),
            is_interrupt: false,
            is_init: false,
            num_params: 0,
            ret: Type::Void,
            locals: Vec::new(),
            temps: Vec::new(),
            blocks: vec![Block { insts: Vec::new(), term: Terminator::Return(None) }],
            asm: Some(AsmBlock { text: format!("    {instruction}\n    RETURN\n"), first_line: 1 }),
        });
        self.intrinsics.insert(name, index);
        index
    }

    fn call(&mut self, name: &str, args: &[Expr]) -> Result<Value> {
        let line = self.line;
        if !self.functions.contains_key(name) {
            match (name, args) {
                ("_delay", [cycles]) => {
                    let n = match self.evaluate(cycles)? {
                        Some(v) => self.constant_as(v, ULONG),
                        None => return self.error("PYC2015", "la espera (__delay_ms, __delay_us, _delay) tiene que ser constante; define _XTAL_FREQ"),
                    };
                    if n > 0 {
                        self.emit(Inst::Delay { unit: DelayUnit::Cycles, amount: Operand::Const { value: n, ty: ir_type(ULONG) } });
                    }
                    return Ok(Value::Void);
                }
                ("__nop", []) => {
                    self.emit(Inst::Delay { unit: DelayUnit::Cycles, amount: Operand::Const { value: 1, ty: ir_type(ULONG) } });
                    return Ok(Value::Void);
                }
                ("__clrwdt", []) | ("__sleep", []) => {
                    let func = if name == "__clrwdt" { self.intrinsic("__clrwdt", "CLRWDT") } else { self.intrinsic("__sleep", "SLEEP") };
                    self.emit(Inst::Call { dst: None, func, args: Vec::new() });
                    return Ok(Value::Void);
                }
                _ => {}
            }
            return self.error("PYC2006", format!("la funcion '{name}' no esta declarada (PyxPic todavia no trae la biblioteca de C)"));
        }
        let s = &self.functions[name];
        let (index, ret, params, is_interrupt, defined) = (s.index, s.ret, s.params.clone(), s.is_interrupt, s.defined);
        if !defined {
            return self.error("PYC2006", format!("la funcion '{name}' esta declarada pero no definida"));
        }
        if is_interrupt {
            return self.error("PYC2009", format!("'{name}' es la interrupcion: no se puede llamar"));
        }
        if args.len() != params.len() {
            return self.error("PYC2016", format!("'{name}' espera {} argumentos y recibe {}", params.len(), args.len()));
        }
        // cada argumento a un temporal propio antes de copiarlos: una llamada anidada a la misma funcion no los pisa
        let mut operands = Vec::new();
        for (a, &t) in args.iter().zip(&params) {
            let v = self.expression_as(a, t)?;
            let o = self.operand(v, t)?;
            let held = match o {
                Operand::Place(Place::Global(_)) => {
                    let copy = self.temp(t);
                    self.emit(Inst::Copy { dst: copy, src: o });
                    Operand::Place(copy)
                }
                o => o,
            };
            operands.push(held);
        }
        self.line = line;
        let dst = (ret != CType::Void).then(|| self.temp(ret));
        self.emit(Inst::Call { dst, func: index, args: operands });
        Ok(match dst {
            Some(p) => Value::Op(Operand::Place(p), ret),
            None => Value::Void,
        })
    }

    // ---- sentencias ---------------------------------------------------------------------------------

    fn scoped(&mut self, f: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        self.body.scopes.push(BTreeMap::new());
        let r = f(self);
        self.body.scopes.pop();
        r
    }

    fn local(&mut self, v: &VarDecl) -> Result<()> {
        self.line = v.line;
        if v.is_extern {
            return self.unsupported("extern dentro de una funcion");
        }
        let symbol = if v.is_static || (v.is_const && (v.array.is_some() || v.init.is_some())) {
            // `static` y las constantes viven fuera de la funcion; una `const` con valor no constante se trata como variable
            let constant = match &v.init {
                Some(Initializer::Expr(e)) if v.array.is_none() => self.evaluate(e)?.is_some(),
                _ => true,
            };
            if constant || v.is_static {
                let name = format!("{}.{}", self.body.name, v.name);
                self.static_symbol(v, name)?
            } else {
                return self.local_variable(v);
            }
        } else {
            return self.local_variable(v);
        };
        self.declare(&v.name, symbol)
    }

    fn declare(&mut self, name: &str, symbol: Symbol) -> Result<()> {
        match self.body.scopes.last_mut() {
            Some(s) if !s.contains_key(name) => {
                s.insert(name.to_string(), symbol);
                Ok(())
            }
            _ => self.error("PYC2003", format!("'{name}' ya esta declarado en este bloque")),
        }
    }

    fn local_variable(&mut self, v: &VarDecl) -> Result<()> {
        if let Some(size) = &v.array {
            // sin recursion, un arreglo local puede vivir en una posicion fija; sus valores se ponen en cada entrada
            let plain = VarDecl { init: None, ..v.clone() };
            let sized = match (size, &v.init) {
                (None, Some(Initializer::List(l))) => Some(Box::new(Expr { kind: ExprKind::Int { value: l.len() as i128, ty: INT }, line: v.line })),
                (None, Some(Initializer::Expr(Expr { kind: ExprKind::Str(s), .. }))) => Some(Box::new(Expr { kind: ExprKind::Int { value: s.len() as i128 + 1, ty: INT }, line: v.line })),
                (size, _) => size.clone(),
            };
            let name = format!("{}.{}.{}", self.body.name, v.name, self.module.arrays.len());
            let symbol = self.array(&plain, name, sized.as_deref())?;
            let Symbol::Array { index: array, len, .. } = symbol else { return self.error("PYC2002", "arreglo local no valido") };
            self.declare(&v.name, symbol)?;
            let values: Vec<Expr> = match &v.init {
                None => return Ok(()),
                Some(Initializer::List(l)) => l.clone(),
                Some(Initializer::Expr(Expr { kind: ExprKind::Str(s), line })) => s.iter().map(|&b| Expr { kind: ExprKind::Int { value: i128::from(b), ty: INT }, line: *line }).collect(),
                Some(Initializer::Expr(_)) => return self.error("PYC2002", format!("'{}' necesita una lista {{...}} o una cadena", v.name)),
            };
            if values.len() > len {
                return self.error("PYC2008", format!("'{}' tiene mas valores que elementos", v.name));
            }
            for k in 0..len {
                let value = match values.get(k) {
                    Some(e) => self.expression_as(e, UCHAR)?,
                    None => Value::Const(0, UCHAR),
                };
                let value = self.operand(value, UCHAR)?;
                self.emit(Inst::ArrSet { arr: array, index: Operand::Const { value: k as i128, ty: ir_type(UCHAR) }, value });
            }
            return Ok(());
        }
        if v.ty == CType::Void {
            return self.error("PYC2002", format!("'{}' no puede ser void", v.name));
        }
        self.body.locals.push(Local { name: v.name.clone(), ty: ir_type(v.ty), is_param: false });
        let place = Place::Local((self.body.locals.len() - 1) as u32);
        self.declare(&v.name, Symbol::Var(place, v.ty))?;
        match &v.init {
            None => Ok(()),
            Some(Initializer::Expr(e)) => {
                let value = self.expression_as(e, v.ty)?;
                self.store(&LValue::Var(place, v.ty), value).map(|_| ())
            }
            Some(Initializer::List(_)) => self.error("PYC2002", format!("'{}' no es un arreglo", v.name)),
        }
    }

    fn loop_body(&mut self, body: &Stmt, break_to: usize, continue_to: usize) -> Result<()> {
        self.body.loops.push((break_to, Some(continue_to)));
        let r = self.scoped(|l| l.statement(body));
        self.body.loops.pop();
        r
    }

    /// La marca de una linea, si se compila para depurar.
    fn mark(&mut self, line: u32) {
        if self.debug {
            self.emit(Inst::Line { file: 0, line });
        }
    }

    fn statement(&mut self, s: &Stmt) -> Result<()> {
        self.line = s.line;
        // un bloque y una etiqueta de `case` no son lineas donde parar por si mismos
        if !matches!(s.kind, StmtKind::Block(_) | StmtKind::Case(..) | StmtKind::Default(_) | StmtKind::Empty) && self.body.blocks[self.body.current].1.is_none() {
            self.mark(s.line);
        }
        match &s.kind {
            StmtKind::Empty => {}
            StmtKind::Expr(e) => self.discard(e)?,
            StmtKind::Decl(vars) => {
                for v in vars {
                    self.local(v)?;
                }
            }
            StmtKind::Block(items) => self.scoped(|l| items.iter().try_for_each(|s| l.statement(s)))?,
            StmtKind::If(cond, then, other) => {
                let (yes, no, end) = (self.block(), self.block(), self.block());
                self.condition(cond, yes, no)?;
                self.body.current = yes;
                self.scoped(|l| l.statement(then))?;
                self.go(end);
                self.body.current = no;
                if let Some(other) = other {
                    self.scoped(|l| l.statement(other))?;
                }
                self.go(end);
                self.body.current = end;
            }
            StmtKind::While(cond, body) => {
                let (test, inside, end) = (self.block(), self.block(), self.block());
                self.go(test);
                self.body.current = test;
                self.mark(cond.line);
                self.condition(cond, inside, end)?;
                self.body.current = inside;
                self.loop_body(body, end, test)?;
                self.go(test);
                self.body.current = end;
            }
            StmtKind::DoWhile(body, cond) => {
                let (inside, test, end) = (self.block(), self.block(), self.block());
                self.go(inside);
                self.body.current = inside;
                self.loop_body(body, end, test)?;
                self.go(test);
                self.body.current = test;
                self.mark(cond.line);
                self.condition(cond, inside, end)?;
                self.body.current = end;
            }
            StmtKind::For { init, cond, step, body } => self.scoped(|l| {
                if let Some(init) = init {
                    l.statement(init)?;
                }
                let (test, inside, next, end) = (l.block(), l.block(), l.block(), l.block());
                l.go(test);
                l.body.current = test;
                match cond {
                    Some(c) => {
                        l.mark(c.line);
                        l.condition(c, inside, end)?
                    }
                    None => l.go(inside),
                }
                l.body.current = inside;
                l.loop_body(body, end, next)?;
                l.go(next);
                l.body.current = next;
                if let Some(step) = step {
                    l.mark(step.line);
                    l.discard(step)?;
                }
                l.go(test);
                l.body.current = end;
                Ok(())
            })?,
            StmtKind::Switch(value, body) => self.switch(value, body)?,
            StmtKind::Case(_, inner) | StmtKind::Default(inner) => {
                let Some(target) = self.body.cases.last_mut().and_then(|c| c.pop_front()) else {
                    return self.error("PYC2017", "case o default fuera de un switch");
                };
                self.go(target); // caida desde el caso anterior
                self.body.current = target;
                self.statement(inner)?;
            }
            StmtKind::Break => {
                let Some(&(to, _)) = self.body.loops.last() else { return self.error("PYC2017", "break fuera de un bucle o switch") };
                self.go(to);
                self.dead();
            }
            StmtKind::Continue => {
                let Some(to) = self.body.loops.iter().rev().find_map(|l| l.1) else { return self.error("PYC2017", "continue fuera de un bucle") };
                self.go(to);
                self.dead();
            }
            StmtKind::Return(value) => {
                let ret = self.body.ret;
                let operand = match value {
                    Some(e) if ret == CType::Void => {
                        self.discard(e)?;
                        return self.error("PYC2010", "return con valor en una funcion void");
                    }
                    Some(e) => {
                        let v = self.expression_as(e, ret)?;
                        Some(self.operand(v, ret)?)
                    }
                    None if ret == CType::Void => None,
                    None => return self.error("PYC2010", "return sin valor en una funcion que devuelve uno"),
                };
                self.terminate(Terminator::Return(operand));
                self.dead();
            }
        }
        Ok(())
    }

    fn switch(&mut self, value: &Expr, body: &Stmt) -> Result<()> {
        let mut labels = Vec::new();
        collect_cases(body, &mut labels);
        let v = self.expression(value)?;
        let natural = self.type_of_value(v)?;
        let mut constants = Vec::new();
        for label in &labels {
            constants.push(match label {
                Some(e) => {
                    self.line = e.line;
                    Some(self.constant_int(e, "el valor de un case")?)
                }
                None => None,
            });
        }
        let byte = matches!(natural, CType::Int { bits: 8, signed: false }) && constants.iter().flatten().all(|&c| (0..=255).contains(&c));
        let t = if byte { UCHAR } else { promote(natural) };
        // el valor se guarda: una interrupcion no puede cambiarlo entre una comparacion y la siguiente
        let src = self.operand(v, t)?;
        let held = self.temp(t);
        self.emit(Inst::Copy { dst: held, src });
        let end = self.block();
        let blocks: Vec<usize> = labels.iter().map(|_| self.block()).collect();
        let mut seen = BTreeSet::new();
        let mut default = end;
        for (c, &target) in constants.iter().zip(&blocks) {
            match c {
                Some(c) => {
                    let value = t.wrap(*c);
                    if !seen.insert(value) {
                        return self.error("PYC2017", format!("case {value} repetido"));
                    }
                    let dst = self.temp(CType::Bool);
                    self.emit(Inst::Compare { dst, op: CmpOp::Eq, lhs: Operand::Place(held), rhs: Operand::Const { value, ty: ir_type(t) } });
                    let next = self.block();
                    self.terminate(Terminator::Branch { cond: Operand::Place(dst), then_bb: target, else_bb: next });
                    self.body.current = next;
                }
                None => {
                    if default != end {
                        return self.error("PYC2017", "dos default en el mismo switch");
                    }
                    default = target;
                }
            }
        }
        self.go(default);
        self.dead();
        self.body.cases.push(blocks.into_iter().collect());
        self.body.loops.push((end, None));
        let r = self.scoped(|l| l.statement(body));
        self.body.loops.pop();
        self.body.cases.pop();
        r?;
        self.go(end);
        self.body.current = end;
        Ok(())
    }

    // ---- el programa entero -------------------------------------------------------------------------

    /// `main`, una sola interrupcion, sin recursion, sin funciones compartidas con la interrupcion y la pila de 8 niveles.
    fn check_program(&mut self) -> Result<()> {
        let m = &self.module;
        self.line = 0;
        let Some(main) = m.functions.iter().position(|f| f.name == "main") else { return self.error("PYC2018", "falta la funcion main") };
        let isrs: Vec<usize> = (0..m.functions.len()).filter(|&i| m.functions[i].is_interrupt).collect();
        if isrs.len() > 1 {
            return self.error("PYC2009", "un PIC16 tiene un solo vector de interrupcion: solo puede haber una funcion __interrupt()");
        }
        let line_of = |name: &str| self.functions.get(name).map_or(0, |s| s.line);
        let fail = |line: u32, code: &'static str, message: String| Diagnostic { file: self.file.to_string(), line, code, message, warning: false };
        let mut depth = vec![None::<usize>; m.functions.len()];
        let mut reached = Vec::new();
        for &root in std::iter::once(&main).chain(&isrs) {
            let mut set = BTreeSet::new();
            call_depth(m, root, &mut Vec::new(), &mut depth, &mut set).map_err(|name| fail(line_of(&name), "PYC2019", format!("'{name}' es recursiva: estos PIC no tienen pila de datos")))?;
            reached.push(set);
        }
        if let [a, b] = reached.as_slice() {
            if let Some(&shared) = a.intersection(b).find(|&&i| m.functions[i].asm.is_none()) {
                let name = &m.functions[shared].name;
                return Err(fail(line_of(name), "PYC2020", format!("'{name}' se llama desde main y desde la interrupcion: sus variables no son reentrantes; escribe una copia para cada uno")));
            }
        }
        let total = 1 + depth[main].unwrap_or(0) + isrs.first().map_or(0, |&i| 1 + depth[i].unwrap_or(0));
        if total > STACK_LEVELS {
            return Err(fail(line_of("main"), "PYC2021", format!("el programa anida {total} niveles de llamadas y la pila del PIC tiene {STACK_LEVELS}")));
        }
        Ok(())
    }
}

/// La expresion calcula con decimales (una conversion a entero corta ahi).
fn has_float(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Float(_) => true,
        ExprKind::Unary(_, a) => has_float(a),
        ExprKind::Binary(_, a, b) | ExprKind::Comma(a, b) => has_float(a) || has_float(b),
        ExprKind::Conditional(_, a, b) => has_float(a) || has_float(b),
        _ => false,
    }
}

fn ir_binary(op: BinaryOp) -> BinOp {
    match op {
        BinaryOp::Add => BinOp::Add,
        BinaryOp::Sub => BinOp::Sub,
        BinaryOp::Mul => BinOp::Mul,
        BinaryOp::Div => BinOp::Div,
        BinaryOp::Mod => BinOp::Mod,
        BinaryOp::Shl => BinOp::Shl,
        BinaryOp::Shr => BinOp::Shr,
        BinaryOp::And => BinOp::BitAnd,
        BinaryOp::Or => BinOp::BitOr,
        _ => BinOp::BitXor,
    }
}

/// Los `case`/`default` de un `switch` (sin los de otro `switch` anidado), en el orden en que aparecen.
fn collect_cases<'a>(s: &'a Stmt, out: &mut Vec<Option<&'a Expr>>) {
    match &s.kind {
        StmtKind::Case(value, inner) => {
            out.push(Some(value));
            collect_cases(inner, out);
        }
        StmtKind::Default(inner) => {
            out.push(None);
            collect_cases(inner, out);
        }
        StmtKind::Block(items) => items.iter().for_each(|s| collect_cases(s, out)),
        StmtKind::If(_, a, b) => {
            collect_cases(a, out);
            if let Some(b) = b {
                collect_cases(b, out);
            }
        }
        StmtKind::While(_, b) | StmtKind::DoWhile(b, _) | StmtKind::For { body: b, .. } => collect_cases(b, out),
        _ => {}
    }
}

/// Niveles de pila que usa `f` por debajo de si misma. El error es el nombre de una funcion recursiva.
fn call_depth(m: &Module, f: usize, path: &mut Vec<usize>, memo: &mut [Option<usize>], reached: &mut BTreeSet<usize>) -> std::result::Result<usize, String> {
    if path.contains(&f) {
        return Err(m.functions[f].name.clone());
    }
    reached.insert(f);
    path.push(f);
    let mut depth = 0;
    let function = &m.functions[f];
    for inst in function.blocks.iter().flat_map(|b| &b.insts) {
        let used = match inst {
            Inst::Call { func, .. } => 1 + call_depth(m, *func, path, memo, reached)?,
            Inst::RomGet { index: Operand::Place(_), .. } => 1,
            Inst::Binary { dst, op, lhs, rhs } => {
                let konst = |o: &Operand| if let Operand::Const { value, .. } = o { Some(*value) } else { None };
                match pyxpic_frontend::routine_for(*op, m.place_ty(function, *dst), konst(lhs), konst(rhs)) {
                    Some(pyxpic_frontend::RtKind::SDiv) => 2,
                    Some(_) => 1,
                    None => 0,
                }
            }
            _ => 0,
        };
        depth = depth.max(used);
    }
    path.pop();
    memo[f] = Some(depth);
    Ok(depth)
}
