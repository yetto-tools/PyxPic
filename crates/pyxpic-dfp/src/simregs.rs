//! `simregs.json`: lo que un simulador necesita de cada registro (valores de reset por tipo de reset, máscara de bits implementados y acceso por bit) leído del
//! EDC de **cualquier** arquitectura (`16c5x` baseline, `16xxxx` gama media, `18xxxx` PIC18). No toca la generación de los seis archivos del Device Pack:
//! esos siguen idénticos a `pack_from_dfp.py`.

use serde_json::{json, Map, Value};

use crate::chip::{attr, bit_names, children, descend, num, N};

/// Texto de reset de 8 caracteres (`01xuq-`), como lo escribe el EDC; si falta, todo `-`.
fn pattern(text: Option<&str>) -> String {
    let t = text.filter(|s| !s.is_empty()).unwrap_or("--------");
    let chars: Vec<char> = t.to_lowercase().chars().collect();
    let tail: String = chars[chars.len().saturating_sub(8)..].iter().collect();
    format!("{tail:->8}").chars().map(|c| if "01xuq-".contains(c) { c } else { 'x' }).collect()
}

fn access_text(text: Option<&str>) -> String {
    let t = text.filter(|s| !s.is_empty()).unwrap_or("--------");
    let chars: Vec<char> = t.chars().collect();
    let tail: String = chars[chars.len().saturating_sub(8)..].iter().collect();
    format!("{tail:->8}")
}

fn hex(v: i64) -> String {
    format!("0x{v:X}")
}

fn register(d: N, addr: Option<i64>) -> Value {
    let mut m = Map::new();
    m.insert("name".into(), json!(attr(d, "name").unwrap_or("")));
    if let Some(a) = addr {
        m.insert("address".into(), json!(hex(a)));
    }
    m.insert("width".into(), json!(num(attr(d, "nzwidth"), 8)));
    m.insert("por".into(), json!(pattern(attr(d, "por"))));
    m.insert("mclr".into(), json!(pattern(attr(d, "mclr"))));
    m.insert("access".into(), json!(access_text(attr(d, "access"))));
    m.insert("impl".into(), json!(hex(num(attr(d, "impl"), 0))));
    m.insert("bits".into(), json!(bit_names(d)));
    if attr(d, "isvolatile") == Some("true") {
        m.insert("volatile".into(), json!(true));
    }
    if attr(d, "isindirect") == Some("true") {
        m.insert("indirect".into(), json!(true));
    }
    if attr(d, "ishidden") == Some("true") {
        m.insert("hidden".into(), json!(true));
    }
    Value::Object(m)
}

/// El `simregs.json` de un PIC a partir del texto de su EDC.
pub fn build(edc_xml: &str, origin: &str) -> Result<Value, String> {
    let doc = roxmltree::Document::parse(edc_xml).map_err(|e| format!("EDC: {e}"))?;
    let r = doc.root_element();
    let name = attr(r, "name").unwrap_or("").to_string();
    let arch = attr(r, "arch").unwrap_or("None").to_string();
    if !["16c5x", "16xxxx", "18xxxx"].contains(&arch.as_str()) {
        return Err(format!("{name}: arquitectura '{arch}' sin soporte en el simulador (16c5x, 16xxxx y 18xxxx)"));
    }

    let mut registers = Vec::new();
    let mut joined = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for sector in descend(r, "SFRDataSector") {
        let bank = num(attr(sector, "bank"), 0);
        for def in sector.children().filter(|c| c.is_element()) {
            match def.tag_name().name() {
                "SFRDef" => {
                    let a = attr(def, "_addr").map(|t| num(Some(t), 0));
                    if seen.insert((attr(def, "name").unwrap_or("").to_string(), a)) {
                        let mut v = register(def, a);
                        v["bank"] = json!(bank);
                        registers.push(v);
                    }
                }
                "JoinedSFRDef" => {
                    let parts: Vec<String> = children(def, "SFRDef").iter().map(|p| attr(*p, "name").unwrap_or("").to_string()).collect();
                    for p in children(def, "SFRDef") {
                        let a = attr(p, "_addr").map(|t| num(Some(t), 0));
                        if seen.insert((attr(p, "name").unwrap_or("").to_string(), a)) {
                            let mut v = register(p, a);
                            v["bank"] = json!(bank);
                            registers.push(v);
                        }
                    }
                    joined.push(json!({
                        "name": attr(def, "name").unwrap_or(""),
                        "address": attr(def, "_addr").map(|t| hex(num(Some(t), 0))),
                        "width": num(attr(def, "nzwidth"), 16),
                        "parts": parts,
                    }));
                }
                _ => {}
            }
        }
    }
    // los registros sin sector de datos (WREG, STKPTR, TRIS y OPTION del baseline) no tienen dirección: se escriben aparte
    let mut core = Vec::new();
    for d in descend(r, "SFRDef") {
        if attr(d, "_addr").is_none() && d.ancestors().all(|a| a.tag_name().name() != "JoinedSFRDef") {
            core.push(register(d, None));
        }
    }

    let gpr: Vec<Value> = descend(r, "GPRDataSector")
        .into_iter()
        .map(|g| json!({"bank": num(attr(g, "bank"), 0), "start": hex(num(attr(g, "beginaddr"), 0)), "end": hex(num(attr(g, "endaddr"), 0)), "shadow": attr(g, "shadowidref")}))
        .collect();
    let code_end = descend(r, "CodeSector").into_iter().filter(|c| attr(*c, "regionid") != Some("testmem")).map(|c| num(attr(c, "endaddr"), 0)).max().unwrap_or(0);
    let eeprom: Vec<Value> = descend(r, "EEDataSector")
        .into_iter()
        .filter(|e| attr(*e, "regionid") == Some("eedata") || attr(*e, "regionid").is_none())
        .map(|e| json!({"start": hex(num(attr(e, "beginaddr"), 0)), "end": hex(num(attr(e, "endaddr"), 0))}))
        .collect();
    let data_end = descend(r, "DataSpace").first().map(|d| num(attr(*d, "endaddr"), 0)).unwrap_or(0);
    let stack = descend(r, "MemTraits").first().map(|t| num(attr(*t, "hwstackdepth"), 0)).unwrap_or(0);

    let source = std::path::Path::new(origin).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| origin.to_string());
    Ok(json!({
        "schema_version": 1,
        "source": format!("{source} (edc/{name}.PIC)"),
        "name": name,
        "arch": arch,
        "program_end": hex(code_end),
        "data_end": hex(data_end),
        "stack_levels": stack,
        "gpr": gpr,
        "eeprom": eeprom,
        "registers": registers,
        "joined": joined,
        "core_registers": core,
        "notes": [
            "Generado de los atributos por, mclr, access e impl del EDC. Patron de reset: 0/1 valor, x desconocido, u sin cambio, q depende, - no implementado.",
            "access: un caracter por bit, del 7 al 0 (r solo lectura, w solo escritura, n lectura y escritura, c borrable, s activable, - no implementado)."
        ]
    }))
}
