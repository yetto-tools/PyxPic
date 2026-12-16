//! Datos que usa el simulador y que no están en los seis archivos del Device Pack:
//!
//! - `simregs.json`: reset por tipo (POR, MCLR), acceso por bit y máscara de bits implementados de cada registro, de cualquier arquitectura
//!   (`16c5x`, `16xxxx`, `18xxxx`). Lo genera `pyxpic device from-dfp --simregs` desde el EDC del DFP.
//! - `electrical.json`: límites y características eléctricas del datasheet. **Cada valor lleva su cita** (documento y página); sin cita el archivo no es válido.
//! - `errata.json`: la errata publicada del chip por revisión de silicio.
//!
//! Se cargan por separado de [`crate::DevicePack`] porque un PIC10 o un PIC18 todavía no tiene los seis archivos del pack.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;

use crate::LoadError;

fn read<T: for<'de> Deserialize<'de>>(dir: &Path, name: &str) -> Result<T, LoadError> {
    let path = dir.join(name);
    let text = std::fs::read_to_string(&path).map_err(|e| LoadError(format!("{}: {e}", path.display())))?;
    serde_json::from_str(&text).map_err(|e| LoadError(format!("{name}: {e}")))
}

/// `0x1F` o `0X1f` a número.
pub fn parse_hex(text: &str) -> Option<u32> {
    let t = text.trim();
    let h = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X"))?;
    u32::from_str_radix(h, 16).ok()
}

