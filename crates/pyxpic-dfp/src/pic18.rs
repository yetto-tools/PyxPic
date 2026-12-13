//! Device Pack de un PIC18 (`arch="18xxxx"`), a partir del EDC. La memoria de programa va en palabras de 16 bits y los vectores en
//! palabras (0004h = byte 08h, alta prioridad); la de datos, en 16 bancos de 256 bytes con los SFR al final del banco 15 y el
//! Access Bank (`data.common`) al principio del 0 (docs/plan-pic18.md, fase A).

use serde_json::{json, Map, Value};

use crate::chip::{attr, num, Chip};
use crate::pack::{config_of, peripherals_of, pins_of, registers_json, regs_of, BuiltPack};

const BANK: i64 = 256;

fn hex3(v: i64) -> String {
    format!("0x{v:03X}")
}

fn range(start: i64, end: i64) -> Value {
    json!({"start": hex3(start), "end": hex3(end - 1)})
}

/// Une los rangos `[inicio, fin)` contiguos.
fn merge(mut ranges: Vec<(i64, i64)>) -> Vec<(i64, i64)> {
    ranges.sort();
    let mut out: Vec<(i64, i64)> = Vec::new();
    for (a, b) in ranges {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// `pins`: los del `pins.json` del datasheet, si la carpeta ya lo trae (mandan sobre el orden del EDC).
pub(crate) fn build(chip: &Chip, pins: Option<Vec<Map<String, Value>>>) -> Result<BuiltPack, String> {
    let (regs, order, covered) = regs_of(chip);
    let from_edc = pins.is_none();
    let mut pins = pins.unwrap_or_else(|| pins_of(chip));
    // en el orden del EDC no se sabe qué patas son solo de entrada: las que no tienen bit en TRISx
    if from_edc {
        for p in &mut pins {
            let tris = p.get("port").and_then(Value::as_str).and_then(|port| regs.get(&format!("TRIS{port}")));
            let bit = p.get("bit").and_then(Value::as_u64);
            if bit.is_some_and(|b| tris.is_none_or(|r| r.bits.get(b as usize).is_some_and(Option::is_none))) && p.contains_key("port") {
                p.insert("input_only".into(), json!(true));
            }
        }
    }
    let (per, counts, warnings) = peripherals_of(&regs, &pins);
    let src = format!("EDC del DFP ({}.PIC)", chip.name);

    // el Access Bank no esta entre los GPRDataSector del banco 0 (empiezan en 60h): va de 000h a donde empieza el primero
    let access = chip.gprs.iter().find(|g| g.begin == 0).map(|g| g.end.min(BANK)).ok_or_else(|| format!("{}: el EDC no define el Access Bank", chip.name))?;
    let ram_ranges: Vec<(i64, i64)> = chip.gprs.iter().filter(|g| g.shadow.is_none_or(str::is_empty)).map(|g| (g.begin, g.end)).collect();
    let gpr = merge(ram_ranges);
    let sfr = merge(chip.sfrs.iter().map(|s| (s.begin, s.end)).collect());
    // 16 bancos en los PIC18 clasicos; las familias con SFR por encima de 0FFFh tienen mas
    let banks = gpr.iter().chain(&sfr).map(|&(_, end)| (end + BANK - 1) / BANK).max().unwrap_or(16).max(16);
    let mut holes = Vec::new();
    let mut next = 0;
    for (a, b) in merge(gpr.iter().chain(&sfr).copied().collect()) {
        if a > next {
            holes.push((next, a));
        }
        next = b;
    }
    if next < banks * BANK {
        holes.push((next, banks * BANK));
    }
    let ram: i64 = gpr.iter().map(|(a, b)| b - a).sum();
    let ranges = |list: &[(i64, i64)]| list.iter().map(|&(a, b)| range(a, b)).collect::<Vec<_>>();
    // CodeSector mide bytes en los PIC18
    let words = chip.words / 2;
    let memory = json!({
        "schema_version": 2,
        "program": {"words": words, "word_bits": 16, "reset_vector": "0x0000", "interrupt_vector": "0x0004", "stack_levels": chip.stack, "source": src},
        "data": {
            "banks": banks, "bank_size": BANK, "sfr": ranges(&sfr), "unimplemented": ranges(&holes),
            "bank_select": {"register": "BSR", "bits": []},
            "gpr": ranges(&gpr),
            "mirrored": [],
            "common": {"start": "0x000", "end": hex3(access - 1), "mirrors": []},
            "ram_bytes": ram, "source": src,
        },
        "eeprom": {"bytes": chip.eeprom},
    });

    let mut config = config_of(chip);
    config["schema_version"] = json!(3);
    config["word_bits"] = json!(8);
    config["space"] = json!({"start": "0x200000", "end": "0x3FFFFF", "note": "solo accesible durante la programacion"});
    // los PIC18 tienen 8 posiciones de identificacion de 8 bits y palabras de configuracion de 8 bits
    for w in config["words"].as_array_mut().into_iter().flatten() {
        let name = w["name"].as_str().unwrap_or("").to_string();
        let edc = chip.config.iter().find(|d| attr(**d, "name") == Some(&name));
        if let Some(d) = edc {
            w["address"] = json!(format!("0x{:06X}", num(attr(*d, "_addr"), 0)));
            w["default"] = json!(format!("0x{:02X}", num(attr(*d, "default"), 0xFF) & 0xFF));
        }
    }
    for id in config["id_locations"].as_array_mut().into_iter().flatten() {
        id["mask"] = json!("0xFF");
    }

    let io = pins.iter().filter(|p| p.contains_key("port") && p.get("input_only") != Some(&json!(true))).count();
    let mut counts_json = Map::new();
    if chip.eeprom != 0 {
        counts_json.insert("eeprom_bytes".into(), json!(chip.eeprom));
    }
    counts_json.extend(counts.into_iter().filter(|(_, v)| v.as_i64() != Some(0)));
    let device = json!({
        "schema_version": 1,
        "name": chip.name,
        "vendor": "Microchip",
        "family": "PIC18F (PIC18)",
        "cpu": {"core": "pic18", "data_bits": 8, "instruction_bits": 16, "instruction_count": 75, "max_clock_hz": 40000000, "clocks_per_instruction": 4,
                "default_clock_hz": 1000000, "vdd_min_uv": 4200000, "vdd_max_uv": 5500000},
        "io_pins": io,
        "peripherals": Value::Object(counts_json),
        "pyxpic": {"support_level": "experimental", "max_int_bits": 32},
        "sources": [
            format!("{src}: memoria, registros, configuracion y pila"),
            "El EDC no trae frecuencia maxima ni tension de alimentacion: max_clock_hz (40 MHz), default_clock_hz (1 MHz, INTOSC tras el reset) y vdd (4,2 a 5,5 V) son los tipicos de la familia y hay que confirmarlos con el datasheet. PyxPic solo compila el PIC18F2550.",
        ],
    });
    let mut files = vec![("device.json".to_string(), device), ("memory.json".to_string(), memory)];
    if from_edc {
        let package = format!("PKG{}", pins.len());
        files.push(("pins.json".to_string(), json!({"schema_version": 1, "packages": [{"name": package, "pin_count": pins.len(), "source": format!("{src}, PinList: numeracion en el orden del EDC; comprueba el encapsulado con el datasheet"), "pins": pins}]})));
    }
    files.push(("config.json".to_string(), config));
    files.push(("registers.json".to_string(), registers_json(chip, &regs, &order, &covered, &chip.sfrs.iter().map(|s| (s.begin, s.end)).collect::<Vec<_>>())));
    files.push(("peripherals.json".to_string(), json!({"schema_version": 1, "source": format!("deducido de los registros y pines de {} (sin paginas del datasheet)", chip.name), "peripherals": per})));
    Ok(BuiltPack { files, gpio_port: false, warnings })
}

/// Los pines del primer encapsulado de un `pins.json`; `None` si no se entiende.
pub(crate) fn datasheet_pins(pins: &Value) -> Option<Vec<Map<String, Value>>> {
    pins["packages"][0]["pins"].as_array()?.iter().map(|p| p.as_object().cloned()).collect()
}
