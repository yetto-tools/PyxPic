//! `#pragma device 18F2550` y `#pragma config NOMBRE = VALOR` en Python y BASIC: las directivas de XC8, con el mismo efecto que
//! `from pyxpic.device import PIC18F2550` (o `DEVICE`) y `--config`.

use crate::diag::{Diagnostics, Span};

#[derive(Default)]
pub struct Pragmas {
    /// `PIC18F2550` y donde se declaro.
    pub device: Option<(String, Span)>,
    pub config: Vec<(String, String)>,
}

/// Lee las lineas `#pragma device` y `#pragma config`; cualquier otro `#...` es un comentario.
pub fn scan(source: &str, d: &mut Diagnostics) -> Pragmas {
    let mut out = Pragmas::default();
    let mut start = 0;
    for raw in source.split_inclusive('\n') {
        let line = raw.trim_start_matches('\u{feff}').trim();
        let span = Span::new(start, start + raw.trim_end().len());
        start += raw.len();
        let Some(rest) = line.strip_prefix("#pragma").filter(|r| r.starts_with(char::is_whitespace)) else { continue };
        // el comentario de la misma linea, en cualquiera de los tres estilos
        let rest = rest.split("//").next().unwrap_or("").split(['#', '\'', ';']).next().unwrap_or("").trim();
        let (kind, value) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let value = value.trim();
        match kind {
            "device" => {
                let upper = value.to_ascii_uppercase();
                let name = if upper.starts_with("PIC") { upper } else { format!("PIC{upper}") };
                if !name[3..].starts_with(|c: char| c.is_ascii_digit()) || name.contains(char::is_whitespace) {
                    d.error("PYP2096", span, "#pragma device se escribe con el nombre del PIC: '#pragma device 16F887'");
                } else if out.device.as_ref().is_some_and(|(n, _)| *n != name) {
                    d.error("PYP2091", span, "el dispositivo ya se declaro con otro '#pragma device'");
                } else {
                    out.device = Some((name, span));
                }
            }
            "config" => {
                for part in value.split(',') {
                    match part.split_once('=').map(|(n, v)| (n.trim(), v.trim())) {
                        Some((n, v)) if !n.is_empty() && !v.is_empty() => match out.config.iter().find(|(s, _)| s == n) {
                            Some((_, old)) if old != v => d.error("PYP2097", span, format!("#pragma config {n} se da con dos valores: {old} y {v}")),
                            Some(_) => {}
                            None => out.config.push((n.to_string(), v.to_string())),
                        },
                        _ => d.error("PYP2097", span, format!("#pragma config se escribe NOMBRE = VALOR, no '{}'", part.trim())),
                    }
                }
            }
            _ => {}
        }
    }
    out
}