// ---------------------------------------------------------------- simregs.json
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SimRegisters {
    pub schema_version: u32,
    pub source: String,
    pub name: String,
    /// `16c5x` (baseline), `16xxxx` (gama media) o `18xxxx` (PIC18), como en el EDC.
    pub arch: String,
    pub program_end: String,
    pub data_end: String,
    pub stack_levels: u32,
    pub gpr: Vec<SimGpr>,
    pub eeprom: Vec<SimRange>,
    pub registers: Vec<SimReg>,
    pub joined: Vec<SimJoined>,
    /// Registros sin dirección de datos: WREG, STKPTR y, en baseline, TRIS y OPTION (se escriben con instrucciones propias).
    pub core_registers: Vec<SimReg>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SimGpr {
    pub bank: u32,
    pub start: String,
    pub end: String,
    pub shadow: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SimRange {
    pub start: String,
    pub end: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SimReg {
    pub name: String,
    pub address: Option<String>,
    pub width: u32,
    /// Valor tras POR: 8 caracteres `0 1 x u q -` del bit 7 al 0.
    pub por: String,
    /// Valor tras un reset por MCLR (o WDT): mismos caracteres.
    pub mclr: String,
    /// Acceso por bit del 7 al 0: `r` solo lectura, `w` solo escritura, `n` lectura y escritura, `c` borrable, `s` activable, `-` no implementado.
    pub access: String,
    /// Máscara de bits implementados.
    #[serde(rename = "impl")]
    pub impl_mask: String,
    pub bits: Vec<Option<String>>,
    pub bank: Option<u32>,
    #[serde(default)]
    pub volatile: bool,
    #[serde(default)]
    pub indirect: bool,
    #[serde(default)]
    pub hidden: bool,
}

impl SimReg {
    pub fn address_value(&self) -> Option<u32> {
        self.address.as_deref().and_then(parse_hex)
    }

    pub fn impl_value(&self) -> u32 {
        parse_hex(&self.impl_mask).unwrap_or(0)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SimJoined {
    pub name: String,
    pub address: Option<String>,
    pub width: u32,
    pub parts: Vec<String>,
}

impl SimRegisters {
    pub fn load(dir: &Path) -> Result<SimRegisters, LoadError> {
        read(dir, "simregs.json")
    }

    pub fn get(&self, name: &str) -> Option<&SimReg> {
        self.registers.iter().chain(self.core_registers.iter()).find(|r| r.name == name)
    }

    /// Comprobaciones de coherencia. Vacío = válido.
    pub fn validate(&self) -> Vec<String> {
        let mut e = Vec::new();
        if self.schema_version != 1 {
            e.push(format!("simregs.json: schema_version {} no soportado", self.schema_version));
        }
        if !["16c5x", "16xxxx", "18xxxx"].contains(&self.arch.as_str()) {
            e.push(format!("simregs.json: arquitectura '{}' desconocida", self.arch));
        }
        for r in self.registers.iter().chain(self.core_registers.iter()) {
            for (campo, texto) in [("por", &r.por), ("mclr", &r.mclr)] {
                if texto.chars().count() != 8 || !texto.chars().all(|c| "01xuq-".contains(c)) {
                    e.push(format!("{}: {campo} '{texto}' no son 8 caracteres de 01xuq-", r.name));
                }
            }
            if r.access.chars().count() != 8 || !r.access.chars().all(|c| "rwncs-".contains(c)) {
                e.push(format!("{}: access '{}' no son 8 caracteres de rwncs-", r.name, r.access));
            }
            if parse_hex(&r.impl_mask).is_none() {
                e.push(format!("{}: impl '{}' no es hexadecimal", r.name, r.impl_mask));
            }
            // un bit no implementado en la máscara debe ser '-' en el acceso (la máscara y el acceso describen lo mismo)
            // (los registros ocultos del EDC, como STKPTR, son internos del modelo y no siguen esta regla)
            let m = r.impl_value();
            for (i, c) in r.access.chars().enumerate().filter(|_| !r.hidden) {
                let bit = 7 - i as u32;
                if r.width == 8 && c == '-' && m & (1 << bit) != 0 && r.por.chars().nth(i) != Some('-') {
                    e.push(format!("{}: el bit {bit} es '-' en access pero está en impl", r.name));
                }
            }
        }
        e
    }
}

// ---------------------------------------------------------------- citas
/// De dónde sale un valor: documento (`DS40001291H`), página y, si hay, la tabla o figura.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Cite {
    pub doc: String,
    pub page: u32,
    pub table: Option<String>,
}

// ---------------------------------------------------------------- electrical.json
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ElectricalSpec {
    pub schema_version: u32,
    pub chip: String,
    /// El datasheet principal (`DS40001291H`).
    pub doc: String,
    /// Parámetros por clave (`abs_max.pin_sink_ma`, `dc.voh_v`...). Ver docs/simulador-datos.md.
    pub params: BTreeMap<String, Param>,
    /// Curvas medidas (`dc.voh_vs_ioh`...): lista de puntos `[x, y]`.
    #[serde(default)]
    pub curves: BTreeMap<String, Curve>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Param {
    pub unit: String,
    pub min: Option<f64>,
    pub typ: Option<f64>,
    pub max: Option<f64>,
    /// Condiciones del datasheet bajo las que vale (`VDD = 4,5 V`, `-40°C a +85°C`).
    pub conditions: Option<String>,
    pub cite: Cite,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Curve {
    pub x: String,
    pub y: String,
    pub points: Vec<[f64; 2]>,
    pub conditions: Option<String>,
    pub cite: Cite,
}

impl ElectricalSpec {
    pub fn load(dir: &Path) -> Result<ElectricalSpec, LoadError> {
        read(dir, "electrical.json")
    }

    pub fn param(&self, key: &str) -> Option<&Param> {
        self.params.get(key)
    }

    /// Comprobaciones: cada parámetro lleva cita con página, unidad y al menos un valor; las curvas tienen puntos ordenados por x.
    pub fn validate(&self) -> Vec<String> {
        let mut e = Vec::new();
        if self.schema_version != 1 {
            e.push(format!("electrical.json: schema_version {} no soportado", self.schema_version));
        }
        for (k, p) in &self.params {
            if p.cite.doc.trim().is_empty() || p.cite.page == 0 {
                e.push(format!("{k}: sin cita (doc y página)"));
            }
            if p.unit.trim().is_empty() {
                e.push(format!("{k}: sin unidad"));
            }
            if p.min.is_none() && p.typ.is_none() && p.max.is_none() {
                e.push(format!("{k}: sin ningún valor (min, typ o max)"));
            }
            if let (Some(a), Some(b)) = (p.min, p.max) {
                if a > b {
                    e.push(format!("{k}: min {a} mayor que max {b}"));
                }
            }
        }
        for (k, c) in &self.curves {
            if c.cite.doc.trim().is_empty() || c.cite.page == 0 {
                e.push(format!("{k}: curva sin cita"));
            }
            if c.points.len() < 2 {
                e.push(format!("{k}: una curva necesita al menos 2 puntos"));
            }
            if c.points.windows(2).any(|w| w[1][0] <= w[0][0]) {
                e.push(format!("{k}: los puntos deben crecer en x"));
            }
        }
        e
    }
}

// ---------------------------------------------------------------- errata.json
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ErrataFile {
    pub schema_version: u32,
    pub chip: String,
    /// El documento de errata (`DS80000xxx`).
    pub doc: String,
    pub errata: Vec<Erratum>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Erratum {
    /// Número de la errata dentro del documento (`1`, `2`...) con su módulo: `ADC-1`.
    pub id: String,
    pub module: String,
    pub title: String,
    /// Revisiones de silicio afectadas (`A2`, `A3`...); `["*"]` si afecta a todas las publicadas.
    pub revisions: Vec<String>,
    /// Lo que dice el documento, resumido.
    pub summary: String,
    pub workaround: Option<String>,
    /// Clave del efecto que sabe aplicar el simulador (`adc.first_sample_invalid`); sin ella la errata se lista pero no cambia la simulación.
    pub effect: Option<String>,
    pub cite: Cite,
}

impl ErrataFile {
    pub fn load(dir: &Path) -> Result<ErrataFile, LoadError> {
        read(dir, "errata.json")
    }

    /// Las que afectan a la revisión dada.
    pub fn for_revision<'a>(&'a self, rev: &'a str) -> impl Iterator<Item = &'a Erratum> + 'a {
        self.errata.iter().filter(move |x| x.revisions.iter().any(|r| r == "*" || r == rev))
    }

    pub fn validate(&self) -> Vec<String> {
        let mut e = Vec::new();
        if self.schema_version != 1 {
            e.push(format!("errata.json: schema_version {} no soportado", self.schema_version));
        }
        let mut ids = std::collections::BTreeSet::new();
        for x in &self.errata {
            if !ids.insert(&x.id) {
                e.push(format!("{}: id repetido", x.id));
            }
            if x.cite.doc.trim().is_empty() || x.cite.page == 0 {
                e.push(format!("{}: sin cita", x.id));
            }
            if x.revisions.is_empty() {
                e.push(format!("{}: sin revisiones", x.id));
            }
        }
        e
    }
}
