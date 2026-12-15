//! Del arbol de C a la IR de PyxPic, con las reglas de C: promocion a `int`, conversiones aritmeticas usuales y aritmetica modular.
//! Cuando el resultado se va a truncar y la operacion lo permite (`+ - * & | ^ ~ <<`) se calcula en el ancho de destino: mismo valor, menos codigo.

use std::collections::{BTreeMap, BTreeSet};

use pyxpic_ir::ir::AsmBlock;
use pyxpic_ir::ir::{AddrTarget, BinOp, Block, CmpOp, DelayUnit, Function, Global, InitFunc, Inst, Local, Module, Operand, Place, RegCall, RegOp, Terminator, Type, UnaryOp};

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
        CType::Bool | CType::Bit => Type::Bool,
        CType::Int { bits, signed } => Type::Int { bits, signed },
        CType::Text { .. } => Type::Int { bits: 8, signed: false },
        CType::Ptr { .. } | CType::PtrPtr { .. } | CType::StructPtr { .. } => Type::Int { bits: 16, signed: false },
        // un struct nunca llega a la IR como valor: se guarda como un arreglo de bytes
        CType::Struct { .. } | CType::FnPtr { .. } => Type::Int { bits: 8, signed: false },
        CType::Float => Type::Int { bits: 32, signed: false },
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
    // con un float, todo se calcula en float
    if a == CType::Float || b == CType::Float {
        return CType::Float;
    }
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
    /// Un `struct` o `union` (o un arreglo de ellos): vive en un arreglo de bytes de la IR.
    Struct {
        array: usize,
        id: u16,
        count: Option<usize>,
    },
    /// Una variable `__eeprom` (o un arreglo de ellas): su posicion en la EEPROM.
    Eeprom {
        base: u16,
        elem: CType,
        len: Option<usize>,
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
    Register {
        name: String,
        address: u16,
        ty: CType,
    },
    Field {
        name: String,
        address: u16,
        bit: u8,
        width: u8,
    },
    Element {
        array: usize,
        index: Operand,
        elem: CType,
    },
    /// `*p`, `p[i]`: la direccion ya calculada (u16) y el tipo del dato.
    Deref {
        ptr: Operand,
        elem: CType,
    },
    /// Una variable `__eeprom`: la direccion en la EEPROM (u8) y el tipo.
    Eeprom {
        addr: Operand,
        ty: CType,
    },
    /// Un miembro de un `struct` (de un entero o puntero), en un arreglo de bytes o detras de un puntero.
    Mem {
        loc: Loc,
        ty: CType,
    },
    /// Un campo de bits de un `struct`.
    MemBits {
        loc: Loc,
        bit: u8,
        width: u8,
    },
}

/// Donde esta un dato: un byte de un arreglo de la IR (con su indice, que puede ser variable) o una direccion de RAM (u16).
#[derive(Clone, Copy)]
enum Loc {
    Arr { array: usize, index: Operand },
    Ptr(Operand),
}

impl LValue {
    fn ty(&self) -> CType {
        match self {
            LValue::Var(_, t) | LValue::Register { ty: t, .. } | LValue::Element { elem: t, .. } | LValue::Deref { elem: t, .. } | LValue::Mem { ty: t, .. } | LValue::Eeprom { ty: t, .. } => *t,
            LValue::MemBits { .. } => UCHAR,
            // un campo de bits se lee como `unsigned char`
            LValue::Field { .. } => UCHAR,
        }
    }
}

struct Signature {
    index: usize,
    ret: CType,
    params: Vec<CType>,
    /// `f(int n, ...)`: los argumentos de mas van a un area de RAM de la funcion (`__va_f`), que llena quien llama.
    variadic: bool,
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
    /// Etiquetas de `goto`: nombre -> (bloque, definida, linea del primer uso).
    labels: BTreeMap<String, (usize, bool, u32)>,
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
    asm_counter: usize,
    /// Los bytes de argumentos variables mas grandes que pasa una llamada a cada funcion variadica (el tamano de su area `__va_f`) y un contador de nombres.
    va_bytes: BTreeMap<String, u32>,
    va_counter: usize,
    /// Punteros globales con un valor inicial que no es constante (`char *p = buf;`, `int *q = &x;`): empiezan en 0 y una funcion de arranque oculta
    /// (`__init_ptrs`, que corre antes de `main`) les asigna la direccion.
    ptr_inits: Vec<(String, Expr, u32)>,
    /// Funciones que devuelven un `struct` (nombre -> su id): la IR no lo ve; la funcion recibe al final un puntero oculto `__ret` al destino.
    struct_ret: BTreeMap<String, u16>,
    /// Funciones con parametros `struct` por valor: el id del struct de cada parametro (`None` si no lo es). Reciben un puntero y se copian el valor.
    byval: BTreeMap<String, Vec<Option<u16>>>,
    sret_counter: usize,
    /// Siguiente posicion libre de la EEPROM.
    eeprom_next: u16,
    /// Variables `__eeprom` declaradas a nivel de archivo, sin direccion todavia: XC8 las ordena por tamano al enlazar (`finalize_eeprom`).
    eeprom_pending: Vec<Vec<u8>>,
    eeprom_final: bool,
    structs: Vec<StructDef>,
    /// Las firmas de los punteros a funcion (las del fuente y las de las funciones usadas como valor) y la de cada funcion por nombre.
    sigs: Vec<FnSig>,
    fn_sig_of: BTreeMap<String, u16>,
    /// Compilando un objeto para enlazar (`-c`).
    object: bool,
    imports: Vec<pyxpic_ir::object::Symbol>,
    /// Nombres declarados `extern` (sin definicion todavia en este archivo).
    extern_decl: BTreeSet<String>,
    static_names: BTreeSet<String>,
    extern_funcs: BTreeMap<String, usize>,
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
            labels: BTreeMap::new(),
        }
    }
}

