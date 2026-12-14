//! El arbol sintactico del subconjunto de C admitido (etapa 2 de docs/plan-c.md).

/// Los tipos que se admiten. En PIC16 con XC8: `char` 8 bits sin signo, `short` e `int` 16, `long` 32.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CType {
    Void,
    Bool,
    /// El tipo de bit de XC8: al convertir un valor conserva solo su bit 0.
    /// En la IR se representa como `Bool`, porque el backend solo necesita su
    /// valor lógico ya normalizado.
    Bit,
    Int {
        bits: u8,
        signed: bool,
    },
    /// `const char *` / `const uint8_t *`: un puntero a un texto o tabla en la memoria de programa (una posicion en la tabla de textos).
    Text {
        signed: bool,
    },
    /// Un puntero a un entero de la RAM de datos (`uint8_t *`, `int *`, `void *` como bytes): una direccion de 9 bits en 16.
    Ptr {
        bits: u8,
        signed: bool,
    },
    /// Un `struct` o `union` (el valor completo; solo vale para declarar, asignar y tomar su direccion). `size` en bytes.
    Struct {
        id: u16,
        size: u16,
    },
    /// Un puntero a un puntero a entero de la RAM de datos (`char **`, `int **`): apunta a una variable que guarda una direccion de 16 bits. Dos niveles.
    PtrPtr {
        bits: u8,
        signed: bool,
    },
    /// Un puntero a un `struct` o `union` de la RAM de datos.
    StructPtr {
        id: u16,
        size: u16,
    },
    /// `float` y `double` (32 bits IEEE-754, por software: `lib/float.c`). Un valor viaja como sus 32 bits.
    Float,
    /// Un puntero a funcion: un numero de 8 bits (0 = ninguna) que asigna el enlace (`pyxpic_ir::indirect`). `sig` es la firma, en `Unit::fn_sigs`.
    FnPtr {
        sig: u16,
    },
}

/// La firma de un tipo puntero a funcion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FnSig {
    pub ret: CType,
    pub params: Vec<CType>,
}

/// Un miembro de un `struct`/`union`: su tipo (un entero, un puntero, un `struct` anidado), su posicion en bytes y, si es un arreglo, su largo.
#[derive(Clone, Debug)]
pub struct Member {
    pub name: String,
    pub ty: CType,
    pub offset: u32,
    pub len: Option<u32>,
    /// Campo de bits: (posicion dentro del byte, ancho).
    pub bits: Option<(u8, u8)>,
}

/// Un designador de inicializador: `.campo` o `[indice]`.
#[derive(Clone, Debug)]
pub enum Designator {
    Field(String),
    Index(usize),
}

/// La definicion de un `struct` o `union` (sin relleno: el PIC alinea a un byte).
#[derive(Clone, Debug, Default)]
pub struct StructDef {
    pub name: Option<String>,
    pub is_union: bool,
    pub size: u32,
    pub members: Vec<Member>,
    pub complete: bool,
}

pub const UCHAR: CType = CType::Int { bits: 8, signed: false };
pub const SCHAR: CType = CType::Int { bits: 8, signed: true };
pub const INT: CType = CType::Int { bits: 16, signed: true };
pub const UINT: CType = CType::Int { bits: 16, signed: false };
pub const LONG: CType = CType::Int { bits: 32, signed: true };
pub const ULONG: CType = CType::Int { bits: 32, signed: false };

impl CType {
    pub fn bits(self) -> u8 {
        match self {
            CType::Void => 0,
            CType::Bool | CType::Bit => 1,
            CType::Int { bits, .. } => bits,
            CType::Text { .. } => 8,
            CType::Ptr { .. } | CType::PtrPtr { .. } | CType::StructPtr { .. } => 16,
            CType::Struct { .. } => 0,
            CType::FnPtr { .. } => 8,
            CType::Float => 32,
        }
    }
    /// Un puntero a RAM (a un entero o a un `struct`).
    pub fn is_ptr(self) -> bool {
        matches!(self, CType::Ptr { .. } | CType::PtrPtr { .. } | CType::StructPtr { .. })
    }
    /// El tipo al que apunta un puntero a RAM.
    /// El puntero a `float`: `Ptr` con `bits: 0` (un float no es un entero y no tiene ancho de entero).
    pub const FLOAT_PTR: CType = CType::Ptr { bits: 0, signed: false };

    /// El tipo de un puntero a un dato de tipo `elem` (un entero o un `float`); `None` si no es uno de esos.
    pub fn ptr_to_scalar(elem: CType) -> Option<CType> {
        match elem {
            CType::Int { bits, signed } => Some(CType::Ptr { bits, signed }),
            CType::Float => Some(CType::FLOAT_PTR),
            _ => None,
        }
    }

