//! Frontend de C de PyxPic. **Etapa 1** (docs/plan-c.md): preprocesador, `<xc.h>` y las declaraciones del dispositivo. Todavia no compila.

pub mod decls;
mod expr;
pub mod lexer;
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

/// Los registros y bits que declara `<xc.h>` para el dispositivo.
pub fn device_symbols(options: &Options) -> Result<DeviceSymbols, String> {
    let out = preprocess("<xc.h>", "#include <xc.h>\n", options);
    if let Some(e) = out.diagnostics.iter().find(|d| !d.warning) {
        return Err(e.to_string());
    }
    decls::read(&out.tokens)
}
