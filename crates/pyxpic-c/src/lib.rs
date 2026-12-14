//! Frontend de C de PyxPic (docs/plan-c.md): preprocesador, `<xc.h>`, analizador del subconjunto admitido y bajada a la IR de PyxPic.

pub mod ast;
pub mod decls;
mod expr;
pub mod lexer;
mod lower;
mod parser;
mod pp;

use std::collections::BTreeMap;
use std::path::PathBuf;

pub use decls::{DeviceSymbols, Field, Register};
pub use lexer::{Kind, Token};
pub use pp::{render, Diagnostic, Includes, Preprocessor};

/// Lo que hace falta saber para preprocesar un `.c`.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// `PIC16F887`; sin dispositivo no hay `<xc.h>`.
    pub device: Option<String>,
    /// Los encabezados del dispositivo (`include/` del Device Pack), por nombre de archivo.
    pub device_headers: BTreeMap<String, String>,
    /// Bytes de EEPROM y palabras de programa del dispositivo.
    pub eeprom_bytes: u32,
    pub program_words: u32,
    /// Carpetas `-I`.
    pub include_dirs: Vec<PathBuf>,
    /// `-D NOMBRE` o `-D NOMBRE=valor`.
    pub defines: Vec<String>,
    /// Poner las marcas de linea en la IR para depurar (no cambia el codigo).
    pub debug: bool,
    /// Compilar un solo archivo para enlazarlo despues (`-c`): lo que viene de otro archivo queda como simbolo sin definir y no se exige `main`.
    pub object: bool,
}

#[derive(Debug)]
pub struct Output {
    pub tokens: Vec<Token>,
    pub diagnostics: Vec<Diagnostic>,
}

impl Output {
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(|d| !d.warning)
    }
    pub fn text(&self) -> String {
        render(&self.tokens)
    }
}

/// Las macros que el compilador define antes de leer el fuente. Se definen las de XC8 que el codigo suele consultar.
fn predefined(o: &Options) -> Vec<String> {
    let mut v: Vec<String> = [
        "__PYXPIC__=1",
        "__XC=1",
        "__XC__=1",
        "__XC8=1",
        "__XC8__=1",
        "__XC8_VERSION=40000",
        "_XC8_MODE_=0",
        "_HTC_EDITION_=0",
        "_MPC_=1",
        "_OMNI_CODE_=1",
        "_HAS_INT24=1",
        "__PICC__=1",
        "__PICCPRO__=1",
        "__STDC__=1",
        "__STDC_VERSION__=199901L",
        "__STDC_HOSTED__=0",
        "__CHAR_BIT__=8",
        "__CHAR_UNSIGNED__=1",
        "__SIZEOF_INT__=2",
        "__SIZEOF_LONG__=4",
        "__SIZEOF_POINTER__=2",
        "__INT_MAX__=32767",
    ]
    .map(String::from)
    .to_vec();
    if let Some(device) = &o.device {
        let chip = device.to_ascii_uppercase().trim_start_matches("PIC").to_string();
        v.extend([format!("_{chip}=1"), format!("__{chip}=1"), format!("__{chip}__=1"), "_PIC14=1".to_string()]);
        v.extend([format!("_EEPROMSIZE={}", o.eeprom_bytes), format!("EEPROM_SIZE={}", o.eeprom_bytes), format!("_ROMSIZE={}", o.program_words)]);
    }
    v
}