/// Baja la unidad de traduccion a un modulo de IR. `symbols` son los registros del dispositivo.
pub fn lower(file: &str, unit: &Unit, symbols: &DeviceSymbols, debug: bool, object: bool) -> Result<(Module, pyxpic_ir::object::Info)> {
    let mut l = Lower {
        file,
        symbols,
        module: Module::default(),
        globals: BTreeMap::new(),
        functions: BTreeMap::new(),
        intrinsics: BTreeMap::new(),
        pending_intrinsics: Vec::new(),
        asm_counter: 0,
        va_bytes: BTreeMap::new(),
        va_counter: 0,
        ptr_inits: Vec::new(),
        struct_ret: BTreeMap::new(),
        byval: BTreeMap::new(),
        sret_counter: 0,
        eeprom_next: 0,
        eeprom_pending: Vec::new(),
        eeprom_final: false,
        structs: unit.structs.clone(),
        sigs: unit.fn_sigs.clone(),
        fn_sig_of: BTreeMap::new(),
        object,
        imports: Vec::new(),
        extern_decl: BTreeSet::new(),
        static_names: BTreeSet::new(),
        extern_funcs: BTreeMap::new(),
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
    // los struct por valor (parametros y retorno) se reducen a punteros: la IR y el backend no los ven
    let defs: Vec<FunctionDef> = unit.items.iter().filter_map(|i| if let Item::Function(f) = i { Some(l.by_value_function(f)) } else { None }).collect();
    // las firmas primero: una funcion puede llamar a otra definida despues
    let mut order = Vec::new();
    for f in &defs {
        l.line = f.line;
        let params: Vec<CType> = f.params.iter().map(|p| p.1).collect();
        if params.contains(&CType::Void) {
            return l.error("PYC2002", format!("parametro void en '{}'", f.name));
        }
        match l.functions.get_mut(&f.name) {
            Some(s) => {
                if s.ret != f.ret || s.params != params || s.variadic != f.variadic {
                    return l.error("PYC2003", format!("'{}' se declara dos veces con tipos distintos", f.name));
                }
                if f.body.is_some() && s.defined {
                    return l.error("PYC2003", format!("la funcion '{}' se define dos veces", f.name));
                }
                s.defined |= f.body.is_some();
                s.is_interrupt |= f.is_interrupt;
            }
            None => {
                l.functions.insert(f.name.clone(), Signature { index: usize::MAX, ret: f.ret, params, variadic: f.variadic, is_interrupt: f.is_interrupt, defined: f.body.is_some(), line: f.line });
            }
        }
        let sig = l.sig_id(f.ret, &f.params.iter().map(|p| p.1).collect::<Vec<_>>());
        l.fn_sig_of.insert(f.name.clone(), sig);
        if f.body.is_some() {
            order.push(f);
            // el area de los argumentos variables: un arreglo de bytes oculto cuyo tamano se fija al final, con la llamada que mas bytes pasa
            if f.variadic && !l.globals.contains_key(&format!("__va_{}", f.name)) {
                l.module.arrays.push((format!("__va_{}", f.name), 1));
                l.module.array_inits.push(Vec::new());
                let index = l.module.arrays.len() - 1;
                l.globals.insert(format!("__va_{}", f.name), Symbol::Array { index, elem: UCHAR, len: 1 });
            }
        }
    }
    for (k, f) in order.iter().enumerate() {
        if let Some(s) = l.functions.get_mut(&f.name) {
            s.index = k;
        }
    }
    let mut eeprom_data = unit.eeprom_data.iter().peekable();
    for item in &unit.items {
        if let Item::Var(v) = item {
            while let Some((line, values)) = eeprom_data.next_if(|(line, _)| *line <= v.line) {
                l.line = *line;
                l.eeprom_data(values)?;
            }
            l.global(v)?;
        }
    }
    for (line, values) in eeprom_data {
        l.line = *line;
        l.eeprom_data(values)?;
    }
    l.finalize_eeprom()?;
    // la funcion de arranque de los punteros globales con valor inicial no constante
    let synth: Option<FunctionDef> = (!l.ptr_inits.is_empty()).then(|| {
        let body = l.ptr_inits.iter().map(|(name, value, line)| {
            let target = Expr { kind: ExprKind::Ident(name.clone()), line: *line };
            Stmt { kind: StmtKind::Expr(Expr { kind: ExprKind::Assign { op: None, target: Box::new(target), value: Box::new(value.clone()) }, line: *line }), line: *line }
        });
        FunctionDef { name: "__init_ptrs".to_string(), ret: CType::Void, line: l.ptr_inits[0].2, params: Vec::new(), variadic: false, is_interrupt: false, is_static: true, body: Some(body.collect()) }
    });
    if let Some(f) = &synth {
        l.static_names.insert(f.name.clone());
        l.functions.insert(f.name.clone(), Signature { index: order.len(), ret: CType::Void, params: Vec::new(), variadic: false, is_interrupt: false, defined: true, line: f.line });
        order.push(f);
    }
    let mut built = Vec::new();
    for f in &order {
        let mut function = l.function(f)?;
        function.is_init = synth.as_ref().is_some_and(|s| std::ptr::eq(s, *f));
        built.push(function);
    }
    l.module.functions = built;
    // el area de cada funcion variadica mide lo que pasa la llamada que mas bytes de argumentos variables lleva
    for (name, bytes) in std::mem::take(&mut l.va_bytes) {
        if let Some(Symbol::Array { index, .. }) = l.globals.get(&format!("__va_{name}")) {
            l.module.arrays[*index].1 = bytes.max(1) as usize;
        }
    }
    let extra = std::mem::take(&mut l.pending_intrinsics);
    l.module.functions.extend(extra);
    if !object {
        // los punteros a funcion se resuelven con el programa completo; despues, el grafo de llamadas ya los ve
        if let Err(message) = pyxpic_ir::indirect::resolve(&mut l.module) {
            return l.error("PYC2025", message);
        }
        pyxpic_ir::duplicate::duplicate_shared(&mut l.module);
        l.check_program()?;
    }
    // los simbolos que otro archivo puede usar: todo lo que no es `static`
    use pyxpic_ir::object::{Info, SymKind, Symbol as ObjSymbol};
    let mut exports = Vec::new();
    for (name, symbol) in &l.globals {
        if l.static_names.contains(name) || l.extern_decl.contains(name) {
            continue;
        }
        match symbol {
            Symbol::Var(Place::Global(i), _) => exports.push(ObjSymbol { name: name.clone(), kind: SymKind::Global, index: *i as usize }),
            Symbol::Array { index, .. } => exports.push(ObjSymbol { name: name.clone(), kind: SymKind::Array, index: *index }),
            Symbol::Struct { array, .. } => exports.push(ObjSymbol { name: name.clone(), kind: SymKind::Array, index: *array }),
            _ => {}
        }
    }
    for (k, f) in order.iter().enumerate() {
        if !f.is_static && !f.is_interrupt {
            exports.push(ObjSymbol { name: f.name.clone(), kind: SymKind::Function, index: k });
        }
    }
    let info = Info { exports, imports: std::mem::take(&mut l.imports), texts: l.texts };
    Ok((l.module, info))
}

/// Un dato de un inicializador de struct: (byte, tipo, campo de bits).
type Slot = (u32, CType, Option<(u8, u8)>);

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
                Some(Symbol::Const(v, CType::Float)) => Some(Value::Float(f64::from(f32::from_bits(*v as u32)))),
                Some(Symbol::Const(v, t)) => Some(Value::Const(*v, *t)),
                _ => None,
            },
            ExprKind::SizeofType(CType::Bit) => return self.error("PYC2026", "sizeof no se aplica a __bit"),
            ExprKind::SizeofType(t) => Some(Value::Const(i128::from(self.type_size(*t)), UINT)),
            ExprKind::Sizeof(inner) => Some(Value::Const(i128::from(self.size_of(inner)?), UINT)),
            ExprKind::Cast(t, inner) => match self.evaluate(inner)? {
                // un float constante sigue siendo un decimal exacto de 32 bits
                Some(v) if *t == CType::Float => Some(Value::Float(f64::from(f32::from_bits(self.constant_as(v, *t) as u32)))),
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
            // un float en tiempo de ejecucion ya convertido: sus 32 bits
            Value::Const(bits, CType::Float) if t != CType::Float => {
                let f = f32::from_bits(bits as u32);
                if t == CType::Bool {
                    i128::from(f != 0.0)
                } else {
                    t.wrap(f as i128)
                }
            }
            Value::Const(bits, CType::Float) => bits,
            Value::Const(v, _) if t == CType::Float => i128::from((v as f32).to_bits()),
            Value::Float(f) if t == CType::Float => i128::from((f as f32).to_bits()),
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
        if self.static_type(e) == CType::Bit {
            return self.error("PYC2026", "sizeof no se aplica a __bit");
        }
        if let Some(id) = self.struct_id_of(e) {
            return Ok(self.struct_size(id));
        }
        Ok(match &e.kind {
            ExprKind::Ident(name) if matches!(self.lookup(name), Some(Symbol::Struct { .. })) => {
                let Some(Symbol::Struct { id, count, .. }) = self.lookup(name) else { unreachable!() };
                self.struct_size(*id) * count.unwrap_or(1) as u32
            }
            ExprKind::Member(base, field) => match self.struct_id_of(base).and_then(|id| self.find_member(id, field)) {
                Some(m) => self.type_size(m.ty) * m.len.unwrap_or(1),
                None => self.type_size(self.static_type(e)),
            },
            ExprKind::Ident(name) => match self.lookup(name) {
                Some(Symbol::Var(_, t)) | Some(Symbol::Const(_, t)) => t.size(),
                Some(Symbol::Array { elem, len, .. }) | Some(Symbol::Rom { elem, len, .. }) => elem.size() * *len as u32,
                Some(Symbol::Eeprom { elem, len, .. }) => elem.size() * len.unwrap_or(1) as u32,
                Some(Symbol::Struct { .. }) => 0,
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
        if v.is_eeprom {
            return self.eeprom_var(v);
        }
        // las mismas restricciones que XC8 (errores 698 y 732)
        if v.ty == CType::Bit && (v.init.is_some() || v.array.is_some()) {
            return self.error("PYC2026", format!("'{}': un __bit no se inicializa al declararlo ni forma arreglos", v.name));
        }
        if matches!(v.ty, CType::Struct { .. }) {
            return self.struct_var(v, name, false);
        }
        if v.ty == CType::Void {
            return self.error("PYC2002", format!("'{}' no puede ser void", v.name));
        }
        if let Some(size) = &v.array {
            return self.array(v, name, size.as_deref());
        }
        if let (CType::FnPtr { .. }, Some(Initializer::Expr(e))) = (v.ty, &v.init) {
            if let Some(n) = self.func_name_of(e) {
                let func = self.func_index(&n)?;
                let place = self.new_global(name, v.ty, 0);
                let Place::Global(g) = place else { unreachable!() };
                self.module.init_funcs.push(InitFunc { target: AddrTarget::Global(g), offset: 0, func });
                return Ok(Symbol::Var(place, v.ty));
            }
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
                // un puntero global con la direccion de otra variable o de un arreglo: lo asigna la funcion de arranque
                None if v.ty.is_ptr() && name == v.name && !v.is_const => {
                    self.ptr_inits.push((v.name.clone(), e.clone(), v.line));
                    0
                }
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
        let width = v.ty.size().max(1) as usize;
        if v.is_const && width > 1 {
            return self.unsupported("tablas const de elementos de mas de un byte (quita el const)");
        }
        let mut relocs: Vec<(usize, usize)> = Vec::new();
        let values: Option<Vec<u8>> = match &v.init {
            None => None,
            Some(Initializer::List(list)) => {
                let mut out = Vec::new();
                for e in list {
                    if let Some(n) = self.func_name_of(e) {
                        relocs.push((out.len(), self.func_index(&n)?));
                        out.resize(out.len() + width, 0);
                        continue;
                    }
                    match self.evaluate(e)? {
                        // el elemento en pequeno endian: el byte bajo primero, como el resto de la RAM
                        Some(x) => {
                            let bits = self.constant_as(x, v.ty);
                            out.extend((0..width).map(|k| (bits >> (8 * k)) as u8));
                        }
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
                if (values.len() / width) as i128 > n + i128::from(is_string) {
                    return self.error("PYC2008", format!("'{}' tiene mas valores que elementos", v.name));
                }
                n
            }
            (Some(n), None) => n,
            (None, Some(values)) => (values.len() / width) as i128,
            (None, None) => return self.error("PYC2008", format!("'{}' no tiene tamaño", v.name)),
        };
        // el arreglo entero cabe en 255 bytes (el indice del backend es de un byte)
        let max = if v.is_const { 256 } else { 255 } / width as i128;
        if !(1..=max).contains(&len) {
            return self.error("PYC2008", format!("'{}': un arreglo de {width} byte(s) por elemento tiene de 1 a {max} elementos", v.name));
        }
        let len = len as usize;
        let mut values = values;
        if let Some(values) = &mut values {
            values.resize(len * width, 0);
        }
        if v.is_const && !relocs.is_empty() {
            return self.unsupported("tablas const de punteros a funcion (quita el const)");
        }
        if v.is_const {
            self.module.roms.push((name, values.unwrap_or_else(|| vec![0; len])));
            Ok(Symbol::Rom { index: self.module.roms.len() - 1, elem: v.ty, len })
        } else {
            self.module.arrays.push((name, len * width));
            self.module.array_inits.push(values.unwrap_or_default());
            let index = self.module.arrays.len() - 1;
            for (offset, func) in relocs {
                self.module.init_funcs.push(InitFunc { target: AddrTarget::Array(index), offset, func });
            }
            Ok(Symbol::Array { index, elem: v.ty, len })
        }
    }

    fn global(&mut self, v: &VarDecl) -> Result<()> {
        self.line = v.line;
        if v.is_extern && v.init.is_none() {
            if !self.object {
                return self.unsupported("variables extern definidas en otro archivo (compila los archivos juntos: pyxpic build a.c b.c)");
            }
            if self.globals.contains_key(&v.name) {
                return Ok(()); // ya definida o declarada antes
            }
            let symbol = self.extern_symbol(v)?;
            self.extern_decl.insert(v.name.clone());
            self.globals.insert(v.name.clone(), symbol);
            return Ok(());
        }
        if (self.globals.contains_key(&v.name) && !self.extern_decl.contains(&v.name)) || self.functions.contains_key(&v.name) {
            return self.error("PYC2003", format!("'{}' ya esta declarado", v.name));
        }
        let symbol = self.static_symbol(v, v.name.clone())?;
        self.mark_persistent(v, &symbol);
        self.apply_absolute(v, &symbol)?;
        self.extern_decl.remove(&v.name);
        if v.is_static {
            self.static_names.insert(v.name.clone());
        }
        self.globals.insert(v.name.clone(), symbol);
        Ok(())
    }

    // ---- biblioteca estandar ---------------------------------------------------------------------------

    /// Donde esta la cadena que da `e`: `r` en la memoria de programa (un literal, `const char *`) o `m` en RAM (`char *`, un arreglo).
    fn str_space(&self, e: &Expr) -> Option<char> {
        match self.static_type(e) {
            CType::Text { .. } => Some('r'),
            CType::Ptr { .. } => Some('m'),
            _ => None,
        }
    }

    /// `strlen`, `strcmp`, `printf`... Las funciones de cadenas existen en dos variantes (RAM y memoria de programa) y el compilador elige la que
    /// toca; `printf` y `sprintf` se expanden en llamadas a las piezas de la biblioteca (no hay `...`). `None` si `name` no es de la biblioteca.
    fn library_call(&mut self, name: &str, args: &[Expr]) -> Result<Option<Value>> {
        let line = self.line;
        let call = |n: &str, a: Vec<Expr>| Expr { kind: ExprKind::Call(n.to_string(), a), line };
        let int = |v: i128| Expr { kind: ExprKind::Int { value: v, ty: INT }, line };
        let alias = match (name, args.len()) {
            ("strlen" | "atoi" | "atol" | "puts", 1) => self.str_space(&args[0]).map(|a| format!("__{name}_{a}")),
            ("strcpy" | "strcat" | "stpcpy" | "strspn" | "strcspn" | "strpbrk", 2) | ("strncpy" | "strncat" | "strlcpy" | "strlcat", 3) => {
                (self.str_space(&args[0]) == Some('m')).then(|| self.str_space(&args[1])).flatten().map(|b| format!("__{name}_{b}"))
            }
            ("strnlen", 2) => self.str_space(&args[0]).map(|a| format!("__strnlen_{a}")),
            ("strtol" | "strtoul", 3) | ("strtod", 2) | ("atof", 1) => self.str_space(&args[0]).map(|a| format!("__{name}_{a}")),
            // strtok(NULL, ...) sigue con la cadena anterior: solo el conjunto de separadores dice la variante
            ("strtok", 2) => self.str_space(&args[1]).map(|b| format!("__strtok_{b}")),
            ("strcmp", 2) | ("strncmp", 3) => match (self.str_space(&args[0]), self.str_space(&args[1])) {
                (Some(a), Some(b)) => Some(format!("__{name}_{a}{b}")),
                _ => None,
            },
            ("strchr", 2) => (self.str_space(&args[0]) == Some('m')).then(|| "__strchr_m".to_string()),
            ("memcpy", 3) if self.str_space(&args[1]) == Some('r') => Some("__memcpy_r".to_string()),
            ("memcmp", 3) if self.str_space(&args[0]) == Some('m') && self.str_space(&args[1]) == Some('r') => Some("__memcmp_mr".to_string()),
            _ => None,
        };
        if let Some(a) = alias {
            if !self.functions.contains_key(&a) {
                return self.error("PYC2006", format!("'{name}' necesita su encabezado (#include <string.h>, <stdlib.h> o <stdio.h>)"));
            }
            return Ok(Some(self.call(&a, args)?));
        }
        match name {
            "putchar" if self.functions.contains_key("putch") => Ok(Some(self.call("putch", args)?)),
            "printf" | "sprintf" => {
                if !self.functions.contains_key("__obegin") {
                    return self.error("PYC2006", format!("'{name}' necesita #include <stdio.h>"));
                }
                let at = usize::from(name == "sprintf");
                if args.len() <= at {
                    return self.error("PYC2016", format!("'{name}' necesita un formato"));
                }
                let ExprKind::Str(fmt) = &args[at].kind else { return self.error("PYC2024", format!("el formato de '{name}' tiene que ser una cadena literal (no hay `...` en estos PIC)")) };
                let fmt = fmt.clone();
                let begin = if at == 1 { args[0].clone() } else { int(0) };
                self.expression(&call("__obegin", vec![begin]))?;
                let mut lit: Vec<u8> = Vec::new();
                let mut next = at + 1;
                let mut i = 0;
                while i < fmt.len() {
                    if fmt[i] != b'%' {
                        lit.push(fmt[i]);
                        i += 1;
                        continue;
                    }
                    i += 1;
                    if fmt.get(i) == Some(&b'%') {
                        lit.push(b'%');
                        i += 1;
                        continue;
                    }
                    self.flush_text(&mut lit, line)?;
                    let (mut flags, mut width, mut long) = (0i128, 0i128, false);
                    while let Some(&c) = fmt.get(i) {
                        match c {
                            b'-' => flags |= 8,
                            b'0' => flags |= 4,
                            _ => break,
                        }
                        i += 1;
                    }
                    while let Some(&c) = fmt.get(i).filter(|c| c.is_ascii_digit()) {
                        width = width * 10 + i128::from(c - b'0');
                        i += 1;
                    }
                    let mut precision = None;
                    if fmt.get(i) == Some(&b'.') {
                        i += 1;
                        let mut p = 0i128;
                        while let Some(&c) = fmt.get(i).filter(|c| c.is_ascii_digit()) {
                            p = p * 10 + i128::from(c - b'0');
                            i += 1;
                        }
                        precision = Some(p);
                    }
                    if fmt.get(i) == Some(&b'l') {
                        long = true;
                        i += 1;
                    }
                    let Some(&conv) = fmt.get(i) else { return self.error("PYC2024", format!("el formato de '{name}' termina en un '%'")) };
                    i += 1;
                    let Some(arg) = args.get(next) else { return self.error("PYC2016", format!("'{name}': faltan argumentos para el formato")) };
                    next += 1;
                    // lo que la biblioteca no aplica es un error, nunca se descarta en silencio
                    if precision.is_some() && matches!(conv, b'd' | b'i' | b'u' | b'x' | b'X' | b'c' | b's') {
                        return self.unsupported("la precision (.N) en printf fuera de %f, %e y %g");
                    }
                    if (width != 0 || flags != 0) && matches!(conv, b'c' | b's' | b'f' | b'e' | b'E' | b'g' | b'G') {
                        return self.unsupported("el ancho y las banderas de printf en %c, %s, %f, %e y %g");
                    }
                    let cast = |t: CType| Expr { kind: ExprKind::Cast(t, Box::new(arg.clone())), line };
                    match conv {
                        b'd' | b'i' => {
                            let a = cast(if long { LONG } else { INT });
                            self.expression(&call("__pr_num", vec![a, int(flags | 1), int(width)]))?;
                        }
                        b'u' | b'x' | b'X' => {
                            let a = cast(if long { ULONG } else { UINT });
                            let f = flags | if conv == b'u' { 0 } else { 16 } | if conv == b'X' { 2 } else { 0 };
                            self.expression(&call("__pr_num", vec![a, int(f), int(width)]))?;
                        }
                        b'c' => {
                            self.expression(&call("__out", vec![arg.clone()]))?;
                        }
                        b's' => {
                            let f = match self.str_space(arg) {
                                Some('r') => "__pr_str_r",
                                Some(_) => "__pr_str_m",
                                None => return self.error("PYC2024", format!("'{name}': %s espera una cadena (char * o const char *)")),
                            };
                            self.expression(&call(f, vec![arg.clone()]))?;
                        }
                        b'f' => {
                            let a = cast(CType::Float);
                            self.expression(&call("__pr_float", vec![a, int(precision.unwrap_or(6))]))?;
                        }
                        b'e' | b'E' | b'g' | b'G' => {
                            let a = cast(CType::Float);
                            let f = if matches!(conv, b'e' | b'E') { "__pr_float_e" } else { "__pr_float_g" };
                            self.expression(&call(f, vec![a, int(precision.unwrap_or(6)), int(i128::from(conv.is_ascii_uppercase()))]))?;
                        }
                        other => return self.error("PYC2024", format!("'{name}': el formato %{} no se admite (admite %d %i %u %x %X %c %s %f %e %g %%)", other as char)),
                    }
                }
                self.flush_text(&mut lit, line)?;
                if next < args.len() {
                    return self.error("PYC2016", format!("'{name}': sobran argumentos para el formato"));
                }
                Ok(Some(self.expression(&call("__oend", Vec::new()))?))
            }
            _ => Ok(None),
        }
    }

    /// Saca el texto acumulado de un `printf`: un caracter con `__out`, varios con `__pr_str_r`.
    fn flush_text(&mut self, lit: &mut Vec<u8>, line: u32) -> Result<()> {
        let call = |n: &str, a: Vec<Expr>| Expr { kind: ExprKind::Call(n.to_string(), a), line };
        match lit.len() {
            0 => {}
            1 => {
                self.expression(&call("__out", vec![Expr { kind: ExprKind::Int { value: i128::from(lit[0]), ty: INT }, line }]))?;
            }
            _ => {
                self.expression(&call("__pr_str_r", vec![Expr { kind: ExprKind::Str(lit.clone()), line }]))?;
            }
        }
        lit.clear();
        Ok(())
    }

    // ---- punteros a funcion --------------------------------------------------------------------------

    /// La firma de un puntero a funcion, sin repetir.
    fn sig_id(&mut self, ret: CType, params: &[CType]) -> u16 {
        let sig = FnSig { ret, params: params.to_vec() };
        match self.sigs.iter().position(|s| *s == sig) {
            Some(i) => i as u16,
            None => {
                self.sigs.push(sig);
                (self.sigs.len() - 1) as u16
            }
        }
    }

    /// `name` es una funcion (y no una variable que la oculta).
    fn is_fn_name(&self, name: &str) -> bool {
        self.lookup(name).is_none() && self.fn_sig_of.contains_key(name)
    }

    /// `f` o `&f`, con `f` una funcion: su nombre.
    fn func_name_of(&self, e: &Expr) -> Option<String> {
        match &e.kind {
            ExprKind::Ident(n) if self.is_fn_name(n) => Some(n.clone()),
            ExprKind::Unary(UnaryKind::AddrOf, a) => self.func_name_of(a),
            _ => None,
        }
    }

    /// La posicion en la IR de la funcion que se toma como valor (un marcador si la define otro archivo).
    fn func_index(&mut self, name: &str) -> Result<usize> {
        let s = &self.functions[name];
        let (defined, index, ret, params, interrupt) = (s.defined, s.index, s.ret, s.params.clone(), s.is_interrupt);
        if interrupt {
            return self.error("PYC2009", format!("'{name}' es la interrupcion: no se puede tomar su direccion"));
        }
        if defined {
            Ok(index)
        } else if self.object {
            Ok(self.extern_function(name, ret, &params))
        } else {
            self.error("PYC2006", format!("la funcion '{name}' esta declarada pero no definida"))
        }
    }

    fn func_addr(&mut self, name: &str) -> Result<Value> {
        let func = self.func_index(name)?;
        let ty = CType::FnPtr { sig: self.fn_sig_of[name] };
        let dst = self.temp(ty);
        self.emit(Inst::FuncAddr { dst, func });
        Ok(Value::Op(Operand::Place(dst), ty))
    }

    /// Una llamada por un puntero a funcion de firma `sig`.
    fn call_indirect(&mut self, ptr: Operand, sig: u16, args: &[Expr]) -> Result<Value> {
        let line = self.line;
        let FnSig { ret, params } = self.sigs[sig as usize].clone();
        if args.len() != params.len() {
            return self.error("PYC2016", format!("el puntero a funcion espera {} argumentos y recibe {}", params.len(), args.len()));
        }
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
        self.emit(Inst::CallIndirect { dst, ptr, args: operands, ret: ir_type(ret), params: params.iter().map(|t| ir_type(*t)).collect() });
        Ok(match dst {
            Some(p) => Value::Op(Operand::Place(p), ret),
            None => Value::Void,
        })
    }

    /// `__at(dir)` / `@ dir`: la variable queda en esa direccion de datos.
    fn apply_absolute(&mut self, v: &VarDecl, symbol: &Symbol) -> Result<()> {
        let Some(e) = &v.at else { return Ok(()) };
        let addr = self.constant_int(e, "la direccion de una variable absoluta")?;
        if !(0..=0x1FF).contains(&addr) {
            return self.error("PYC2007", format!("la direccion {addr:#X} de '{}' esta fuera de la RAM de datos (0 a 0x1FF)", v.name));
        }
        let target = match symbol {
            Symbol::Var(Place::Global(i), _) => AddrTarget::Global(*i),
            Symbol::Array { index, .. } => AddrTarget::Array(*index),
            Symbol::Struct { array, .. } => AddrTarget::Array(*array),
            _ => return self.unsupported("__at() en una constante, una tabla const o una variable __eeprom"),
        };
        self.module.absolute.push((target, addr as u16));
        Ok(())
    }

    /// `__EEPROM_DATA(a, ..., h)`: ocho (o los que haya) bytes iniciales de la EEPROM, a continuacion de lo ya reservado.
    fn eeprom_data(&mut self, values: &[Expr]) -> Result<()> {
        let mut bytes = Vec::new();
        for e in values {
            bytes.push(self.constant_int(e, "un valor de __EEPROM_DATA")? as u8);
        }
        self.eeprom_reserve(bytes).map(|_| ())
    }

    fn eeprom_reserve(&mut self, bytes: Vec<u8>) -> Result<u16> {
        let base = self.eeprom_next;
        if usize::from(base) + bytes.len() > 256 {
            return self.error("PYC2008", format!("la EEPROM tiene 256 bytes y los datos llegan a {}", usize::from(base) + bytes.len()));
        }
        self.eeprom_next += bytes.len() as u16;
        self.module.eeprom.push((base, bytes));
        Ok(base)
    }

    /// Una variable `__eeprom`: reserva su sitio en la EEPROM y guarda su valor inicial (los ceros, si no lo tiene) para el `.hex`.
    fn eeprom_var(&mut self, v: &VarDecl) -> Result<Symbol> {
        if v.is_const || !matches!(v.ty, CType::Int { .. } | CType::Bool | CType::Float) {
            return self.unsupported("__eeprom con ese tipo (solo enteros, _Bool y float, solos o en arreglos)");
        }
        let size = self.type_size(v.ty) as usize;
        let mut values: Vec<i128> = Vec::new();
        match &v.init {
            None => {}
            Some(Initializer::List(l)) => {
                for e in l {
                    let x = self.evaluate(e)?.ok_or_else(|| Diagnostic {
                        file: self.file.to_string(),
                        line: self.line,
                        code: "PYC2007",
                        message: format!("los valores de '{}' tienen que ser constantes", v.name),
                        warning: false,
                    })?;
                    values.push(self.constant_as(x, v.ty));
                }
            }
            Some(Initializer::Expr(Expr { kind: ExprKind::Str(s), .. })) => {
                values.extend(s.iter().map(|&b| i128::from(b)));
                values.push(0);
            }
            Some(Initializer::Expr(e)) => {
                let x = self.evaluate(e)?.ok_or_else(|| Diagnostic {
                    file: self.file.to_string(),
                    line: self.line,
                    code: "PYC2007",
                    message: format!("el valor inicial de '{}' tiene que ser constante", v.name),
                    warning: false,
                })?;
                values.push(self.constant_as(x, v.ty));
            }
        }
        let len = match &v.array {
            None => None,
            Some(Some(e)) => Some(self.constant_int(e, "el tamaño de un arreglo")? as usize),
            Some(None) => Some(values.len()),
        };
        let count = len.unwrap_or(1);
        if values.len() > count || count == 0 {
            return self.error("PYC2008", format!("'{}' tiene mas valores que elementos", v.name));
        }
        let mut bytes = vec![0u8; count * size];
        for (k, value) in values.iter().enumerate() {
            for b in 0..size {
                bytes[k * size + b] = (value >> (8 * b)) as u8;
            }
        }
        if self.eeprom_final {
            let base = self.eeprom_reserve(bytes)?;
            return Ok(Symbol::Eeprom { base, elem: v.ty, len });
        }
        // la direccion se da al final, con todas las variables a la vista: `base` es por ahora su numero de orden
        self.eeprom_pending.push(bytes);
        Ok(Symbol::Eeprom { base: (self.eeprom_pending.len() - 1) as u16, elem: v.ty, len })
    }

    /// Reparte la EEPROM como lo hace el enlazador de XC8: primero los bloques `__EEPROM_DATA` (ya puestos, en orden de fuente), despues las
    /// variables `__eeprom` de mayor a menor tamano total y, a igual tamano, la declarada despues primero. Comprobado contra XC8 4.00.
    fn finalize_eeprom(&mut self) -> Result<()> {
        let mut order: Vec<usize> = (0..self.eeprom_pending.len()).collect();
        order.sort_by_key(|&i| (std::cmp::Reverse(self.eeprom_pending[i].len()), std::cmp::Reverse(i)));
        let mut base_of = vec![0u16; order.len()];
        let pending = std::mem::take(&mut self.eeprom_pending);
        for i in order {
            base_of[i] = self.eeprom_reserve(pending[i].clone())?;
        }
        for symbol in self.globals.values_mut() {
            if let Symbol::Eeprom { base, .. } = symbol {
                *base = base_of[*base as usize];
            }
        }
        self.eeprom_final = true;
        Ok(())
    }

    /// Lee un dato de la EEPROM (varios bytes: el bajo primero).
    fn eeprom_load(&mut self, addr: Operand, ty: CType) -> Result<Value> {
        let n = self.type_size(ty).max(1);
        let ut = self.uint_of(n)?;
        let mut acc: Option<Operand> = None;
        for k in 0..n {
            let at = if k == 0 { addr } else { self.loc_offset_u8(addr, k) };
            let b = self.temp(UCHAR);
            self.emit(Inst::Eeprom { call: pyxpic_frontend::EepromCall { op: pyxpic_frontend::EepromOp::Read }, dst: Some(b), addr: Some(at), val: None });
            let piece = self.operand(Value::Op(Operand::Place(b), UCHAR), ut)?;
            let piece = if k == 0 { piece } else { self.binary_into(BinOp::Shl, piece, Operand::Const { value: i128::from(8 * k), ty: ir_type(UCHAR) }, ut) };
            acc = Some(match acc {
                None => piece,
                Some(a) => self.binary_into(BinOp::BitOr, a, piece, ut),
            });
        }
        let acc = acc.expect("al menos un byte");
        if ty == CType::Float {
            return Ok(Value::Op(acc, CType::Float));
        }
        self.convert(Value::Op(acc, ut), ty)
    }

    /// Escribe un dato en la EEPROM (cada escritura espera a que termine).
    fn eeprom_store(&mut self, addr: Operand, ty: CType, v: Value) -> Result<Value> {
        let o = self.operand(v, ty)?;
        let n = self.type_size(ty).max(1);
        let ut = self.uint_of(n)?;
        let wide = if ty == CType::Float { o } else { self.operand(Self::val(o, ty), ut)? };
        for k in 0..n {
            let part = if k == 0 { wide } else { self.binary_into(BinOp::Shr, wide, Operand::Const { value: i128::from(8 * k), ty: ir_type(UCHAR) }, ut) };
            let byte = self.operand(Self::val(part, ut), UCHAR)?;
            let at = if k == 0 { addr } else { self.loc_offset_u8(addr, k) };
            self.emit(Inst::Eeprom { call: pyxpic_frontend::EepromCall { op: pyxpic_frontend::EepromOp::Write }, dst: None, addr: Some(at), val: Some(byte) });
        }
        Ok(Self::val(o, ty))
    }

    /// `addr + k` como direccion de EEPROM (u8).
    fn loc_offset_u8(&mut self, addr: Operand, k: u32) -> Operand {
        match addr {
            Operand::Const { value, ty } => Operand::Const { value: value + i128::from(k), ty },
            o => self.binary_into(BinOp::Add, o, Operand::Const { value: i128::from(k), ty: ir_type(UCHAR) }, UCHAR),
        }
    }

    /// `__persistent` sin valor inicial: el arranque no la toca.
    fn mark_persistent(&mut self, v: &VarDecl, symbol: &Symbol) {
        if !v.is_persistent || v.init.is_some() {
            return;
        }
        match symbol {
            Symbol::Var(Place::Global(i), _) => self.module.persistent.push(AddrTarget::Global(*i)),
            Symbol::Array { index, .. } => self.module.persistent.push(AddrTarget::Array(*index)),
            Symbol::Struct { array, .. } => self.module.persistent.push(AddrTarget::Array(*array)),
            _ => {}
        }
    }

    /// Una variable que define otro archivo: un marcador con su tipo que el enlace reemplaza por la definicion.
    fn extern_symbol(&mut self, v: &VarDecl) -> Result<Symbol> {
        use pyxpic_ir::object::{SymKind, Symbol as ObjSymbol};
        if v.is_const {
            return self.unsupported("extern const (las tablas const viven en la memoria de programa de su archivo)");
        }
        let (symbol, kind, index) = match (v.ty, &v.array) {
            (CType::Struct { id, .. }, array) => {
                let size = self.struct_size(id);
                let count = match array {
                    None => None,
                    Some(Some(e)) => Some(self.constant_int(e, "el tamaño de un arreglo")? as usize),
                    Some(None) => Some(1),
                };
                let total = size as usize * count.unwrap_or(1);
                self.module.arrays.push((v.name.clone(), total));
                self.module.array_inits.push(Vec::new());
                let array = self.module.arrays.len() - 1;
                (Symbol::Struct { array, id, count }, SymKind::Array, array)
            }
            (_, Some(size)) => {
                let width = v.ty.size().max(1) as usize;
                let len = match size {
                    Some(e) => self.constant_int(e, "el tamaño de un arreglo")? as usize,
                    None => 255 / width,
                };
                self.module.arrays.push((v.name.clone(), len * width));
                self.module.array_inits.push(Vec::new());
                let index = self.module.arrays.len() - 1;
                (Symbol::Array { index, elem: v.ty, len }, SymKind::Array, index)
            }
            (ty, None) => {
                if ty == CType::Void {
                    return self.error("PYC2002", format!("'{}' no puede ser void", v.name));
                }
                let place = self.new_global(v.name.clone(), ty, 0);
                let Place::Global(i) = place else { unreachable!() };
                (Symbol::Var(place, ty), SymKind::Global, i as usize)
            }
        };
        self.imports.push(ObjSymbol { name: v.name.clone(), kind, index });
        Ok(symbol)
    }

    /// Una funcion con `struct` por valor reducida a punteros: un parametro `struct T p` pasa a ser `struct T *__p_p` y la funcion se copia su valor a una
    /// variable local `p`; una funcion que devuelve `struct T` pasa a ser `void` con un parametro final `struct T *__ret`, y cada `return e;` copia `e` ahi.
    fn by_value_function(&mut self, f: &FunctionDef) -> FunctionDef {
        let any_param = f.params.iter().any(|p| matches!(p.1, CType::Struct { .. }));
        let returns = matches!(f.ret, CType::Struct { .. });
        if !any_param && !returns {
            return f.clone();
        }
        let mut def = f.clone();
        let line = f.line;
        let mut marks = Vec::new();
        let mut prologue = Vec::new();
        for (name, ty) in &mut def.params {
            if let CType::Struct { id, size } = *ty {
                marks.push(Some(id));
                let hidden = format!("__p_{name}");
                prologue.push(Stmt {
                    kind: StmtKind::Decl(vec![VarDecl {
                        name: name.clone(),
                        ty: CType::Struct { id, size },
                        line,
                        is_static: false,
                        is_const: false,
                        is_extern: false,
                        is_persistent: false,
                        is_eeprom: false,
                        at: None,
                        array: None,
                        init: None,
                    }]),
                    line,
                });
                let copy = Expr {
                    kind: ExprKind::Assign {
                        op: None,
                        target: Box::new(Expr { kind: ExprKind::Ident(name.clone()), line }),
                        value: Box::new(Expr {
                            kind: ExprKind::Index(Box::new(Expr { kind: ExprKind::Ident(hidden.clone()), line }), Box::new(Expr { kind: ExprKind::Int { value: 0, ty: INT }, line })),
                            line,
                        }),
                    },
                    line,
                };
                prologue.push(Stmt { kind: StmtKind::Expr(copy), line });
                *name = hidden;
                *ty = CType::StructPtr { id, size };
            } else {
                marks.push(None);
            }
        }
        if marks.iter().any(Option::is_some) {
            self.byval.insert(f.name.clone(), marks);
        }
        if let CType::Struct { id, size } = f.ret {
            def.ret = CType::Void;
            def.params.push(("__ret".to_string(), CType::StructPtr { id, size }));
            self.struct_ret.insert(f.name.clone(), id);
            if let Some(body) = &mut def.body {
                body.iter_mut().for_each(rewrite_struct_returns);
            }
        }
        if let Some(body) = &mut def.body {
            prologue.append(body);
            *body = prologue;
        }
        def
    }

    /// `f(args)` con `f` que devuelve un `struct`, con su resultado en `dest` (el destino va como ultimo argumento, por puntero).
    fn call_sret(&mut self, name: &str, args: &[Expr], dest: Option<&Expr>) -> Result<Value> {
        let line = self.line;
        let mut args = args.to_vec();
        if let Some(marks) = self.byval.get(name).cloned() {
            for (i, id) in marks.iter().enumerate() {
                let Some(id) = id else { continue };
                let Some(a) = args.get(i).cloned() else { return self.error("PYC2016", format!("a '{name}' le faltan argumentos")) };
                if self.struct_id_of(&a) != Some(*id) {
                    return self
                        .error("PYC2024", format!("el argumento {} de '{name}' es un struct por valor: tiene que ser una variable struct del mismo tipo (no el resultado de una funcion)", i + 1));
                }
                args[i] = Expr { kind: ExprKind::Unary(UnaryKind::AddrOf, Box::new(a)), line };
            }
        }
        if self.struct_ret.contains_key(name) {
            let Some(d) = dest else {
                return self.error("PYC2024", format!("'{name}' devuelve un struct: se asigna (x = {name}(...)), se inicializa o se descarta; no se usa dentro de otra expresion (usa una variable)"));
            };
            args.push(Expr { kind: ExprKind::Unary(UnaryKind::AddrOf, Box::new(d.clone())), line });
        }
        self.call_plain(name, &args)
    }

    /// El area de argumentos variables `__va_<f>` de una funcion que define otro archivo: un marcador que el enlazador une con el arreglo de la definicion.
    fn extern_va_area(&mut self, fname: &str) {
        use pyxpic_ir::object::{SymKind, Symbol as ObjSymbol};
        let area = format!("__va_{fname}");
        if self.globals.contains_key(&area) {
            return;
        }
        self.module.arrays.push((area.clone(), 1));
        self.module.array_inits.push(Vec::new());
        let index = self.module.arrays.len() - 1;
        self.globals.insert(area.clone(), Symbol::Array { index, elem: UCHAR, len: 1 });
        self.extern_decl.insert(area.clone());
        self.imports.push(ObjSymbol { name: area, kind: SymKind::Array, index });
    }

    /// Una funcion que define otro archivo: un marcador sin cuerpo con su firma.
    fn extern_function(&mut self, name: &str, ret: CType, params: &[CType]) -> usize {
        use pyxpic_ir::object::{SymKind, Symbol as ObjSymbol};
        if let Some(&i) = self.extern_funcs.get(name) {
            return i;
        }
        let index = self.functions.values().filter(|s| s.defined).count() + self.pending_intrinsics.len();
        self.pending_intrinsics.push(Function {
            name: name.to_string(),
            is_interrupt: false,
            is_init: false,
            num_params: params.len(),
            ret: ir_type(ret),
            locals: params.iter().enumerate().map(|(k, t)| Local { name: format!("p{k}"), ty: ir_type(*t), is_param: true }).collect(),
            temps: Vec::new(),
            blocks: Vec::new(),
            asm: None,
        });
        self.extern_funcs.insert(name.to_string(), index);
        self.imports.push(ObjSymbol { name: name.to_string(), kind: SymKind::Function, index });
        index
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
            if *ty == CType::Bit {
                return self.error("PYC2026", format!("'{name}': un parametro no puede ser __bit"));
            }
            self.body.locals.push(Local { name: name.clone(), ty: ir_type(*ty), is_param: true });
            let place = Place::Local((self.body.locals.len() - 1) as u32);
            if !name.is_empty() && self.body.scopes[0].insert(name.clone(), Symbol::Var(place, *ty)).is_some() {
                return self.error("PYC2003", format!("el parametro '{name}' se repite"));
            }
        }
        for s in f.body.as_deref().unwrap_or_default() {
            self.statement(s)?;
        }
        if let Some((name, (_, _, line))) = self.body.labels.iter().find(|(_, l)| !l.1) {
            self.line = *line;
            return self.error("PYC2017", format!("goto a la etiqueta '{name}', que no existe en la funcion"));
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

    /// Llama a una rutina de `lib/float.c` (sin cabecera: el enlace la agrega sola).
    fn rt_call(&mut self, name: &str, ret: CType, params: &[CType], args: Vec<Operand>) -> Value {
        let func = self.extern_function(name, ret, params);
        let dst = self.temp(ret);
        self.emit(Inst::Call { dst: Some(dst), func, args });
        Value::Op(Operand::Place(dst), ret)
    }

    fn convert(&mut self, v: Value, to: CType) -> Result<Value> {
        // hacia float: una constante se convierte al compilar; un entero, con __itof o __utof
        if to == CType::Float {
            return match v {
                Value::Const(..) | Value::Float(_) => Ok(Value::Const(self.constant_as(v, to), to)),
                Value::Op(_, CType::Float) => Ok(v),
                Value::Op(_, t) if t.is_ptr() || matches!(t, CType::Text { .. } | CType::Struct { .. }) => self.error("PYC2024", "un puntero no se convierte a float"),
                Value::Op(src, from) => {
                    let (name, wide) = if from.signed() { ("__itof", LONG) } else { ("__utof", ULONG) };
                    let arg = self.operand(Value::Op(src, from), wide)?;
                    Ok(self.rt_call(name, CType::Float, &[wide], vec![arg]))
                }
                Value::Void => self.error("PYC2010", "se usa el valor de una funcion void"),
            };
        }
        // desde un float en ejecucion: a bool compara con 0; a un entero trunca hacia cero
        if let Value::Op(src, CType::Float) = v {
            if to == CType::Bool {
                let zero = Operand::Const { value: 0, ty: ir_type(CType::Float) };
                let r = self.rt_call("__fne", UCHAR, &[CType::Float, CType::Float], vec![src, zero]);
                return self.convert(r, CType::Bool);
            }
            if matches!(to, CType::Int { .. }) {
                let (name, wide) = if !to.signed() && to.bits() == 32 { ("__ftou", ULONG) } else { ("__ftoi", LONG) };
                let r = self.rt_call(name, wide, &[CType::Float], vec![src]);
                return self.convert(r, to);
            }
            if to == CType::Void {
                return Ok(Value::Void);
            }
            return self.error("PYC2024", "un float no se convierte a un puntero");
        }
        // XC8 `__bit` no convierte por verdad lógica: conserva únicamente el
        // bit menos significativo (`__bit b = 2` da 0).
        if let Value::Op(src, from) = v {
            if to == CType::Bit {
                let src = self.operand(Value::Op(src, from), UCHAR)?;
                let masked = self.binary_into(BinOp::BitAnd, src, Operand::Const { value: 1, ty: ir_type(UCHAR) }, UCHAR);
                let dst = self.temp(CType::Bit);
                self.emit(Inst::Compare { dst, op: CmpOp::Ne, lhs: masked, rhs: Operand::Const { value: 0, ty: ir_type(UCHAR) } });
                return Ok(Value::Op(Operand::Place(dst), CType::Bit));
            }
        }
        Ok(match v {
            _ if to == CType::Void => Value::Void,
            Value::Const(_, CType::Ptr { .. }) | Value::Op(_, CType::Ptr { .. }) if matches!(to, CType::Text { .. }) => {
                return self.error("PYC2024", "un puntero a RAM no se convierte en 'const char *' (esos apuntan a la memoria de programa)")
            }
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
            Value::Float(_) => Ok(CType::Float),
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
                Some(Symbol::Struct { .. }) => self.error("PYC2011", format!("'{name}' es un struct: usa sus campos, & o la asignacion de otro struct")),
                Some(Symbol::Eeprom { base, elem, len: None }) => Ok(LValue::Eeprom { addr: Operand::Const { value: i128::from(base), ty: ir_type(UCHAR) }, ty: elem }),
                Some(Symbol::Eeprom { .. }) => self.error("PYC2011", format!("'{name}' es un arreglo en la EEPROM: usa un indice")),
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
                if let Some(id) = self.struct_id_of(base) {
                    let Some(m) = self.find_member(id, field) else { return self.error("PYC2006", format!("el struct no tiene el campo '{field}'")) };
                    if m.len.is_some() {
                        return self.error("PYC2011", format!("'{field}' es un arreglo: usa un indice o &"));
                    }
                    if matches!(m.ty, CType::Struct { .. }) {
                        return self.error("PYC2011", format!("'{field}' es un struct: usa sus campos o la asignacion de otro struct"));
                    }
                    let (loc, _) = self.struct_place(base)?.expect("es un struct");
                    let loc = self.loc_offset(loc, m.offset);
                    return Ok(match m.bits {
                        Some((bit, width)) => LValue::MemBits { loc, bit, width },
                        None => LValue::Mem { loc, ty: m.ty },
                    });
                }
                let ExprKind::Ident(var) = &base.kind else { return self.unsupported("miembros de una expresion que no es un struct") };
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
                // un arreglo dentro de un struct: `s.buf[i]`, `p->buf[i]`
                if let ExprKind::Member(inner, field) = &base.kind {
                    if let Some(m) = self.member_array(inner, field) {
                        if matches!(m.ty, CType::Struct { .. }) {
                            return self.unsupported("arreglos de struct dentro de un struct");
                        }
                        if let Some(Value::Const(k, _)) = self.evaluate(index)? {
                            let len = m.len.unwrap_or(1);
                            if k < 0 || k >= i128::from(len) {
                                return self.error("PYC2012", format!("el indice {k} esta fuera del arreglo (0..{})", len - 1));
                            }
                        }
                        let (loc, _) = self.struct_place(inner)?.expect("es un struct");
                        let loc = self.loc_offset(loc, m.offset);
                        let i = self.expression(index)?;
                        self.type_of_value(i)?;
                        let loc = self.loc_scaled(loc, i, self.type_size(m.ty))?;
                        return Ok(LValue::Mem { loc, ty: m.ty });
                    }
                }
                if let ExprKind::Ident(name) = &base.kind {
                    match self.lookup(name).cloned() {
                        Some(Symbol::Array { index: array, elem, len }) if elem.size() > 1 => {
                            // elementos de varios bytes: la posicion es indice * tamano, y se lee o escribe de a un byte
                            self.index(index, len)?;
                            let i = self.expression(index)?;
                            self.type_of_value(i)?;
                            let zero = Loc::Arr { array, index: Operand::Const { value: 0, ty: ir_type(UCHAR) } };
                            let loc = self.loc_scaled(zero, i, elem.size())?;
                            return Ok(LValue::Mem { loc, ty: elem });
                        }
                        Some(Symbol::Array { index: array, elem, len }) => {
                            let index = self.index(index, len)?;
                            return Ok(LValue::Element { array, index, elem });
                        }
                        Some(Symbol::Rom { .. }) => return self.error("PYC2011", format!("'{name}' es const: esta en la memoria de programa")),
                        Some(Symbol::Eeprom { base, elem, len: Some(n) }) => {
                            if let Some(Value::Const(k, _)) = self.evaluate(index)? {
                                if k < 0 || k >= n as i128 {
                                    return self.error("PYC2012", format!("el indice {k} esta fuera del arreglo (0..{})", n - 1));
                                }
                            }
                            let i = self.expression(index)?;
                            self.type_of_value(i)?;
                            let zero = Loc::Arr { array: 0, index: Operand::Const { value: i128::from(base), ty: ir_type(UCHAR) } };
                            let Loc::Arr { index: addr, .. } = self.loc_scaled(zero, i, self.type_size(elem))? else { unreachable!() };
                            return Ok(LValue::Eeprom { addr, ty: elem });
                        }
                        None => return self.error("PYC2006", format!("'{name}' no esta declarado")),
                        Some(_) => {}
                    }
                }
                match self.static_type(base) {
                    t @ (CType::Ptr { .. } | CType::PtrPtr { .. }) => self.deref(base, index, t),
                    _ => self.unsupported("indexar algo que no es un arreglo ni un puntero a RAM"),
                }
            }
            _ => self.error("PYC2011", "a la izquierda de la asignacion no hay una variable"),
        }
    }

    /// `*(base + index)` con `base` un puntero a RAM: la direccion se calcula en 16 bits y el indice se escala por el tamano del dato.
    fn deref(&mut self, base: &Expr, index: &Expr, ptr_ty: CType) -> Result<LValue> {
        let elem = ptr_ty.pointee().expect("es un puntero a RAM");
        let pv = self.expression(base)?;
        let ptr = self.operand(pv, ptr_ty)?;
        let ptr = match self.evaluate(index)? {
            Some(Value::Const(0, _)) => ptr,
            _ => {
                let i = self.expression(index)?;
                self.type_of_value(i)?;
                let off = self.scaled(i, elem.size())?;
                self.binary_into(BinOp::Add, ptr, off, UINT)
            }
        };
        Ok(LValue::Deref { ptr, elem })
    }

    /// `v` como desplazamiento de 16 bits multiplicado por `size` (1, 2 o 4 bytes).
    fn scaled(&mut self, v: Value, size: u32) -> Result<Operand> {
        let off = self.operand(v, UINT)?;
        Ok(match (off, size) {
            (_, 1) => off,
            (Operand::Const { value, .. }, n) => Operand::Const { value: (value * i128::from(n)).rem_euclid(65536), ty: ir_type(UINT) },
            (o, n) if n.is_power_of_two() => self.binary_into(BinOp::Shl, o, Operand::Const { value: i128::from(n.trailing_zeros()), ty: ir_type(UCHAR) }, UINT),
            (o, n) => self.binary_into(BinOp::Mul, o, Operand::Const { value: i128::from(n), ty: ir_type(UINT) }, UINT),
        })
    }

    /// `&x`: la direccion de una variable, de un elemento de arreglo, de un registro o de lo que apunta un puntero.
    fn address_of(&mut self, e: &Expr) -> Result<Value> {
        self.line = e.line;
        if let Some(n) = self.func_name_of(e) {
            return self.func_addr(&n);
        }
        let to_ptr = |t: CType| match t {
            CType::Int { bits, signed } => Some(CType::Ptr { bits, signed }),
            CType::Float => Some(CType::FLOAT_PTR),
            CType::Ptr { bits, signed } => Some(CType::PtrPtr { bits, signed }),
            _ => None,
        };
        if let Some(id) = self.struct_id_of(e) {
            let (loc, _) = self.struct_place(e)?.expect("es un struct");
            let pt = CType::StructPtr { id, size: self.struct_size(id) as u16 };
            return self.loc_address(loc, pt);
        }
        let lv = self.lvalue(e)?;
        match lv {
            LValue::Mem { loc, ty } => {
                let pt = self.ptr_type_of(ty)?;
                self.loc_address(loc, pt)
            }
            LValue::MemBits { .. } => self.error("PYC2011", "no se puede tomar la direccion de un campo de bits"),
            LValue::Eeprom { .. } => self.error("PYC2011", "no se puede tomar la direccion de una variable __eeprom (esta en la EEPROM, no en la RAM de datos)"),
            LValue::Var(place, t) => {
                let Some(pt) = to_ptr(t) else { return self.unsupported("la direccion de una variable que no es un entero (&puntero, &bool)") };
                let target = match place {
                    Place::Local(i) => AddrTarget::Local(i),
                    Place::Global(i) => AddrTarget::Global(i),
                    Place::Temp(_) => return self.error("PYC2011", "no se puede tomar la direccion de este valor"),
                };
                let dst = self.temp(pt);
                self.emit(Inst::AddrOf { dst, target });
                Ok(Value::Op(Operand::Place(dst), pt))
            }
            LValue::Register { address, ty, .. } => Ok(Value::Const(i128::from(address), to_ptr(ty).unwrap_or(CType::Ptr { bits: 8, signed: false }))),
            LValue::Element { array, index, elem } => {
                let pt = to_ptr(elem).unwrap_or(CType::Ptr { bits: 8, signed: false });
                let base = self.temp(pt);
                self.emit(Inst::AddrOf { dst: base, target: AddrTarget::Array(array) });
                let off = self.scaled(Value::Op(index, UCHAR), elem.size())?;
                Ok(Value::Op(self.binary_into(BinOp::Add, Operand::Place(base), off, UINT), pt))
            }
            LValue::Deref { ptr, elem } => {
                let pt = to_ptr(elem).unwrap_or(CType::Ptr { bits: 8, signed: false });
                Ok(match ptr {
                    Operand::Const { value, .. } => Value::Const(value, pt),
                    o => Value::Op(o, pt),
                })
            }
            LValue::Field { .. } => self.error("PYC2011", "no se puede tomar la direccion de un campo de bits"),
        }
    }

    // ---- struct y union -----------------------------------------------------------------------------

    fn struct_size(&self, id: u16) -> u32 {
        self.structs[id as usize].size
    }

    fn find_member(&self, id: u16, name: &str) -> Option<Member> {
        self.structs[id as usize].members.iter().find(|m| m.name == name).cloned()
    }

    /// El tamano de un tipo; el de un struct sale de su definicion (un `typedef` previo a la definicion guarda 0).
    fn type_size(&self, t: CType) -> u32 {
        match t {
            CType::Struct { id, .. } => self.struct_size(id),
            _ => t.size(),
        }
    }

    /// Lo que mide aquello a lo que apunta un puntero (lo que escala `p + 1`).
    fn pointee_size(&self, t: CType) -> u32 {
        match t {
            CType::StructPtr { id, .. } => self.struct_size(id).max(1),
            CType::Ptr { bits: 0, .. } => 4,
            CType::Ptr { bits, .. } => (u32::from(bits) / 8).max(1),
            CType::PtrPtr { .. } => 2,
            _ => 1,
        }
    }

    /// El tipo "puntero a `t`" (para `&x` y para un arreglo que decae a puntero).
    fn ptr_type_of(&self, t: CType) -> Result<CType> {
        match t {
            CType::Int { bits, signed } => Ok(CType::Ptr { bits, signed }),
            CType::Float => Ok(CType::FLOAT_PTR),
            CType::Bool => Ok(CType::Ptr { bits: 8, signed: false }),
            CType::Struct { id, .. } => Ok(CType::StructPtr { id, size: self.struct_size(id) as u16 }),
            CType::Ptr { bits, signed } => Ok(CType::PtrPtr { bits, signed }),
            _ => self.unsupported("punteros a punteros de tres niveles o de otros tipos"),
        }
    }

    fn member_array(&self, base: &Expr, field: &str) -> Option<Member> {
        let id = self.struct_id_of(base)?;
        self.find_member(id, field).filter(|m| m.len.is_some())
    }

    /// El struct al que se refiere la expresion (una variable, un elemento, `*p`, `p[i]`, un miembro struct), sin generar codigo.
    fn struct_id_of(&self, e: &Expr) -> Option<u16> {
        match &e.kind {
            ExprKind::Ident(name) => match self.lookup(name) {
                Some(Symbol::Struct { id, count: None, .. }) => Some(*id),
                _ => None,
            },
            ExprKind::Index(base, _) => {
                if let ExprKind::Ident(name) = &base.kind {
                    if let Some(Symbol::Struct { id, count: Some(_), .. }) = self.lookup(name) {
                        return Some(*id);
                    }
                }
                match self.static_type(base) {
                    CType::StructPtr { id, .. } => Some(id),
                    _ => None,
                }
            }
            ExprKind::Member(inner, name) => {
                let id = self.struct_id_of(inner)?;
                let m = self.find_member(id, name)?;
                match (m.ty, m.len, m.bits) {
                    (CType::Struct { id, .. }, None, None) => Some(id),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn val(o: Operand, t: CType) -> Value {
        match o {
            Operand::Const { value, .. } => Value::Const(value, t),
            o => Value::Op(o, t),
        }
    }

    /// Donde esta el struct que nombra la expresion.
    fn struct_place(&mut self, e: &Expr) -> Result<Option<(Loc, u16)>> {
        let Some(id) = self.struct_id_of(e) else { return Ok(None) };
        let size = self.struct_size(id);
        let zero = Operand::Const { value: 0, ty: ir_type(UCHAR) };
        match &e.kind {
            ExprKind::Ident(name) => {
                let Some(Symbol::Struct { array, .. }) = self.lookup(name).cloned() else { return Ok(None) };
                Ok(Some((Loc::Arr { array, index: zero }, id)))
            }
            ExprKind::Index(base, idx) => {
                if let ExprKind::Ident(name) = &base.kind {
                    if let Some(Symbol::Struct { array, count: Some(n), .. }) = self.lookup(name).cloned() {
                        if let Some(Value::Const(k, _)) = self.evaluate(idx)? {
                            if k < 0 || k >= n as i128 {
                                return self.error("PYC2012", format!("el indice {k} esta fuera del arreglo (0..{})", n - 1));
                            }
                        }
                        let i = self.expression(idx)?;
                        self.type_of_value(i)?;
                        let loc = self.loc_scaled(Loc::Arr { array, index: zero }, i, size)?;
                        return Ok(Some((loc, id)));
                    }
                }
                let pt = self.static_type(base);
                let pv = self.expression(base)?;
                let ptr = self.operand(pv, pt)?;
                let loc = match self.evaluate(idx)? {
                    Some(Value::Const(0, _)) => Loc::Ptr(ptr),
                    _ => {
                        let i = self.expression(idx)?;
                        self.type_of_value(i)?;
                        self.loc_scaled(Loc::Ptr(ptr), i, size)?
                    }
                };
                Ok(Some((loc, id)))
            }
            ExprKind::Member(inner, name) => {
                let Some((loc, outer)) = self.struct_place(inner)? else { return Ok(None) };
                let Some(m) = self.find_member(outer, name) else { return self.error("PYC2006", format!("el struct no tiene el campo '{name}'")) };
                Ok(Some((self.loc_offset(loc, m.offset), id)))
            }
            _ => Ok(None),
        }
    }

    /// `loc + off` bytes (constante).
    fn loc_offset(&mut self, loc: Loc, off: u32) -> Loc {
        if off == 0 {
            return loc;
        }
        match loc {
            Loc::Arr { array, index } => {
                let index = match index {
                    Operand::Const { value, ty } => Operand::Const { value: value + i128::from(off), ty },
                    o => self.binary_into(BinOp::Add, o, Operand::Const { value: i128::from(off), ty: ir_type(UCHAR) }, UCHAR),
                };
                Loc::Arr { array, index }
            }
            Loc::Ptr(p) => Loc::Ptr(match p {
                Operand::Const { value, ty } => Operand::Const { value: (value + i128::from(off)).rem_euclid(65536), ty },
                o => self.binary_into(BinOp::Add, o, Operand::Const { value: i128::from(off), ty: ir_type(UINT) }, UINT),
            }),
        }
    }

    /// `loc + idx * size` bytes, con `idx` variable.
    fn loc_scaled(&mut self, loc: Loc, idx: Value, size: u32) -> Result<Loc> {
        Ok(match loc {
            Loc::Arr { array, index } => {
                let i = self.operand(idx, UCHAR)?;
                let step = match (i, size) {
                    (_, 1) => i,
                    (Operand::Const { value, ty }, n) => Operand::Const { value: (value * i128::from(n)).rem_euclid(256), ty },
                    (o, n) => self.binary_into(BinOp::Mul, o, Operand::Const { value: i128::from(n), ty: ir_type(UCHAR) }, UCHAR),
                };
                let index = match (index, step) {
                    (Operand::Const { value: a, ty }, Operand::Const { value: b, .. }) => Operand::Const { value: a + b, ty },
                    (a, b) => self.binary_into(BinOp::Add, a, b, UCHAR),
                };
                Loc::Arr { array, index }
            }
            Loc::Ptr(p) => {
                let off = self.scaled(idx, size)?;
                Loc::Ptr(match (p, off) {
                    (Operand::Const { value: a, ty }, Operand::Const { value: b, .. }) => Operand::Const { value: (a + b).rem_euclid(65536), ty },
                    (a, b) => self.binary_into(BinOp::Add, a, b, UINT),
                })
            }
        })
    }

    fn uint_of(&self, n: u32) -> Result<CType> {
        match n {
            1 => Ok(UCHAR),
            2 => Ok(UINT),
            3 => Ok(CType::Int { bits: 24, signed: false }),
            4 => Ok(ULONG),
            _ => self.unsupported(&format!("miembros de {n} bytes")),
        }
    }

    /// La direccion de `loc` como un puntero de tipo `pt`.
    fn loc_address(&mut self, loc: Loc, pt: CType) -> Result<Value> {
        Ok(match loc {
            Loc::Ptr(p) => Self::val(p, pt),
            Loc::Arr { array, index } => {
                let base = self.temp(pt);
                self.emit(Inst::AddrOf { dst: base, target: AddrTarget::Array(array) });
                if matches!(index, Operand::Const { value: 0, .. }) {
                    Value::Op(Operand::Place(base), pt)
                } else {
                    let off = self.operand(Self::val(index, UCHAR), UINT)?;
                    Value::Op(self.binary_into(BinOp::Add, Operand::Place(base), off, UINT), pt)
                }
            }
        })
    }

    fn loc_load(&mut self, loc: Loc, ty: CType) -> Result<Value> {
        match loc {
            Loc::Ptr(ptr) => {
                let dst = self.temp(ty);
                self.emit(Inst::Load { dst, ptr });
                Ok(Value::Op(Operand::Place(dst), ty))
            }
            Loc::Arr { array, .. } => {
                let n = self.type_size(ty).max(1);
                let ut = self.uint_of(n)?;
                let mut acc: Option<Operand> = None;
                for k in 0..n {
                    let Loc::Arr { index, .. } = self.loc_offset(loc, k) else { unreachable!() };
                    let b = self.temp(UCHAR);
                    self.emit(Inst::ArrGet { dst: b, arr: array, index });
                    let piece = self.operand(Value::Op(Operand::Place(b), UCHAR), ut)?;
                    let piece = if k == 0 { piece } else { self.binary_into(BinOp::Shl, piece, Operand::Const { value: i128::from(8 * k), ty: ir_type(UCHAR) }, ut) };
                    acc = Some(match acc {
                        None => piece,
                        Some(a) => self.binary_into(BinOp::BitOr, a, piece, ut),
                    });
                }
                if ty == CType::Float {
                    return Ok(Value::Op(acc.expect("al menos un byte"), CType::Float));
                }
                self.convert(Value::Op(acc.expect("al menos un byte"), ut), ty)
            }
        }
    }

    fn loc_store(&mut self, loc: Loc, ty: CType, v: Value) -> Result<Value> {
        let o = self.operand(v, ty)?;
        match loc {
            Loc::Ptr(ptr) => self.emit(Inst::Store { ptr, value: o }),
            Loc::Arr { array, .. } => {
                let n = self.type_size(ty).max(1);
                let ut = self.uint_of(n)?;
                let wide = if ty == CType::Float { o } else { self.operand(Self::val(o, ty), ut)? };
                for k in 0..n {
                    let part = if k == 0 { wide } else { self.binary_into(BinOp::Shr, wide, Operand::Const { value: i128::from(8 * k), ty: ir_type(UCHAR) }, ut) };
                    let byte = self.operand(Self::val(part, ut), UCHAR)?;
                    let Loc::Arr { index, .. } = self.loc_offset(loc, k) else { unreachable!() };
                    self.emit(Inst::ArrSet { arr: array, index, value: byte });
                }
            }
        }
        Ok(Self::val(o, ty))
    }

    fn bits_load(&mut self, loc: Loc, bit: u8, width: u8) -> Result<Value> {
        let b = self.loc_load(loc, UCHAR)?;
        let mut o = self.operand(b, UCHAR)?;
        if bit > 0 {
            o = self.binary_into(BinOp::Shr, o, Operand::Const { value: i128::from(bit), ty: ir_type(UCHAR) }, UCHAR);
        }
        if bit + width < 8 {
            o = self.binary_into(BinOp::BitAnd, o, Operand::Const { value: (1 << width) - 1, ty: ir_type(UCHAR) }, UCHAR);
        }
        Ok(Value::Op(o, UCHAR))
    }

    fn bits_store(&mut self, loc: Loc, bit: u8, width: u8, v: Value) -> Result<Value> {
        let mask = (1i128 << width) - 1;
        let vo = self.operand(v, UCHAR)?;
        let vo = self.binary_into(BinOp::BitAnd, vo, Operand::Const { value: mask, ty: ir_type(UCHAR) }, UCHAR);
        let shifted = if bit > 0 { self.binary_into(BinOp::Shl, vo, Operand::Const { value: i128::from(bit), ty: ir_type(UCHAR) }, UCHAR) } else { vo };
        let old = self.loc_load(loc, UCHAR)?;
        let old = self.operand(old, UCHAR)?;
        let kept = self.binary_into(BinOp::BitAnd, old, Operand::Const { value: !(mask << bit) & 0xFF, ty: ir_type(UCHAR) }, UCHAR);
        let new = self.binary_into(BinOp::BitOr, kept, shifted, UCHAR);
        self.loc_store(loc, UCHAR, Value::Op(new, UCHAR))?;
        Ok(Value::Op(vo, UCHAR))
    }

    /// `a = b` entre dos structs del mismo tipo: copia byte a byte (hasta 64 bytes).
    fn struct_copy(&mut self, target: &Expr, value: &Expr, id: u16) -> Result<Value> {
        // `x = f(...)` con `f` que devuelve un struct: la funcion escribe el resultado en `x`
        if let ExprKind::Call(n, a) = &value.kind {
            if self.struct_ret.get(n) == Some(&id) {
                self.call_sret(n, a, Some(target))?;
                return Ok(Value::Void);
            }
        }
        if self.struct_id_of(value) != Some(id) {
            return self.error("PYC2024", "a un struct solo se le asigna otro struct del mismo tipo");
        }
        let size = self.struct_size(id);
        if size > 64 {
            return self.unsupported("copiar structs de mas de 64 bytes");
        }
        let (dst, _) = self.struct_place(target)?.expect("es un struct");
        let (src, _) = self.struct_place(value)?.expect("es un struct");
        for k in 0..size {
            let (s, d) = (self.loc_offset(src, k), self.loc_offset(dst, k));
            let b = self.loc_load(s, UCHAR)?;
            self.loc_store(d, UCHAR, b)?;
        }
        Ok(Value::Void)
    }

    /// Los datos que llena un inicializador `{a, b, c}`, en orden: (byte, tipo, campo de bits).
    fn struct_slots(&self, id: u16, base: u32, out: &mut Vec<Slot>) {
        let def = &self.structs[id as usize];
        let members: Vec<&Member> = if def.is_union { def.members.iter().take(1).collect() } else { def.members.iter().collect() };
        for m in members {
            for k in 0..m.len.unwrap_or(1) {
                let at = base + m.offset + k * self.type_size(m.ty);
                match m.ty {
                    CType::Struct { id: inner, .. } => self.struct_slots(inner, at, out),
                    ty => out.push((at, ty, m.bits)),
                }
            }
        }
    }

    /// Una variable `struct`/`union` (o un arreglo de ellos): un arreglo de bytes de la IR. Global: el inicializador son constantes; local: se
    /// pone en cada entrada.
    fn struct_var(&mut self, v: &VarDecl, name: String, local: bool) -> Result<Symbol> {
        let CType::Struct { id, .. } = v.ty else { unreachable!("solo se llama con un struct") };
        let size = self.struct_size(id);
        if size == 0 {
            return self.error("PYC2002", format!("'{}' es de un struct incompleto", v.name));
        }
        let count = match &v.array {
            None => None,
            Some(Some(e)) => Some(self.constant_int(e, "el tamaño de un arreglo")? as usize),
            Some(None) => return self.unsupported("arreglos de struct sin tamaño"),
        };
        let n = count.unwrap_or(1) as u32;
        let total = size * n;
        if !(1..=255).contains(&total) {
            return self.error("PYC2008", format!("'{}' ocupa {total} bytes: el maximo es 255", v.name));
        }
        let mut slots = Vec::new();
        for k in 0..n {
            self.struct_slots(id, k * size, &mut slots);
        }
        let list: Vec<Expr> = match &v.init {
            None => Vec::new(),
            Some(Initializer::List(l)) => l.clone(),
            Some(Initializer::Expr(_)) => return self.unsupported("inicializar un struct con algo que no es {...}"),
        };
        if list.len() > slots.len() {
            return self.error("PYC2008", format!("'{}' tiene mas valores que miembros", v.name));
        }
        let mut bytes = vec![0u8; total as usize];
        let mut relocs: Vec<(usize, usize)> = Vec::new();
        if !local {
            for ((at, ty, bits), e) in slots.iter().zip(&list) {
                if let Some(n) = self.func_name_of(e) {
                    relocs.push((*at as usize, self.func_index(&n)?));
                    continue;
                }
                let Some(x) = self.evaluate(e)? else { return self.error("PYC2007", format!("los valores de '{}' tienen que ser constantes", v.name)) };
                let raw = self.constant_as(x, *ty);
                match bits {
                    Some((bit, width)) => bytes[*at as usize] |= ((raw & ((1 << width) - 1)) << bit) as u8,
                    None => {
                        for k in 0..self.type_size(*ty).max(1) {
                            bytes[(*at + k) as usize] = (raw >> (8 * k)) as u8;
                        }
                    }
                }
            }
        }
        self.module.arrays.push((name, total as usize));
        self.module.array_inits.push(if local || list.is_empty() { Vec::new() } else { bytes });
        let array = self.module.arrays.len() - 1;
        for (offset, func) in relocs {
            self.module.init_funcs.push(InitFunc { target: AddrTarget::Array(array), offset, func });
        }
        if local && !list.is_empty() {
            for k in 0..total {
                self.emit(Inst::ArrSet { arr: array, index: Operand::Const { value: i128::from(k), ty: ir_type(UCHAR) }, value: Operand::Const { value: 0, ty: ir_type(UCHAR) } });
            }
            for ((at, ty, bits), e) in slots.iter().zip(&list) {
                let value = self.expression_as(e, *ty)?;
                let loc = Loc::Arr { array, index: Operand::Const { value: i128::from(*at), ty: ir_type(UCHAR) } };
                match bits {
                    Some((bit, width)) => self.bits_store(loc, *bit, *width, value)?,
                    None => self.loc_store(loc, *ty, value)?,
                };
            }
        }
        Ok(Symbol::Struct { array, id, count })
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
            LValue::Deref { ptr, elem } => {
                let dst = self.temp(*elem);
                self.emit(Inst::Load { dst, ptr: *ptr });
                Value::Op(Operand::Place(dst), *elem)
            }
            LValue::Eeprom { addr, ty } => self.eeprom_load(*addr, *ty)?,
            LValue::Mem { loc, ty } => self.loc_load(*loc, *ty)?,
            LValue::MemBits { loc, bit, width } => self.bits_load(*loc, *bit, *width)?,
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
            LValue::Eeprom { addr, ty } => self.eeprom_store(*addr, *ty, v)?,
            LValue::Mem { loc, ty } => self.loc_store(*loc, *ty, v)?,
            LValue::MemBits { loc, bit, width } => self.bits_store(*loc, *bit, *width, v)?,
            LValue::Deref { ptr, elem } => {
                let o = self.operand(v, *elem)?;
                self.emit(Inst::Store { ptr: *ptr, value: o });
                match o {
                    Operand::Const { value, .. } => Value::Const(value, *elem),
                    o => Value::Op(o, *elem),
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
        if matches!(target, CType::Int { .. }) && target.bits() <= self.static_type(e).bits() && !has_float(e) && self.static_type(e) != CType::Float {
            match &e.kind {
                // con un puntero de por medio, `p - q` y `p + n` se escalan por el tamano del dato: no se pueden hacer en el ancho del destino
                ExprKind::Binary(BinaryOp::Add | BinaryOp::Sub, a, b)
                    if [a, b].iter().any(|x| {
                        let t = self.static_type(x);
                        t.is_ptr() || matches!(t, CType::Text { .. })
                    }) => {}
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
            ExprKind::Call(n, a) if self.struct_ret.contains_key(n) => {
                // el resultado se descarta: la funcion lo escribe en un struct temporal
                let id = self.struct_ret[n];
                self.sret_counter += 1;
                let name = format!("__sret{}", self.sret_counter);
                let size = self.struct_size(id) as u16;
                let decl = VarDecl {
                    name: name.clone(),
                    ty: CType::Struct { id, size },
                    line: e.line,
                    is_static: false,
                    is_const: false,
                    is_extern: false,
                    is_persistent: false,
                    is_eeprom: false,
                    at: None,
                    array: None,
                    init: None,
                };
                self.local(&decl)?;
                self.call_sret(n, a, Some(&Expr { kind: ExprKind::Ident(name), line: e.line }))?;
            }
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
        // con un float de por medio todo se calcula en float y se convierte al guardar (`x += 1.5` con x entero tambien)
        if ty == CType::Float || has_float(value) || self.static_type(value) == CType::Float {
            let old = self.load(lv)?;
            let rhs = self.expression(value)?;
            let result = self.arithmetic(op, old, rhs)?;
            return self.store(lv, result);
        }
        // se calcula en el ancho del destino cuando el resultado truncado es el mismo
        if matches!(ty, CType::Text { .. } | CType::Ptr { .. } | CType::PtrPtr { .. } | CType::StructPtr { .. }) {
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
        if ta == CType::Float || tb == CType::Float {
            let name = match op {
                Add => "__fadd",
                Sub => "__fsub",
                Mul => "__fmul",
                Div => "__fdiv",
                _ => return self.error("PYC2004", "con un float solo valen + - * / y las comparaciones"),
            };
            let (x, y) = (self.operand(a, CType::Float)?, self.operand(b, CType::Float)?);
            return Ok(self.rt_call(name, CType::Float, &[CType::Float, CType::Float], vec![x, y]));
        }
        if ta.is_ptr() || tb.is_ptr() {
            let size = if ta.is_ptr() { self.pointee_size(ta) } else { self.pointee_size(tb) };
            return match (ta, tb, op) {
                (_, _, Sub) if ta.is_ptr() && tb.is_ptr() => {
                    let (pa, pb) = (self.operand(a, ta)?, self.operand(b, tb)?);
                    let diff = self.binary_into(BinOp::Sub, pa, pb, UINT);
                    let diff = if size == 1 {
                        diff
                    } else if size.is_power_of_two() {
                        self.binary_into(BinOp::Shr, diff, Operand::Const { value: i128::from(size.trailing_zeros()), ty: ir_type(UCHAR) }, UINT)
                    } else {
                        self.binary_into(BinOp::Div, diff, Operand::Const { value: i128::from(size), ty: ir_type(UINT) }, UINT)
                    };
                    self.convert(Value::Op(diff, UINT), INT)
                }
                (_, CType::Int { .. } | CType::Bool, Add | Sub) if ta.is_ptr() => {
                    let p = self.operand(a, ta)?;
                    let off = self.scaled(b, size)?;
                    Ok(Value::Op(self.binary_into(ir_binary(op), p, off, UINT), ta))
                }
                (CType::Int { .. } | CType::Bool, _, Add) if tb.is_ptr() => {
                    let p = self.operand(b, tb)?;
                    let off = self.scaled(a, size)?;
                    Ok(Value::Op(self.binary_into(BinOp::Add, p, off, UINT), tb))
                }
                _ => self.error("PYC2024", "con un puntero solo vale sumar o restar un entero (o restar dos punteros)"),
            };
        }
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
        if ta == CType::Float || tb == CType::Float {
            let (x, y) = (self.operand(a, CType::Float)?, self.operand(b, CType::Float)?);
            let (name, l, r) = match op {
                BinaryOp::Eq => ("__feq", x, y),
                BinaryOp::Ne => ("__fne", x, y),
                BinaryOp::Lt => ("__flt", x, y),
                BinaryOp::Le => ("__fle", x, y),
                BinaryOp::Gt => ("__flt", y, x),
                _ => ("__fle", y, x),
            };
            let v = self.rt_call(name, UCHAR, &[CType::Float, CType::Float], vec![l, r]);
            return self.operand(v, CType::Bool);
        }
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
        if let Some(id) = self.struct_id_of(e) {
            return CType::Struct { id, size: self.struct_size(id) as u16 };
        }
        if self.func_name_of(e).is_some() {
            if let Some(n) = self.func_name_of(e) {
                return CType::FnPtr { sig: self.fn_sig_of[&n] };
            }
        }
        match &e.kind {
            ExprKind::Int { ty, .. } => *ty,
            ExprKind::Float(_) => CType::Float,
            ExprKind::Str(_) => CType::Text { signed: false },
            ExprKind::Cast(t, _) => *t,
            ExprKind::Ident(name) => match self.lookup(name) {
                Some(Symbol::Var(_, t)) | Some(Symbol::Const(_, t)) => *t,
                Some(Symbol::Eeprom { elem, len: None, .. }) => *elem,
                Some(Symbol::Array { elem, .. }) => CType::ptr_to_scalar(*elem).unwrap_or(CType::Ptr { bits: elem.bits(), signed: elem.signed() }),
                _ => match self.symbols.registers.get(name) {
                    Some(r) if r.size == 2 => UINT,
                    Some(_) => UCHAR,
                    None => INT,
                },
            },
            ExprKind::Index(base, _) => match &base.kind {
                ExprKind::Ident(name) if matches!(self.lookup(name), Some(Symbol::Array { .. } | Symbol::Rom { .. } | Symbol::Eeprom { .. })) => match self.lookup(name) {
                    Some(Symbol::Array { elem, .. }) | Some(Symbol::Rom { elem, .. }) | Some(Symbol::Eeprom { elem, .. }) => *elem,
                    _ => INT,
                },
                _ => match self.static_type(base) {
                    CType::Text { signed } => CType::Int { bits: 8, signed },
                    t @ CType::Ptr { .. } => t.pointee().unwrap_or(INT),
                    CType::PtrPtr { bits, signed } => CType::Ptr { bits, signed },
                    _ => INT,
                },
            },
            ExprKind::Call(name, _) => match self.lookup(name) {
                Some(Symbol::Var(_, CType::FnPtr { sig })) => self.sigs[*sig as usize].ret,
                _ => self.functions.get(name).map_or(INT, |s| s.ret),
            },
            ExprKind::CallPtr(callee, _) => {
                let mut c: &Expr = callee;
                while let ExprKind::Index(inner, _) = &c.kind {
                    if matches!(self.static_type(inner), CType::FnPtr { .. }) {
                        c = inner;
                    } else {
                        break;
                    }
                }
                match self.static_type(c) {
                    CType::FnPtr { sig } => self.sigs[sig as usize].ret,
                    _ => INT,
                }
            }
            ExprKind::Member(base, field) => match self.struct_id_of(base).and_then(|id| self.find_member(id, field)) {
                Some(m) if m.bits.is_some() => UCHAR,
                Some(m) if m.len.is_some() => self.ptr_type_of(m.ty).unwrap_or(UCHAR),
                Some(m) => m.ty,
                None => UCHAR,
            },
            ExprKind::Binary(op @ (BinaryOp::Add | BinaryOp::Sub), a, b)
                if matches!(self.static_type(a), CType::Text { .. } | CType::Ptr { .. } | CType::PtrPtr { .. } | CType::StructPtr { .. })
                    || matches!(self.static_type(b), CType::Text { .. } | CType::Ptr { .. } | CType::PtrPtr { .. } | CType::StructPtr { .. }) =>
            {
                let (ta, tb) = (self.static_type(a), self.static_type(b));
                if ta.is_ptr() && tb.is_ptr() && *op == BinaryOp::Sub {
                    INT
                } else if matches!(ta, CType::Text { .. }) || ta.is_ptr() {
                    ta
                } else {
                    tb
                }
            }
            ExprKind::Unary(UnaryKind::AddrOf, a) => match self.static_type(a) {
                CType::Int { bits, signed } => CType::Ptr { bits, signed },
                CType::Float => CType::FLOAT_PTR,
                CType::Ptr { bits, signed } => CType::PtrPtr { bits, signed },
                _ => CType::Ptr { bits: 8, signed: false },
            },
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
            ExprKind::Ident(name) if self.is_fn_name(name) => self.func_addr(name)?,
            ExprKind::Ident(name) if matches!(self.lookup(name), Some(Symbol::Rom { .. })) => return self.unsupported("usar una tabla const sin indice como valor (solo vale como puntero a texto)"),
            ExprKind::Ident(name) if matches!(self.lookup(name), Some(Symbol::Array { .. })) => {
                let Some(Symbol::Array { index, elem, .. }) = self.lookup(name).cloned() else { unreachable!() };
                let pt = CType::ptr_to_scalar(elem).unwrap_or(CType::Ptr { bits: elem.bits(), signed: elem.signed() });
                let dst = self.temp(pt);
                self.emit(Inst::AddrOf { dst, target: AddrTarget::Array(index) });
                Value::Op(Operand::Place(dst), pt)
            }
            ExprKind::Unary(UnaryKind::AddrOf, a) => self.address_of(a)?,
            ExprKind::CallPtr(callee, args) => {
                let mut c: &Expr = callee;
                // `(*fp)(x)`: el `*` es un `Index(fp, 0)`
                while let ExprKind::Index(inner, idx) = &c.kind {
                    if matches!(self.static_type(inner), CType::FnPtr { .. }) && matches!(self.evaluate(idx)?, Some(Value::Const(0, _))) {
                        c = inner;
                    } else {
                        break;
                    }
                }
                let CType::FnPtr { sig } = self.static_type(c) else { return self.error("PYC2024", "se llama a algo que no es una funcion ni un puntero a funcion") };
                let v = self.expression(c)?;
                let ptr = self.operand(v, CType::FnPtr { sig })?;
                self.call_indirect(ptr, sig, args)?
            }
            ExprKind::Member(base, field) if self.member_array(base, field).is_some() => {
                let m = self.member_array(base, field).expect("comprobado");
                let (loc, _) = self.struct_place(base)?.expect("es un struct");
                let loc = self.loc_offset(loc, m.offset);
                let pt = self.ptr_type_of(m.ty)?;
                self.loc_address(loc, pt)?
            }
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
                UnaryKind::AddrOf => self.address_of(a)?,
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
                    if self.type_of_value(v)? == CType::Float {
                        if *op == UnaryKind::Invert {
                            return self.error("PYC2004", "~ no vale con un float");
                        }
                        // cambiar el signo es invertir el bit 31
                        let src = self.operand(v, CType::Float)?;
                        let flipped = self.binary_into(BinOp::BitXor, src, Operand::Const { value: 0x8000_0000, ty: ir_type(CType::Float) }, CType::Float);
                        return Ok(Value::Op(flipped, CType::Float));
                    }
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
            ExprKind::Assign { op: None, target, value } if self.struct_id_of(target).is_some() => {
                let id = self.struct_id_of(target).expect("comprobado");
                return self.struct_copy(target, value, id);
            }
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
                    if ty.is_ptr() || ty == CType::Float {
                        let moved = self.arithmetic(op, Value::Op(Operand::Place(copy), ty), Value::Const(1, INT))?;
                        self.store(&lv, moved)?;
                    } else {
                        let new = self.binary_into(ir_binary(op), Operand::Place(copy), one, ty);
                        self.store(&lv, Value::Op(new, ty))?;
                    }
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
            asm: Some(AsmBlock { text: format!("    {instruction}\n    RETURN\n"), first_line: 1, inline: false }),
        });
        self.intrinsics.insert(name, index);
        index
    }

    /// El bloque de una etiqueta de `goto` (se crea en el primer uso, sea `goto` o la etiqueta).
    fn label(&mut self, name: &str, line: u32) -> usize {
        if let Some(l) = self.body.labels.get(name) {
            return l.0;
        }
        let block = self.block();
        self.body.labels.insert(name.to_string(), (block, false, line));
        block
    }

    /// `asm("...")`: una funcion auxiliar con el texto que el backend expande en el sitio de la llamada (`AsmBlock::inline`), sin `CALL` ni `RETURN`.
    fn asm_block(&mut self, n: usize, text: &str) -> usize {
        let index = self.functions.values().filter(|s| s.defined).count() + self.pending_intrinsics.len();
        let body = text
            .lines()
            .map(|l| {
                format!(
                    "    {}
",
                    l.trim()
                )
            })
            .collect::<String>();
        self.pending_intrinsics.push(Function {
            name: format!("__asm{n}"),
            is_interrupt: false,
            is_init: false,
            num_params: 0,
            ret: Type::Void,
            locals: Vec::new(),
            temps: Vec::new(),
            blocks: vec![Block { insts: Vec::new(), term: Terminator::Return(None) }],
            asm: Some(AsmBlock { text: body, first_line: self.line as usize, inline: true }),
        });
        index
    }

    fn call(&mut self, name: &str, args: &[Expr]) -> Result<Value> {
        if self.byval.contains_key(name) || self.struct_ret.contains_key(name) {
            return self.call_sret(name, args, None);
        }
        self.call_plain(name, args)
    }

    fn call_plain(&mut self, name: &str, args: &[Expr]) -> Result<Value> {
        let line = self.line;
        if let Some(Symbol::Var(place, CType::FnPtr { sig })) = self.lookup(name).cloned() {
            return self.call_indirect(Operand::Place(place), sig, args);
        }
        // la biblioteca estandar: strlen, printf... (lo que el programa no define por su cuenta)
        // (memcpy y memcmp si estan declarados: su variante con el origen en la memoria de programa la elige el compilador)
        let rom_variant = matches!(name, "memcpy" | "memcmp");
        if (rom_variant || !self.functions.contains_key(name)) && self.lookup(name).is_none() {
            if let Some(v) = self.library_call(name, args)? {
                return Ok(v);
            }
        }
        if !self.functions.contains_key(name) {
            match (name, args) {
                ("__va_start", []) => {
                    // `va_start(ap, ultimo)`: la direccion del area de argumentos variables de la funcion en la que se esta
                    let fname = self.body.name.clone();
                    if !self.functions.get(&fname).is_some_and(|s| s.variadic) {
                        return self.error("PYC2016", "va_start solo se usa dentro de una funcion con argumentos variables (...)");
                    }
                    let e = |kind| Expr { kind, line };
                    let first = e(ExprKind::Index(Box::new(e(ExprKind::Ident(format!("__va_{fname}")))), Box::new(e(ExprKind::Int { value: 0, ty: INT }))));
                    return self.expression(&e(ExprKind::Unary(UnaryKind::AddrOf, Box::new(first))));
                }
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
                ("eeprom_read", [addr]) => {
                    let a = self.expression_as(addr, UCHAR)?;
                    let a = self.operand(a, UCHAR)?;
                    let dst = self.temp(UCHAR);
                    self.emit(Inst::Eeprom { call: pyxpic_frontend::EepromCall { op: pyxpic_frontend::EepromOp::Read }, dst: Some(dst), addr: Some(a), val: None });
                    return Ok(Value::Op(Operand::Place(dst), UCHAR));
                }
                ("eeprom_write", [addr, val]) => {
                    let a = self.expression_as(addr, UCHAR)?;
                    let a = self.operand(a, UCHAR)?;
                    let v = self.expression_as(val, UCHAR)?;
                    let v = self.operand(v, UCHAR)?;
                    self.emit(Inst::Eeprom { call: pyxpic_frontend::EepromCall { op: pyxpic_frontend::EepromOp::Write }, dst: None, addr: Some(a), val: Some(v) });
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
        let (mut index, ret, params, is_interrupt, defined, variadic) = (s.index, s.ret, s.params.clone(), s.is_interrupt, s.defined, s.variadic);
        if !defined {
            if !self.object {
                return self.error("PYC2006", format!("la funcion '{name}' esta declarada pero no definida (si esta en otro archivo, compilalos juntos: pyxpic build a.c b.c)"));
            }
            index = self.extern_function(name, ret, &params);
        }
        if is_interrupt {
            return self.error("PYC2009", format!("'{name}' es la interrupcion: no se puede llamar"));
        }
        if variadic && args.len() < params.len() {
            return self.error("PYC2016", format!("'{name}' espera al menos {} argumentos y recibe {}", params.len(), args.len()));
        }
        if !variadic && args.len() != params.len() {
            return self.error("PYC2016", format!("'{name}' espera {} argumentos y recibe {}", params.len(), args.len()));
        }
        if variadic && !defined {
            // la define otro archivo: su area de argumentos se importa y el enlazador la deja del tamano de la llamada que mas bytes lleva
            self.extern_va_area(name);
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
        // los argumentos de mas, con las promociones de C, a temporales y de ahi al area de la funcion justo antes de llamar
        let mut pushed_scope = false;
        if variadic {
            let area = format!("__va_{name}");
            let mut offset = 0u32;
            let mut stores = Vec::new();
            self.body.scopes.push(BTreeMap::new());
            pushed_scope = true;
            for a in &args[params.len()..] {
                let t = match self.static_type(a) {
                    CType::Int { bits, signed } if bits >= 16 => CType::Int { bits, signed },
                    CType::Int { .. } | CType::Bool | CType::Bit => INT,
                    CType::Ptr { .. } | CType::PtrPtr { .. } | CType::StructPtr { .. } => UINT,
                    CType::Text { .. } => return self.unsupported("un texto de la memoria de programa como argumento variable (pasa un arreglo de RAM o un char * de RAM)"),
                    _ => return self.unsupported("un argumento variable que no sea entero ni puntero a RAM (float, struct...)"),
                };
                let v = if matches!(self.static_type(a), CType::Ptr { .. } | CType::PtrPtr { .. } | CType::StructPtr { .. }) {
                    self.expression(&Expr { kind: ExprKind::Cast(UINT, Box::new(a.clone())), line })?
                } else {
                    self.expression_as(a, t)?
                };
                let o = self.operand(v, t)?;
                let place = self.temp(t);
                self.emit(Inst::Copy { dst: place, src: o });
                self.va_counter += 1;
                let temp_name = format!("__va_arg{}", self.va_counter);
                self.declare(&temp_name, Symbol::Var(place, t))?;
                let CType::Int { bits, signed } = t else { unreachable!() };
                let e = |kind| Expr { kind, line };
                let base = e(ExprKind::Unary(UnaryKind::AddrOf, Box::new(e(ExprKind::Index(Box::new(e(ExprKind::Ident(area.clone()))), Box::new(e(ExprKind::Int { value: 0, ty: INT })))))));
                let at = e(ExprKind::Binary(BinaryOp::Add, Box::new(base), Box::new(e(ExprKind::Int { value: i128::from(offset), ty: INT }))));
                let target = e(ExprKind::Index(Box::new(e(ExprKind::Cast(CType::Ptr { bits, signed }, Box::new(at)))), Box::new(e(ExprKind::Int { value: 0, ty: INT }))));
                stores.push(e(ExprKind::Assign { op: None, target: Box::new(target), value: Box::new(e(ExprKind::Ident(temp_name))) }));
                offset += t.size();
            }
            let max = self.va_bytes.entry(name.to_string()).or_insert(0);
            *max = (*max).max(offset);
            for s in &stores {
                self.expression(s)?;
            }
        }
        self.line = line;
        let dst = (ret != CType::Void).then(|| self.temp(ret));
        self.emit(Inst::Call { dst, func: index, args: operands });
        if pushed_scope {
            self.body.scopes.pop();
        }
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
        // `struct T x = f(...);`: se declara `x` y la funcion escribe en ella
        if let (CType::Struct { id, .. }, Some(Initializer::Expr(e)), None) = (v.ty, &v.init, &v.array) {
            if let ExprKind::Call(n, a) = &e.kind {
                if self.struct_ret.get(n) == Some(&id) {
                    let mut plain = v.clone();
                    plain.init = None;
                    self.local(&plain)?;
                    let target = Expr { kind: ExprKind::Ident(v.name.clone()), line: v.line };
                    self.call_sret(n, a, Some(&target))?;
                    return Ok(());
                }
            }
        }
        if v.is_extern {
            return self.unsupported("extern dentro de una funcion");
        }
        if v.ty == CType::Bit && !v.is_static {
            return self.error("PYC2026", format!("'{}': una variable __bit tiene que ser global o static", v.name));
        }
        let symbol = if v.is_static || (v.is_const && (v.array.is_some() || v.init.is_some())) {
            // `static` y las constantes viven fuera de la funcion; una `const` con valor no constante se trata como variable
            let constant = match &v.init {
                Some(Initializer::Expr(e)) if v.array.is_none() => self.evaluate(e)?.is_some(),
                _ => true,
            };
            if constant || v.is_static {
                let name = format!("{}.{}", self.body.name, v.name);
                let symbol = self.static_symbol(v, name)?;
                self.mark_persistent(v, &symbol);
                self.apply_absolute(v, &symbol)?;
                symbol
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
        if matches!(v.ty, CType::Struct { .. }) {
            let name = format!("{}.{}.{}", self.body.name, v.name, self.module.arrays.len());
            let symbol = self.struct_var(v, name, true)?;
            return self.declare(&v.name, symbol);
        }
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
            let elem = v.ty;
            let width = elem.size().max(1) as usize;
            for k in 0..len {
                let value = match values.get(k) {
                    Some(e) => self.expression_as(e, elem)?,
                    None => Value::Const(0, elem),
                };
                if width == 1 {
                    let value = self.operand(value, UCHAR)?;
                    self.emit(Inst::ArrSet { arr: array, index: Operand::Const { value: k as i128, ty: ir_type(UCHAR) }, value });
                } else {
                    let loc = Loc::Arr { array, index: Operand::Const { value: (k * width) as i128, ty: ir_type(UCHAR) } };
                    self.loc_store(loc, elem, value)?;
                }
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
            StmtKind::Goto(name) => {
                let line = self.line;
                let to = self.label(name, line);
                self.go(to);
                self.dead();
            }
            StmtKind::Label(name, inner) => {
                let line = self.line;
                let to = self.label(name, line);
                if self.body.labels[name].1 {
                    return self.error("PYC2003", format!("la etiqueta '{name}' se repite"));
                }
                self.body.labels.get_mut(name).expect("recien creada").1 = true;
                self.go(to);
                self.body.current = to;
                self.statement(inner)?;
            }
            StmtKind::Asm(text) => {
                self.asm_counter += 1;
                let index = self.asm_block(self.asm_counter, text);
                self.emit(Inst::Call { dst: None, func: index, args: Vec::new() });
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
        self.line = 0;
        let lines: BTreeMap<String, u32> = self.functions.iter().map(|(n, s)| (n.clone(), s.line)).collect();
        check_program_in(&self.module, self.file, &|name| lines.get(name).copied().unwrap_or(0))
    }
}

/// Las comprobaciones de programa completo sobre un modulo ya unido (`pyxpic link`).
pub fn check_module(m: &Module) -> Result<()> {
    check_program_in(m, "", &|_| 0)
}

fn check_program_in(m: &Module, file: &str, line_of: &dyn Fn(&str) -> u32) -> Result<()> {
    let fail = |line: u32, code: &'static str, message: String| Diagnostic { file: file.to_string(), line, code, message, warning: false };
    let Some(main) = m.functions.iter().position(|f| f.name == "main") else { return Err(fail(0, "PYC2018", "falta la funcion main".into())) };
    let isrs: Vec<usize> = (0..m.functions.len()).filter(|&i| m.functions[i].is_interrupt).collect();
    if isrs.len() > 1 {
        return Err(fail(0, "PYC2009", "un PIC16 tiene un solo vector de interrupcion: solo puede haber una funcion __interrupt()".into()));
    }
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

/// En una funcion que devuelve un struct, `return e;` copia `e` al destino que recibe (`*__ret = e;`) y sale.
fn rewrite_struct_returns(s: &mut Stmt) {
    let line = s.line;
    match &mut s.kind {
        StmtKind::Return(Some(e)) => {
            let target = Expr { kind: ExprKind::Index(Box::new(Expr { kind: ExprKind::Ident("__ret".to_string()), line }), Box::new(Expr { kind: ExprKind::Int { value: 0, ty: INT }, line })), line };
            let assign = Stmt { kind: StmtKind::Expr(Expr { kind: ExprKind::Assign { op: None, target: Box::new(target), value: Box::new(e.clone()) }, line }), line };
            s.kind = StmtKind::Block(vec![assign, Stmt { kind: StmtKind::Return(None), line }]);
        }
        StmtKind::Block(v) => v.iter_mut().for_each(rewrite_struct_returns),
        StmtKind::If(_, a, b) => {
            rewrite_struct_returns(a);
            if let Some(b) = b {
                rewrite_struct_returns(b);
            }
        }
        StmtKind::While(_, b) | StmtKind::DoWhile(b, _) | StmtKind::Switch(_, b) | StmtKind::Case(_, b) | StmtKind::Default(b) | StmtKind::Label(_, b) => rewrite_struct_returns(b),
        StmtKind::For { body, .. } => rewrite_struct_returns(body),
        _ => {}
    }
}
