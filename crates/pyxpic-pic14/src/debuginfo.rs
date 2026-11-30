//! Lo que un depurador necesita saber de un programa compilado: que linea del fuente produjo cada direccion, donde empieza y acaba cada
//! funcion y donde vive cada variable. Solo se genera con `Options::debug`; no cambia el codigo.

/// Un tramo de direcciones de programa (`start..end`, sin incluir `end`) y la linea del fuente que lo genero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineRange {
    pub start: u32,
    pub end: u32,
    /// Indice en `DebugInfo::files`.
    pub file: u16,
    pub line: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebugFunction {
    pub name: String,
    pub start: u32,
    pub end: u32,
    pub is_interrupt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VariableKind {
    Global,
    Array,
    Parameter,
    Local,
}

impl VariableKind {
    pub fn name(self) -> &'static str {
        match self {
            VariableKind::Global => "global",
            VariableKind::Array => "array",
            VariableKind::Parameter => "parameter",
            VariableKind::Local => "local",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebugVariable {
    pub name: String,
    /// La funcion de un parametro o un local; `None` en las globales y los arreglos.
    pub function: Option<String>,
    /// Direccion de datos de 9 bits.
    pub address: u16,
    pub bytes: u16,
    pub signed: bool,
    pub boolean: bool,
    pub kind: VariableKind,
    /// Los tramos de programa donde su byte contiene su valor (comparte RAM, #26); `None`: siempre.
    pub live: Option<Vec<(u32, u32)>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DebugInfo {
    pub files: Vec<String>,
    /// Ordenados por direccion y sin solaparse.
    pub lines: Vec<LineRange>,
    pub functions: Vec<DebugFunction>,
    pub variables: Vec<DebugVariable>,
}

impl DebugInfo {
    /// La linea que genero la instruccion en `address`.
    pub fn line_at(&self, address: u32) -> Option<LineRange> {
        let i = self.lines.partition_point(|l| l.start <= address);
        self.lines[..i].last().copied().filter(|l| address < l.end)
    }

    /// La funcion que contiene `address`.
    pub fn function_at(&self, address: u32) -> Option<&DebugFunction> {
        self.functions.iter().find(|f| (f.start..f.end).contains(&address))
    }

    /// La primera direccion de una linea (donde parar un punto de interrupcion), y la linea a la que se movio si esa no genero codigo.
    pub fn address_of(&self, file: u16, line: u32) -> Option<(u32, u32)> {
        let found = self.lines.iter().filter(|l| l.file == file && l.line >= line).map(|l| l.line).min()?;
        self.lines.iter().filter(|l| l.file == file && l.line == found).map(|l| (l.start, l.line)).min()
    }
}