fn includes(o: &Options) -> Includes {
    let mut builtin: BTreeMap<String, String> = [
        ("stdint.h", include_str!("../include/stdint.h")),
        ("stdbool.h", include_str!("../include/stdbool.h")),
        ("stddef.h", include_str!("../include/stddef.h")),
        ("xc.h", include_str!("../include/xc.h")),
        ("string.h", include_str!("../include/string.h")),
        ("stdlib.h", include_str!("../include/stdlib.h")),
        ("ctype.h", include_str!("../include/ctype.h")),
        ("limits.h", include_str!("../include/limits.h")),
        ("math.h", include_str!("../include/math.h")),
        ("stdio.h", include_str!("../include/stdio.h")),
        ("float.h", include_str!("../include/float.h")),
        ("iso646.h", include_str!("../include/iso646.h")),
        ("stdnoreturn.h", include_str!("../include/stdnoreturn.h")),
        ("stdarg.h", include_str!("../include/stdarg.h")),
        ("inttypes.h", include_str!("../include/inttypes.h")),
        ("errno.h", include_str!("../include/errno.h")),
        ("assert.h", include_str!("../include/assert.h")),
    ]
    .into_iter()
    .map(|(n, t)| (n.to_string(), t.to_string()))
    .collect();
    builtin.extend(o.device_headers.clone());
    let device = o.device.as_deref().map(|d| format!("{}.h", d.to_ascii_lowercase()));
    let selector = match device.filter(|d| builtin.contains_key(d)) {
        // `_XC_H_` ya esta definido: el encabezado del dispositivo no avisa de que se incluyo directamente
        Some(header) => format!("#include <{header}>\n"),
        None => "#error <xc.h> necesita un dispositivo con encabezado de C: indicalo con -mcpu=16F887\n".to_string(),
    };
    builtin.insert("__device.h".into(), selector);
    Includes { dirs: o.include_dirs.clone(), builtin }
}

/// Preprocesa `source`, cuyo nombre (para los mensajes y los `#include "..."`) es `name`.
pub fn preprocess(name: &str, source: &str, options: &Options) -> Output {
    let mut p = Preprocessor::new(includes(options));
    for d in predefined(options).iter().chain(&options.defines) {
        p.define(d);
    }
    let tokens = p.run(name, source);
    Output { tokens, diagnostics: p.diagnostics }
}

/// Un programa C bajado a la IR, o sus errores.
#[derive(Debug)]
pub struct Compilation {
    pub module: Option<pyxpic_ir::ir::Module>,
    /// `#pragma config NOMBRE = VALOR`, en el orden del fuente.
    pub config: Vec<(String, String)>,
    /// Los simbolos exportados e importados (solo con `Options::object`).
    pub info: Option<pyxpic_ir::object::Info>,
    pub diagnostics: Vec<Diagnostic>,
}

impl Compilation {
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(|d| !d.warning)
    }
}

/// El reloj que se supone sin `_XTAL_FREQ` (solo para informar el tiempo de las esperas en ciclos).
const DEFAULT_HZ: u32 = 4_000_000;

/// Preprocesa, analiza y baja `source` a la IR.
pub fn compile(name: &str, source: &str, options: &Options) -> Compilation {
    let mut p = Preprocessor::new(includes(options));
    for d in predefined(options).iter().chain(&options.defines) {
        p.define(d);
    }
    let tokens = p.run(name, source);
    // `_XTAL_FREQ` desaparece al preprocesar: se lee su valor antes
    let clock = p.value_of("_XTAL_FREQ").and_then(|v| expr::evaluate(&v).ok()).and_then(|v| u32::try_from(v.bits).ok()).filter(|&hz| hz > 0);
    let mut diagnostics = std::mem::take(&mut p.diagnostics);
    let mut result = Compilation { module: None, config: Vec::new(), info: None, diagnostics: Vec::new() };
    if diagnostics.iter().all(|d| d.warning) {
        let lowered = device_symbols(options).map_err(|message| Diagnostic { file: name.to_string(), line: 0, code: "PYC2022", message, warning: false }).and_then(|symbols| {
            let unit = parser::parse(&tokens)?;
            for (file, line, feature) in &unit.ignored {
                let message = format!("{feature} ya no se admite en XC8 y se ignora (usa #pragma config para los fusibles); XC8 da el aviso 1374");
                diagnostics.push(Diagnostic { file: file.clone(), line: *line, code: "PYC2027", message, warning: true });
            }
            let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
            for (setting, value, line) in &unit.config {
                match seen.insert(setting, value) {
                    Some(old) if old != value => {
                        return Err(Diagnostic {
                            file: name.to_string(),
                            line: *line,
                            code: "PYC2023",
                            message: format!("#pragma config {setting} se da con dos valores: {old} y {value}"),
                            warning: false,
                        })
                    }
                    Some(_) => {}
                    None => result.config.push((setting.clone(), value.clone())),
                }
            }
            lower::lower(name, &unit, &symbols, options.debug, options.object)
        });
        match lowered {
            Ok((mut module, info)) => {
                result.info = options.object.then_some(info);
                module.device = options.device.clone();
                module.clock_hz = Some(clock.unwrap_or(DEFAULT_HZ));
                module.clock_defaulted = clock.is_none();
                // un objeto trae marcadores sin cuerpo: se verifica al enlazar
                let verified = if options.object { Ok(()) } else { pyxpic_ir::verify(&module) };
                match verified {
                    Ok(()) => result.module = Some(module),
                    Err(errors) => {
                        diagnostics.push(Diagnostic { file: name.to_string(), line: 0, code: "PYC2099", message: format!("error interno: la IR no es valida: {}", errors.join("; ")), warning: false })
                    }
                }
            }
            Err(d) => diagnostics.push(d),
        }
    }
    result.diagnostics = diagnostics;
    result
}

