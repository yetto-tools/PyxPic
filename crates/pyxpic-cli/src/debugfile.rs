//! El archivo `.pyxpicdbg` (JSON) que acompaña a un `.hex` compilado con `--debug` (docs/depuracion.md).

use std::path::Path;

use pyxpic_pic14::{Assembled, Compiled};
use serde_json::{json, Value};

/// La version del formato: sube si cambia el significado de un campo; agregar campos no la cambia.
pub const VERSION: u32 = 1;

/// El documento de un programa compilado. `clock_hz` sirve para convertir ciclos en tiempo.
pub fn document(hex: &str, device: &str, clock_hz: Option<u32>, compiled: &Compiled) -> Value {
    let debug = compiled.debug.clone().unwrap_or_default();
    json!({
        "version": VERSION,
        "tool": "pyxpic",
        "device": device,
        "clock_hz": clock_hz,
        "hex": hex,
        "files": debug.files,
        // [inicio, fin (sin incluir), indice de archivo, linea]
        "lines": debug.lines.iter().map(|l| json!([l.start, l.end, l.file, l.line])).collect::<Vec<_>>(),
        "functions": debug.functions.iter().map(|f| json!({ "name": f.name, "start": f.start, "end": f.end, "interrupt": f.is_interrupt })).collect::<Vec<_>>(),
        "variables": debug.variables.iter().map(|v| json!({
            "name": v.name,
            "function": v.function,
            "address": v.address,
            "bytes": v.bytes,
            "signed": v.signed,
            "bool": v.boolean,
            "kind": v.kind.name(),
            "live": v.live.as_ref().map(|r| r.iter().map(|&(a, b)| json!([a, b])).collect::<Vec<_>>()),
        })).collect::<Vec<_>>(),
    })
}

fn hex_name(hex: &str) -> String {
    Path::new(hex).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| hex.to_string())
}

fn save(hex: &str, document: &Value) -> Result<(), String> {
    let path = Path::new(hex).with_extension("pyxpicdbg");
    let text = serde_json::to_string(document).expect("JSON valido");
    std::fs::write(&path, text).map_err(|e| format!("no se pudo escribir '{}': {e}", path.display()))?;
    let map = path.with_extension("map");
    std::fs::write(&map, map_text(document)).map_err(|e| format!("no se pudo escribir '{}': {e}", map.display()))
}

/// El mapa de memoria en texto (`salida.map`): funciones y etiquetas con su direccion en flash, y variables con su direccion en RAM.
pub fn map_text(doc: &Value) -> String {
    let get = |v: &Value, k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    let mut out = format!(
        "PyxPic mapa de memoria
Dispositivo: {}
Imagen:      {}
Fuentes:     {}

",
        doc["device"].as_str().unwrap_or("?"),
        doc["hex"].as_str().unwrap_or("?"),
        doc["files"].as_array().map(|f| f.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default()
    );
    let mut functions: Vec<&Value> = doc["functions"].as_array().map(|f| f.iter().collect()).unwrap_or_default();
    functions.sort_by_key(|f| get(f, "start"));
    out.push_str(
        "Memoria de programa (palabras)
  inicio  fin     tamano  nombre
",
    );
    let mut total = 0;
    for f in &functions {
        let (a, b) = (get(f, "start"), get(f, "end"));
        total += b.saturating_sub(a);
        let tag = if f["interrupt"].as_bool().unwrap_or(false) { "  (interrupcion)" } else { "" };
        out.push_str(&format!(
            "  {a:#06X}  {b:#06X}  {:<6}  {}{tag}
",
            b.saturating_sub(a),
            f["name"].as_str().unwrap_or("?")
        ));
    }
    out.push_str(&format!(
        "  total en funciones: {total} palabras

RAM (bytes)
  direccion  tamano  nombre
"
    ));
    let mut vars: Vec<&Value> = doc["variables"].as_array().map(|v| v.iter().collect()).unwrap_or_default();
    vars.sort_by_key(|v| (get(v, "address"), v["name"].as_str().unwrap_or("").to_string()));
    for v in &vars {
        let name = v["name"].as_str().unwrap_or("?");
        let name = match v["function"].as_str() {
            Some(f) => format!("{f}.{name}"),
            None => name.to_string(),
        };
        out.push_str(&format!(
            "  {:#06X}     {:<6}  {name}
",
            get(v, "address"),
            get(v, "bytes")
        ));
    }
    let lines = doc["lines"].as_array().map_or(0, Vec::len);
    out.push_str(&format!(
        "
Lineas de fuente asociadas a codigo: {lines}
"
    ));
    out
}

/// Escribe `salida.pyxpicdbg` junto a `salida.hex`.
pub fn write(hex: &str, device: &str, clock_hz: Option<u32>, compiled: &Compiled) -> Result<(), String> {
    save(hex, &document(&hex_name(hex), device, clock_hz, compiled))
}

/// El `.pyxpicdbg` de un programa en ensamblador. Cada etiqueta de codigo cuenta como el comienzo de una funcion (para la pila de
/// llamadas) y cada etiqueta de datos como una variable global.
pub fn write_assembly(hex: &str, device: &str, file: &str, asm: &Assembled) -> Result<(), String> {
    let end = asm.lines.iter().map(|l| l.1).max().unwrap_or(0);
    let functions: Vec<Value> = asm
        .code_labels
        .iter()
        .enumerate()
        .map(|(i, (name, start))| {
            let next = asm.code_labels.get(i + 1).map_or(end, |l| l.1);
            json!({ "name": name, "start": start, "end": next.max(*start), "interrupt": false })
        })
        .collect();
    let variables: Vec<Value> = asm
        .data_labels
        .iter()
        .map(|(name, address, bytes)| json!({ "name": name, "function": null, "address": address, "bytes": bytes, "signed": false, "bool": false, "kind": if *bytes > 4 { "array" } else { "global" }, "live": null }))
        .collect();
    let document = json!({
        "version": VERSION,
        "tool": "pyxpic",
        "device": device,
        "clock_hz": null,
        "hex": hex_name(hex),
        "files": [file],
        "lines": asm.lines.iter().map(|&(a, b, line)| json!([a, b, 0, line])).collect::<Vec<_>>(),
        "functions": functions,
        "variables": variables,
    });
    save(hex, &document)
}