    pub fn pointee(self) -> Option<CType> {
        match self {
            CType::Ptr { bits: 0, .. } => Some(CType::Float),
            CType::Ptr { bits, signed } => Some(CType::Int { bits, signed }),
            CType::PtrPtr { bits, signed } => Some(CType::Ptr { bits, signed }),
            CType::StructPtr { id, size } => Some(CType::Struct { id, size }),
            _ => None,
        }
    }
    pub fn signed(self) -> bool {
        matches!(self, CType::Int { signed: true, .. })
    }
    /// Los bytes que ocupa (`sizeof`).
    pub fn size(self) -> u32 {
        match self {
            CType::Void => 0,
            CType::Bool | CType::Bit => 1,
            CType::Int { bits, .. } => u32::from(bits) / 8,
            CType::Text { .. } => 2,
            CType::Ptr { .. } | CType::PtrPtr { .. } | CType::StructPtr { .. } => 2,
            CType::Struct { size, .. } => u32::from(size),
            CType::FnPtr { .. } => 1,
            CType::Float => 4,
        }
    }
    /// El valor llevado al rango del tipo (aritmetica modular).
    pub fn wrap(self, v: i128) -> i128 {
        match self {
            CType::Void => v,
            CType::Bool => i128::from(v != 0),
            CType::Text { .. } => v.rem_euclid(256),
            CType::Ptr { .. } | CType::PtrPtr { .. } | CType::StructPtr { .. } => v.rem_euclid(65536),
            CType::Struct { .. } => v,
            CType::FnPtr { .. } => v.rem_euclid(256),
            CType::Bit => v.rem_euclid(2),
            CType::Float => v.rem_euclid(1 << 32),
            CType::Int { bits, signed } => {
                let m = 1i128 << bits;
                let r = v.rem_euclid(m);
                if signed && r >= m / 2 {
                    r - m
                } else {
                    r
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Shl,
    Shr,
    And,
    Or,
    Xor,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    LogicalAnd,
    LogicalOr,
}

impl BinaryOp {
    pub fn is_comparison(self) -> bool {
        matches!(self, BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryKind {
    Plus,
    Neg,
    Invert,
    Not,
    /// `&x`
    AddrOf,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub line: u32,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Int {
        value: i128,
        ty: CType,
    },
    Float(f64),
    Str(Vec<u8>),
    Ident(String),
    Unary(UnaryKind, Box<Expr>),
    /// `++x`, `x--`...: `delta` es 1 o -1; `postfix` da el valor anterior.
    Step {
        target: Box<Expr>,
        delta: i8,
        postfix: bool,
    },
    Binary(BinaryOp, Box<Expr>, Box<Expr>),
    /// `a = b` (`op` vacio) o `a op= b`.
    Assign {
        op: Option<BinaryOp>,
        target: Box<Expr>,
        value: Box<Expr>,
    },
    Conditional(Box<Expr>, Box<Expr>, Box<Expr>),
    Comma(Box<Expr>, Box<Expr>),
    Cast(CType, Box<Expr>),
    SizeofType(CType),
    Sizeof(Box<Expr>),
    Call(String, Vec<Expr>),
    /// Una llamada por un puntero a funcion: `fp(x)`, `(*fp)(x)`, `tabla[i](x)`, `s.cb(x)`.
    CallPtr(Box<Expr>, Vec<Expr>),
    /// `PORTBbits.RB0`
    Member(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
}

#[derive(Clone, Debug)]
pub enum Initializer {
    Expr(Expr),
    List(Vec<Expr>),
}

#[derive(Clone, Debug)]
pub struct VarDecl {
    pub name: String,
    pub ty: CType,
    pub line: u32,
    pub is_static: bool,
    pub is_const: bool,
    pub is_extern: bool,
    /// `__persistent`: el arranque no la borra (si tiene valor inicial, XC8 ignora el calificador).
    pub is_persistent: bool,
    /// `__eeprom`: la variable vive en la EEPROM de datos.
    pub is_eeprom: bool,
    /// `__at(dir)` o `@ dir`: direccion fija.
    pub at: Option<Expr>,
    /// `Some(None)` es `x[]`: el tamaño sale del inicializador.
    pub array: Option<Option<Box<Expr>>>,
    pub init: Option<Initializer>,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub line: u32,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Empty,
    Expr(Expr),
    Decl(Vec<VarDecl>),
    Block(Vec<Stmt>),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    While(Expr, Box<Stmt>),
    DoWhile(Box<Stmt>, Expr),
    For {
        init: Option<Box<Stmt>>,
        cond: Option<Expr>,
        step: Option<Expr>,
        body: Box<Stmt>,
    },
    Switch(Expr, Box<Stmt>),
    Case(Expr, Box<Stmt>),
    Default(Box<Stmt>),
    Break,
    Continue,
    Return(Option<Expr>),
    Goto(String),
    Label(String, Box<Stmt>),
    /// `asm("texto")`: ensamblador PIC-AS en el sitio.
    Asm(String),
}

#[derive(Clone, Debug)]
pub struct FunctionDef {
    pub name: String,
    pub ret: CType,
    pub line: u32,
    pub params: Vec<(String, CType)>,
    /// `f(int n, ...)`: los argumentos de mas los recoge `va_arg` de un area de RAM propia de la funcion.
    pub variadic: bool,
    pub is_interrupt: bool,
    pub is_static: bool,
    /// `None` en un prototipo.
    pub body: Option<Vec<Stmt>>,
}

#[derive(Clone, Debug)]
pub enum Item {
    Var(VarDecl),
    Function(FunctionDef),
}

#[derive(Clone, Debug, Default)]
pub struct Unit {
    pub items: Vec<Item>,
    /// Los `struct` y `union` definidos, por numero.
    pub structs: Vec<StructDef>,
    /// Las firmas de los punteros a funcion, por numero.
    pub fn_sigs: Vec<FnSig>,
    /// `__EEPROM_DATA(a, b, ...)` a nivel de archivo: (linea, valores), en el orden del fuente.
    pub eeprom_data: Vec<(u32, Vec<Expr>)>,
    /// `enum`: nombre -> valor.
    pub enumerators: Vec<(String, Expr)>,
    /// `#pragma config NOMBRE = VALOR`, con su linea.
    pub config: Vec<(String, String, u32)>,
    /// Construcciones que XC8 4.00 ya no admite y deja sin efecto con un aviso (`__IDLOC`, `__CONFIG`): (archivo, linea, nombre).
    pub ignored: Vec<(String, u32, String)>,
}