/// Compila un archivo a un objeto relocalizable (`pyxpic build -c`), o dice por que no se pudo.
pub fn compile_object(name: &str, source: &str, options: &Options) -> Result<pyxpic_ir::object::Object, String> {
    let mut options = options.clone();
    options.object = true;
    let c = compile(name, source, &options);
    if let Some(e) = c.diagnostics.iter().find(|d| !d.warning) {
        return Err(e.to_string());
    }
    let (Some(module), Some(info)) = (c.module, c.info) else { return Err(format!("{name}: no se pudo compilar")) };
    Ok(pyxpic_ir::object::Object {
        format: pyxpic_ir::object::FORMAT.to_string(),
        version: pyxpic_ir::object::VERSION,
        name: name.to_string(),
        device: options.device.clone(),
        config: c.config,
        module,
        exports: info.exports,
        imports: info.imports,
        texts: info.texts,
    })
}

/// Los fuentes de la biblioteca de C de PyxPic (`crates/pyxpic-c/lib`): se compilan con el propio compilador y se enlazan solos cuando el
/// programa usa algo que definen.
const LIBRARY: &[(&str, &str)] = &[
    ("<biblioteca>/string.c", include_str!("../lib/string.c")),
    ("<biblioteca>/stdlib.c", include_str!("../lib/stdlib.c")),
    ("<biblioteca>/ctype.c", include_str!("../lib/ctype.c")),
    ("<biblioteca>/stdio.c", include_str!("../lib/stdio.c")),
    ("<biblioteca>/vformat.c", include_str!("../lib/vformat.c")),
    ("<biblioteca>/putch.c", include_str!("../lib/putch.c")),
    ("<biblioteca>/getch.c", include_str!("../lib/getch.c")),
    ("<biblioteca>/float.c", include_str!("../lib/float.c")),
    ("<biblioteca>/math.c", include_str!("../lib/math.c")),
];

/// Los objetos de la biblioteca que definen alguno de los simbolos `unresolved` (y los que esos necesiten ya los pide quien llama, con el
/// resto sin definir). `have` son los nombres de los que ya se agregaron.
pub fn library_objects(unresolved: &std::collections::BTreeSet<String>, have: &std::collections::BTreeSet<String>, options: &Options) -> Result<Vec<pyxpic_ir::object::Object>, String> {
    let mut out = Vec::new();
    for (name, source) in LIBRARY {
        if have.contains(*name) {
            continue;
        }
        let object = compile_object(name, source, options)?;
        if object.exports.iter().any(|s| unresolved.contains(&s.name)) {
            out.push(object);
        }
    }
    Ok(out)
}

/// Las comprobaciones de un programa completo (que `check_program` hacia al bajar un solo archivo): hay `main`, no hay recursion, la
/// interrupcion y `main` no comparten funciones y la pila alcanza. Se corre sobre el modulo ya enlazado.
pub fn check_linked(module: &pyxpic_ir::ir::Module) -> Result<(), Diagnostic> {
    lower::check_module(module)
}

/// Los registros y bits que declara `<xc.h>` para el dispositivo.
pub fn device_symbols(options: &Options) -> Result<DeviceSymbols, String> {
    let out = preprocess("<xc.h>", "#include <xc.h>\n", options);
    if let Some(e) = out.diagnostics.iter().find(|d| !d.warning) {
        return Err(e.to_string());
    }
    decls::read(&out.tokens)
}
