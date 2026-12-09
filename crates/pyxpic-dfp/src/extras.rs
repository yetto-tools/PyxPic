//! `mpasm.json` y `xc_inc.json`: los nombres de configuración de MPASM y los de `<xc.inc>` de PIC-AS. Son la traducción de `devices/mpasm_from_dfp.py` y
//! `devices/xc_inc_from_dfp.py`; se escriben con sangría de un espacio, como ellos.

use std::collections::BTreeMap;

use regex::Regex;
use roxmltree::Document;
use serde_json::{json, Map, Value};

use crate::chip::attr;

/// JSON con la sangría que dé `indent` y un salto de línea al final. `ascii` escapa lo que no es ASCII como `json.dumps` por omisión.
pub fn render(value: &Value, indent: &[u8], ascii: bool) -> String {
    use serde::Serialize;
    let mut buf = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(indent);
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, formatter);
    value.serialize(&mut ser).expect("JSON valido");
    let mut s = String::from_utf8(buf).expect("UTF-8");
    if ascii && !s.is_ascii() {
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            if c.is_ascii() {
                out.push(c);
            } else {
                let mut units = [0u16; 2];
                for u in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{u:04x}"));
                }
            }
        }
        s = out;
    }
    s.push('\n');
    s
}

/// `{nombre MPASM: {word, setting, value}}` del EDC: el nombre que MPASM deriva por regla (`_AJUSTE_VALOR`) y los `LegacyAlias`.
pub fn mpasm(edc_xml: &str, edc_name: &str, family: &str, version: &str) -> Result<Value, String> {
    let doc = Document::parse_with_options(edc_xml, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }).map_err(|e| format!("EDC no valido: {e}"))?;
    let mut alias: BTreeMap<String, Value> = BTreeMap::new();
    let mut derived: Vec<String> = Vec::new();
    for dcr in doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "DCRDef") {
        let word = attr(dcr, "cname");
        for field in dcr.descendants().filter(|n| n.is_element() && n.tag_name().name() == "DCRFieldDef") {
            let Some(setting) = attr(field, "cname").filter(|s| !s.is_empty()) else { continue };
            for sem in field.descendants().filter(|n| n.is_element() && n.tag_name().name() == "DCRFieldSemantic") {
                let Some(value) = attr(sem, "cname").filter(|s| !s.is_empty()) else { continue };
                let entry = json!({"word": word, "setting": setting, "value": value});
                let name = format!("_{setting}_{value}");
                if !derived.contains(&name) && !alias.contains_key(&name) {
                    alias.insert(name.clone(), entry.clone());
                    derived.push(name);
                }
                for child in sem.descendants().filter(|n| n.is_element() && n.tag_name().name() == "LegacyAlias") {
                    if let Some(c) = attr(child, "cname").filter(|s| !s.is_empty()) {
                        alias.insert(c.to_string(), entry.clone());
                    }
                }
            }
        }
    }
    let mut config = Map::new();
    for (k, v) in alias {
        config.insert(k, v);
    }
    Ok(json!({
        "source": format!("Microchip {family} {version}, edc/{edc_name} (LegacyAlias y nombres derivados); Copyright (c) Microchip Technology Inc."),
        "license": "Apache-2.0",
        "config": Value::Object(config),
    }))
}

/// Los símbolos y macros de `xc8/pic/include/proc/<chip>.inc`, los nombres de `<xc.inc>` de PIC-AS.
pub fn xc_inc(inc_text: &str, inc_name: &str, family: &str, version: &str) -> Value {
    let equ = Regex::new(r"^([A-Za-z_]\w*)\s+equ\s+([0-9A-Fa-f]+)h\s*$").unwrap();
    let define = Regex::new(r"^#define\s+([A-Za-z_]\w*)\s+(\S.*?)\s*$").unwrap();
    let builtin = ["PAGEMASK", "BANKMASK", "SPACE_CODE", "SPACE_DATA", "SPACE_EEPROM"];
    let mut symbols = Map::new();
    let mut macros = Map::new();
    for line in inc_text.lines() {
        if let Some(m) = equ.captures(line) {
            if let Ok(v) = i64::from_str_radix(&m[2], 16) {
                symbols.insert(m[1].to_string(), json!(v));
                continue;
            }
        }
        if let Some(m) = define.captures(line) {
            let (name, body) = (&m[1], &m[2]);
            if name != body && !builtin.contains(&name) && !name.ends_with("_INC_") {
                macros.insert(name.to_string(), json!(body));
            }
        }
    }
    json!({
        "source": format!("Microchip {family} {version}, xc8/pic/include/proc/{inc_name}; Copyright (c) Microchip Technology Inc."),
        "license": "Apache-2.0",
        "symbols": Value::Object(symbols),
        "macros": Value::Object(macros),
    })
}
