//! Los archivos de un Device Pack de PyxPic (`device.json`, `memory.json`, `pins.json`, `config.json`, `registers.json`, `peripherals.json` y, si
//! el PIC no tiene OSCCON, `oscillator.json`) a partir del EDC. Es la traducción de `construir()` y sus ayudas en `devices/pack_from_dfp.py`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use regex::Regex;
use roxmltree::Document;
use serde_json::{json, Map, Value};

use crate::chip::{self, attr, bit_names, children, descend, num, parse_int, por_text, positions, Chip, N};

/// Un Device Pack generado: los archivos por nombre (en el orden en que se escriben), si el PIC usa el puerto GPIO y los avisos.
pub struct BuiltPack {
    pub files: Vec<(String, Value)>,
    pub gpio_port: bool,
    pub warnings: Vec<String>,
}

impl BuiltPack {
    /// Los bytes de un archivo tal como los escribe `pack_from_dfp.py`: JSON con sangría de 2 espacios y un salto de línea al final.
    pub fn render(value: &Value) -> String {
        let mut s = serde_json::to_string_pretty(value).expect("JSON valido");
        s.push('\n');
        s
    }
}

struct Reg {
    name: String,
    addresses: Vec<i64>,
    bits: Vec<Option<String>>,
    por: String,
}

fn hex3(v: i64) -> String {
    format!("0x{v:03X}")
}

fn regs_of(chip: &Chip) -> (HashMap<String, Reg>, Vec<String>, HashMap<i64, String>) {
    let mut regs: HashMap<String, Reg> = HashMap::new();
    let mut order = Vec::new();
    let mut covered: HashMap<i64, String> = HashMap::new();
    let mut sectors: Vec<&chip::SfrSector> = chip.sfrs.iter().collect();
    sectors.sort_by_key(|s| s.begin);
    for s in &sectors {
        for d in &s.defs {
            let name = attr(*d, "name").unwrap_or("").to_string();
            let address = num(attr(*d, "_addr"), 0);
            if d.tag_name().name() == "JoinedSFRDef" {
                continue;
            }
            if !regs.contains_key(&name) {
                regs.insert(name.clone(), Reg { name: name.clone(), addresses: Vec::new(), bits: bit_names(*d), por: por_text(attr(*d, "por")) });
                order.push(name.clone());
            }
            let r = regs.get_mut(&name).unwrap();
            if !r.addresses.contains(&address) {
                r.addresses.push(address);
            }
            covered.insert(address, name);
        }
    }
    // espejos: INDF, PCL, STATUS, FSR, PCLATH, INTCON se ven en otros bancos; `regionidref` dice de qué banco se copian
    let mut base_of: HashMap<Option<&str>, i64> = HashMap::new();
    for s in &chip.sfrs {
        base_of.insert(s.region, s.bank * 128);
    }
    for s in &chip.sfrs {
        for m in &s.mirrors {
            let dest = num(attr(*m, "_addr"), 0);
            for i in 0..num(attr(*m, "nzsize"), 1) {
                let origin = base_of.get(&attr(*m, "regionidref")).copied().unwrap_or(0) + ((dest + i) & 0x7F);
                if let Some(name) = covered.get(&origin).cloned() {
                    let r = regs.get_mut(&name).unwrap();
                    if !r.addresses.contains(&(dest + i)) {
                        r.addresses.push(dest + i);
                        covered.insert(dest + i, name);
                    }
                }
            }
        }
    }
    for n in &order {
        regs.get_mut(n).unwrap().addresses.sort();
    }
    (regs, order, covered)
}

type Common = Option<(i64, i64, Vec<i64>)>;

fn data_zones(chip: &Chip) -> (i64, i64, Vec<Value>, BTreeMap<i64, Vec<(i64, i64)>>, Common) {
    let mut banks = chip.sfrs.iter().map(|s| s.bank).max().unwrap_or(0) + 1;
    if banks & (banks - 1) != 0 {
        banks = 1 << (64 - (banks as u64).leading_zeros());
    }
    let size = 128;
    let mut sfr = Vec::new();
    for b in 0..banks {
        let sector: Vec<_> = chip.sfrs.iter().filter(|s| s.bank == b).collect();
        let base = b * size;
        let end = sector.iter().map(|s| s.end).max().unwrap_or(base + 1) - 1;
        sfr.push(json!({"start": hex3(base), "end": hex3(end)}));
    }
    let mut own: BTreeMap<i64, Vec<(i64, i64)>> = BTreeMap::new();
    let mut gprs: Vec<&chip::Gpr> = chip.gprs.iter().collect();
    gprs.sort_by_key(|g| g.begin);
    for g in gprs {
        if g.shadow.is_some_and(|s| !s.is_empty()) {
            continue;
        }
        let ranges = own.entry(g.bank).or_default();
        match ranges.last_mut() {
            Some(last) if last.1 == g.begin => last.1 = g.end,
            _ => ranges.push((g.begin, g.end)),
        }
    }
    let shadows: Vec<&chip::Gpr> = chip.gprs.iter().filter(|g| g.shadow.is_some_and(|s| !s.is_empty())).collect();
    let mut common = None;
    if let Some(first) = shadows.first() {
        if let Some(origin) = chip.gprs.iter().find(|g| g.region == first.shadow) {
            common = Some((origin.begin, origin.end, shadows.iter().map(|g| g.begin).collect()));
        }
    }
    // manda el `COMMON=` del `.ini`. Sin el, un espejo del EDC solo es zona comun si esta en todos los bancos (toda la RAM del PIC16F630);
    // el del PIC16F873A repite el banco 0 en el 2 y el 1 en el 3: no es comun
    let everywhere = |c: &(i64, i64, Vec<i64>)| c.2.len() as i64 == banks - 1 && c.2.iter().enumerate().all(|(i, m)| *m == (i as i64 + 1) * size + c.0);
    let common = ini_common(chip).or(common.filter(everywhere));
    (banks, size, sfr, own, common)
}

/// La zona comun segun el `.ini` (`COMMON=70-7F,F0-FF,...`): es lo que usa XC8, y el EDC mezcla con ella los espejos de RAM de un solo
/// banco (PIC16F72, 16F870). El primer rango es la zona y los demas sus espejos; `None` si el `.ini` no la da.
fn ini_common(chip: &Chip) -> Common {
    let mut ranges = chip.ini.get("COMMON")?.split(',').map(|r| {
        let (a, b) = r.trim().split_once('-')?;
        Some((i64::from_str_radix(a, 16).ok()?, i64::from_str_radix(b, 16).ok()?))
    });
    let (begin, last) = ranges.next()??;
    let mirrors = ranges.map(|r| r.map(|r| r.0)).collect::<Option<Vec<_>>>()?;
    (!mirrors.is_empty()).then_some((begin, last + 1, mirrors))
}

fn rename(n: &str) -> String {
    match n {
        "NMCLR" => "MCLR",
        "NSS" => "SS",
        "CLKI" => "CLKIN",
        "CLKO" => "CLKOUT",
        "T1OSCI" => "T1OSI",
        "T1OSCO" => "T1OSO",
        other => other,
    }
    .to_string()
}

/// La alimentacion (`VDD` o `VSS`) a la que corresponde el nombre de un pin, incluidas la analogica (`AVSS`) y la del PIC16F639 (`VDDT`).
fn power_rail(name: &str) -> Option<&'static str> {
    match name {
        "VDD" | "AVDD" | "VDDT" => Some("VDD"),
        "VSS" | "AVSS" | "VSST" => Some("VSS"),
        _ => None,
    }
}

fn pins_of(chip: &Chip) -> Vec<Map<String, Value>> {
    let re_r = Regex::new(r"^R([A-Z])(\d)$").unwrap();
    let re_gp = Regex::new(r"^(G)P(\d)$").unwrap();
    let mut pins = Vec::new();
    for (i, names) in chip.pins.iter().enumerate() {
        let number = i as i64 + 1;
        let mut pin = Map::new();
        pin.insert("number".into(), json!(number));
        let mut functions: Vec<String> = Vec::new();
        let mut port: Option<(String, i64, String)> = None;
        for n in names {
            let m = re_r.captures(n).or_else(|| re_gp.captures(n));
            if let (Some(m), true) = (&m, port.is_none()) {
                let digit: i64 = m[2].parse().unwrap_or(0);
                port = Some((if n.starts_with('R') { m[1].to_string() } else { "GP".to_string() }, digit, n.clone()));
            } else if let Some(rail) = power_rail(&n.to_uppercase()) {
                pin.insert("name".into(), json!(rail));
                pin.insert("power".into(), json!(true));
                if rail != n.to_uppercase() {
                    functions.push(n.to_uppercase());
                }
            } else {
                functions.push(rename(&n.to_uppercase()));
            }
        }
        if let Some((p, bit, name)) = port {
            pin.insert("name".into(), json!(name));
            pin.insert("port".into(), json!(p));
            pin.insert("bit".into(), json!(bit));
            if functions.iter().any(|f| f == "MCLR") && functions.iter().any(|f| f == "VPP") {
                pin.insert("input_only".into(), json!(true));
            }
        } else if !pin.contains_key("name") {
            pin.insert("name".into(), json!(functions.first().cloned().unwrap_or_else(|| format!("PIN{number}"))));
        }
        if !functions.is_empty() {
            pin.insert("functions".into(), json!(functions));
        }
        pins.push(pin);
    }
    pins
}

fn compact(value: i64, mask: i64) -> i64 {
    let mut out = 0;
    let mut i = 0;
    for b in 0..16 {
        if mask >> b & 1 == 1 {
            out |= (value >> b & 1) << i;
            i += 1;
        }
    }
    out
}

fn config_field(f: N, start: i64) -> Value {
    let width_default = (1i64 << num(attr(f, "nzwidth"), 1)) - 1;
    let mask = num(attr(f, "mask"), width_default);
    let bits: Vec<i64> = (0..16).filter(|i| mask >> i & 1 == 1).collect();
    let mut width = 1usize;
    while width < bits.len() && bits[width] == bits[0] + width as i64 {
        width += 1;
    }
    let re = Regex::new(r"==\s*(0x[0-9a-fA-F]+|\d+)").unwrap();
    let mut names = Map::new();
    let mut values: BTreeMap<i64, String> = BTreeMap::new();
    let mut set_order: Vec<i64> = Vec::new();
    for s in children(f, "DCRFieldSemantic") {
        let cname = attr(s, "cname").unwrap_or("");
        let when = attr(s, "when").unwrap_or("");
        let Some(m) = re.captures(when) else { continue };
        if cname.is_empty() {
            continue;
        }
        let v = compact(parse_int(&m[1]).unwrap_or(0), mask);
        names.insert(cname.to_string(), json!(v.to_string()));
        let desc = attr(s, "desc").unwrap_or("");
        if !values.contains_key(&v) {
            set_order.push(v);
        }
        values.insert(v, if desc.is_empty() { cname.to_string() } else { desc.to_string() });
    }
    for v in 0..(1i64 << bits.len()) {
        values.entry(v).or_insert_with(|| "sin descripcion en el EDC".to_string());
    }
    let name = attr(f, "cname").filter(|s| !s.is_empty()).or_else(|| attr(f, "name")).unwrap_or("");
    let mut field = Map::new();
    field.insert("name".into(), json!(name));
    field.insert("lsb".into(), json!(start + bits.first().copied().unwrap_or(0)));
    field.insert("width".into(), json!(width));
    if bits.len() > width {
        field.insert("extra_bits".into(), json!(bits[width..].iter().map(|b| start + b).collect::<Vec<_>>()));
    }
    field.insert("names".into(), Value::Object(names));
    let mut vals = Map::new();
    for (k, v) in values {
        vals.insert(k.to_string(), json!(v));
    }
    field.insert("values".into(), Value::Object(vals));
    Value::Object(field)
}

fn config_of(chip: &Chip) -> Value {
    let mut words = Vec::new();
    for d in &chip.config {
        let mut fields = Vec::new();
        if let Some(mode) = descend(*d, "DCRMode").first() {
            // los campos ocultos (Reserved, BG: calibración) ocupan sus bits pero no se ofrecen; un solo modo: el del datasheet
            for (f, start) in positions(*mode, "DCRFieldDef") {
                if attr(f, "ishidden") != Some("true") && attr(f, "name") != Some("Reserved") {
                    fields.push(config_field(f, start));
                }
            }
        }
        let has_default = attr(*d, "default").is_some_and(|s| !s.is_empty());
        let address = if has_default { num(attr(*d, "_addr"), 0) } else { 0 };
        words.push(json!({
            "name": attr(*d, "name"),
            "address": format!("0x{address:04X}"),
            "default": format!("0x{:04X}", num(attr(*d, "default"), 0x3FFF) & 0x3FFF),
            "fields": fields,
        }));
    }
    let mut ids = Vec::new();
    for (start, end) in &chip.userid {
        for (i, a) in (*start..*end).enumerate() {
            ids.push(json!({"name": format!("IDLOC{i}"), "address": format!("0x{a:04X}"), "mask": "0x7F"}));
        }
    }
    let base = Path::new(&chip.origin).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    json!({
        "schema_version": 3,
        "source": format!("EDC del DFP ({base}), edc/{}.PIC", chip.name),
        "word_bits": if chip.baseline { 12 } else { 14 },
        "space": if chip.baseline { json!({"start": format!("0x{:04X}", chip.words), "end": "0x0FFF", "note": "solo accesible durante la programacion; la palabra de configuracion esta en 0xFFF"}) } else { json!({"start": "0x2000", "end": "0x3FFF", "note": "solo accesible durante la programacion"}) },
        "id_locations": ids,
        "words": words,
    })
}

/// Un periférico: nombre, tipo, descripción, página, registros y los extras que no estén vacíos.
fn peripheral(name: &str, kind: &str, desc: &str, registers: Vec<String>, extra: Vec<(&str, Value)>) -> Value {
    let mut d = Map::new();
    d.insert("name".into(), json!(name));
    d.insert("kind".into(), json!(kind));
    d.insert("description".into(), json!(desc));
    d.insert("page".into(), json!(1));
    d.insert("registers".into(), json!(registers));
    for (k, v) in extra {
        let empty = v.is_null() || v.as_array().is_some_and(|a| a.is_empty()) || v.as_object().is_some_and(|o| o.is_empty());
        if !empty {
            d.insert(k.to_string(), v);
        }
    }
    Value::Object(d)
}

fn peripherals_of(regs: &HashMap<String, Reg>, pins: &[Map<String, Value>]) -> (Vec<Value>, Map<String, Value>, Vec<String>) {
    let has = |n: &str| regs.contains_key(n);
    let bit = |n: &str| regs.values().any(|r| r.bits.iter().any(|b| b.as_deref() == Some(n)));
    let mut free: BTreeSet<String> = BTreeSet::new();
    for p in pins {
        if let Some(fs) = p.get("functions").and_then(|f| f.as_array()) {
            for f in fs {
                free.insert(f.as_str().unwrap().to_string());
            }
        }
    }
    let mut out: Vec<Value> = Vec::new();
    let mut counts: Map<String, Value> = Map::new();
    // `toma` quita de las funciones libres las que cumplen el patrón (completo) y las devuelve ordenadas
    let take = |free: &mut BTreeSet<String>, pattern: &str| -> Vec<String> {
        let re = Regex::new(&format!("^(?:{pattern})$")).unwrap();
        let taken: Vec<String> = free.iter().filter(|f| re.is_match(f)).cloned().collect();
        for t in &taken {
            free.remove(t);
        }
        taken
    };
    let synonyms = |n: &str| match n {
        "T0IF" => "TMR0IF".to_string(),
        "T0IE" => "TMR0IE".to_string(),
        other => other.to_string(),
    };
    let interrupt = |flag: &str, enable: &str| -> Vec<Value> {
        let f = if bit(flag) { flag.to_string() } else { synonyms(flag) };
        let e = if bit(enable) { enable.to_string() } else { synonyms(enable) };
        if bit(&f) && bit(&e) {
            vec![json!({"flag": f, "enable": e})]
        } else {
            vec![]
        }
    };
    let pins_of_fns = |list: Vec<String>, direction: &dyn Fn(&str) -> String, extra: Option<(&str, Value)>| -> Value {
        Value::Array(
            list.iter()
                .map(|f| {
                    let mut m = Map::new();
                    m.insert("function".into(), json!(f));
                    m.insert("direction".into(), json!(direction(f)));
                    if let Some((k, v)) = &extra {
                        m.insert(k.to_string(), v.clone());
                    }
                    Value::Object(m)
                })
                .collect(),
        )
    };
    let fixed = |d: &'static str| move |_: &str| d.to_string();
    let table = |pairs: &'static [(&'static str, &'static str)]| {
        move |f: &str| pairs.iter().find(|(k, _)| *k == f).map(|(_, v)| v.to_string()).unwrap_or_else(|| "io".to_string())
    };
    let reg = |names: &[&str]| -> Vec<String> { names.iter().filter(|n| has(n)).map(|n| n.to_string()).collect() };
    let en = |n: &str| if bit(n) { json!([n]) } else { json!([]) };

    out.push(peripheral(
        "TIMER0",
        "timer",
        "Temporizador/contador de 8 bits con preescalador",
        reg(&["TMR0", "OPTION_REG"]),
        vec![("bits", json!(8)), ("interrupts", json!(interrupt("T0IF", "T0IE"))), ("pins", pins_of_fns(take(&mut free, "T0CKI"), &fixed("in"), Some(("claimed_by", json!([])))))],
    ));
    counts.insert("timers_8bit".into(), json!(1));
    if has("T1CON") {
        let dir1 = table(&[("T1CKI", "in"), ("T1OSI", "in"), ("T1OSO", "out"), ("T1G", "in")]);
        out.push(peripheral(
            "TIMER1",
            "timer",
            "Temporizador/contador de 16 bits con oscilador propio",
            reg(&["TMR1L", "TMR1H", "T1CON"]),
            vec![("bits", json!(16)), ("enable", en("TMR1ON")), ("interrupts", json!(interrupt("TMR1IF", "TMR1IE"))), ("pins", pins_of_fns(take(&mut free, "T1CKI|T1OSI|T1OSO|T1G"), &dir1, None))],
        ));
        counts.insert("timers_16bit".into(), json!(1));
    }
    if has("T2CON") {
        out.push(peripheral(
            "TIMER2",
            "timer",
            "Temporizador de 8 bits con registro de periodo",
            reg(&["TMR2", "T2CON", "PR2"]),
            vec![("bits", json!(8)), ("enable", en("TMR2ON")), ("interrupts", json!(interrupt("TMR2IF", "TMR2IE")))],
        ));
        let n = counts["timers_8bit"].as_i64().unwrap_or(0) + 1;
        counts.insert("timers_8bit".into(), json!(n));
    }
    if has("ADCON0") {
        let channels = take(&mut free, r"AN\d+");
        let refs = take(&mut free, r"VREF[+-]");
        let adc_bits = if has("ADRESL") || has("ADRESH") { 10 } else { 8 };
        let n_channels = channels.len() as i64;
        out.push(peripheral(
            "ADC",
            "analog",
            "Convertidor analogico-digital",
            reg(&["ADCON0", "ADCON1", "ADRESH", "ADRESL", "ANSEL", "ANSELH"]),
            vec![("bits", json!(adc_bits)), ("enable", en("ADON")), ("interrupts", json!(interrupt("ADIF", "ADIE"))), ("pins", pins_of_fns([channels, refs].concat(), &fixed("analog"), None))],
        ));
        counts.insert("adc_channels".into(), json!(n_channels));
        counts.insert("adc_bits".into(), json!(adc_bits));
    }
    if has("CMCON") || has("CM1CON0") {
        let regs_cmp = reg(&["CMCON", "CMCON0", "CMCON1", "CM1CON0", "CM2CON0", "CM2CON1", "SRCON"]);
        let cmp_pins = take(&mut free, r"C\d*(?:IN|OUT)[+-]?\w*[+-]?|CIN[+-]|COUT|CMP\d");
        let enable: Vec<&str> = ["C1ON", "C2ON"].into_iter().filter(|b| bit(b)).collect();
        let extras = if !has("ADCON0") { take(&mut free, r"AN\d+") } else { vec![] };
        let cmp_set: BTreeSet<String> = cmp_pins.iter().cloned().collect();
        let dir = move |f: &str| {
            if cmp_set.contains(f) {
                if f.ends_with("OUT") || f.starts_with("CMP") { "out".to_string() } else { "analog".to_string() }
            } else {
                "analog".to_string()
            }
        };
        let mut ints = interrupt("CMIF", "CMIE");
        if ints.is_empty() {
            ints = interrupt("C1IF", "C1IE");
        }
        let n = if !enable.is_empty() { enable.len() as i64 } else if has("CMCON") && bit("C2OUT") { 2 } else { 1 };
        out.push(peripheral(
            "COMPARATORS",
            "analog",
            "Comparadores analogicos",
            regs_cmp,
            vec![("enable", json!(enable)), ("interrupts", json!(ints)), ("pins", pins_of_fns([cmp_pins, extras].concat(), &dir, None))],
        ));
        counts.insert("comparators".into(), json!(n));
    }
    if has("VRCON") || free.contains("CVREF") {
        out.push(peripheral("VREF", "analog", "Referencia de tension", reg(&["VRCON"]), vec![("enable", en("VREN")), ("pins", pins_of_fns(take(&mut free, r"C?VREF"), &fixed("analog"), None))]));
    }
    if has("EECON1") {
        out.push(peripheral(
            "EEPROM",
            "memory",
            "Memoria de datos EEPROM",
            reg(&["EEDATA", "EEDAT", "EEADR", "EEDATH", "EEADRH", "EECON1", "EECON2"]),
            vec![("interrupts", json!(interrupt("EEIF", "EEIE")))],
        ));
    }
    let uses_timers = |out: &Vec<Value>| -> Vec<&'static str> { ["TIMER1", "TIMER2"].into_iter().filter(|n| out.iter().any(|o| o["name"] == *n)).collect() };
    if has("CCP1CON") {
        let uses = uses_timers(&out);
        let eccp = has("PWM1CON") || has("ECCPAS");
        let name = if eccp { "ECCP" } else { "CCP1" };
        let ccp_pins = take(&mut free, r"CCP1|P1[A-D]");
        let dir = table(&[("CCP1", "io")]);
        out.push(peripheral(
            name,
            "ccp",
            &format!("Captura/comparacion/PWM{}", if eccp { " mejorado" } else { "" }),
            reg(&["CCP1CON", "CCPR1L", "CCPR1H", "PWM1CON", "ECCPAS", "PSTRCON"]),
            vec![("interrupts", json!(interrupt("CCP1IF", "CCP1IE"))), ("pins", pins_of_fns(ccp_pins, &dir, None)), ("uses", json!(uses))],
        ));
        counts.insert(if eccp { "eccp" } else { "ccp" }.into(), json!(1));
    }
    if has("CCP2CON") {
        let uses = uses_timers(&out);
        out.push(peripheral(
            "CCP2",
            "ccp",
            "Captura/comparacion/PWM",
            reg(&["CCP2CON", "CCPR2L", "CCPR2H"]),
            vec![("interrupts", json!(interrupt("CCP2IF", "CCP2IE"))), ("pins", pins_of_fns(take(&mut free, "CCP2"), &fixed("io"), None)), ("uses", json!(uses))],
        ));
        let n = counts.get("ccp").and_then(|v| v.as_i64()).unwrap_or(0) + 1;
        counts.insert("ccp".into(), json!(n));
    }
    if has("TXSTA") {
        let enhanced = has("BAUDCTL");
        let mut ints = interrupt("RCIF", "RCIE");
        ints.extend(interrupt("TXIF", "TXIE"));
        let dir = table(&[("TX", "out"), ("RX", "in")]);
        out.push(peripheral(
            if enhanced { "EUSART" } else { "USART" },
            "serial",
            &format!("Transmisor/receptor serie {}", if enhanced { "EUSART" } else { "USART" }),
            reg(&["TXSTA", "RCSTA", "BAUDCTL", "SPBRG", "SPBRGH", "TXREG", "RCREG"]),
            vec![("enable", en("SPEN")), ("interrupts", json!(ints)), ("pins", pins_of_fns(take(&mut free, "TX|RX|CK|DT"), &dir, None))],
        ));
        counts.insert(if enhanced { "eusart" } else { "usart" }.into(), json!(1));
    }
    if has("SSPCON") {
        let mut ints = interrupt("SSPIF", "SSPIE");
        ints.extend(interrupt("BCLIF", "BCLIE"));
        let dir = table(&[("SDI", "in"), ("SDO", "out"), ("SS", "in")]);
        out.push(peripheral(
            "MSSP",
            "serial",
            "Puerto serie sincrono (SPI o I2C)",
            reg(&["SSPCON", "SSPCON2", "SSPSTAT", "SSPBUF", "SSPADD", "SSPMSK"]),
            vec![("enable", en("SSPEN")), ("interrupts", json!(ints)), ("pins", pins_of_fns(take(&mut free, "SCK|SDI|SDO|SS|SCL|SDA"), &dir, None)), ("modes", json!(["SPI", "I2C"]))],
        ));
        counts.insert("mssp".into(), json!(1));
    }
    if has("PCON") && bit("ULPWUE") && free.contains("ULPWU") {
        out.push(peripheral(
            "ULPWU",
            "system",
            "Despertar de ultra bajo consumo",
            reg(&["PCON"]),
            vec![("enable", json!(["ULPWUE"])), ("interrupts", json!(interrupt("ULPWUIF", "ULPWUIE"))), ("pins", pins_of_fns(take(&mut free, "ULPWU"), &fixed("analog"), None))],
        ));
    }
    let dir = table(&[("OSC1", "in"), ("OSC2", "out"), ("CLKIN", "in"), ("CLKOUT", "out")]);
    out.push(peripheral(
        "OSCILLATOR",
        "system",
        "Oscilador y reloj",
        reg(&["OSCCON", "OSCTUNE", "PCON", "OSCCAL"]),
        vec![("interrupts", json!(interrupt("OSFIF", "OSFIE"))), ("pins", pins_of_fns(take(&mut free, r"OSC[12]|CLKIN|CLKOUT"), &dir, None))],
    ));
    out.push(peripheral("EXT_INT", "interrupt", "Interrupcion externa", reg(&["INTCON", "OPTION_REG"]), vec![("interrupts", json!(interrupt("INTF", "INTE"))), ("pins", pins_of_fns(take(&mut free, "INT"), &fixed("in"), None))]));
    let change = if bit("RBIF") { Some(("RBIF", "RBIE")) } else if bit("GPIF") { Some(("GPIF", "GPIE")) } else { None };
    if let Some((flag, enable)) = change {
        out.push(peripheral("PORT_CHANGE", "interrupt", "Interrupcion por cambio en el puerto", reg(&["INTCON", "IOCB", "IOC", "WPUB", "WPU", "OPTION_REG"]), vec![("interrupts", json!(interrupt(flag, enable)))]));
    }
    out.push(peripheral("WDT", "system", "Temporizador perro guardian", reg(&["WDTCON", "OPTION_REG"]), vec![("enable", en("SWDTEN"))]));
    out.push(peripheral("PROGRAMMING", "system", "Programacion serie y reset", vec![], vec![("pins", pins_of_fns(take(&mut free, r"MCLR|VPP|PGM|PGC|PGD|ICSP(?:CLK|DAT)"), &fixed("in"), None))]));
    let mut warnings = Vec::new();
    if !free.is_empty() {
        let list: Vec<String> = free.iter().cloned().collect();
        warnings.push(format!("funciones de pin sin periferico conocido, se agrupan en OTHER: {list:?}"));
        out.push(peripheral("OTHER", "system", "Funciones de pin sin clasificar (revisar a mano)", vec![], vec![("pins", pins_of_fns(list, &fixed("io"), None))]));
    }
    (out, counts, warnings)
}

fn oscillator(chip: &Chip, regs: &HashMap<String, Reg>, pins: &[Map<String, Value>], cfg: &Value) -> Option<Value> {
    if regs.contains_key("OSCCON") {
        return None;
    }
    // los nombres de FOSC, en el orden del EDC
    let mut names: Vec<String> = Vec::new();
    for w in cfg["words"].as_array().into_iter().flatten() {
        for c in w["fields"].as_array().into_iter().flatten() {
            if c["name"] == "FOSC" {
                names = c["names"].as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
            }
        }
    }
    let internal: Vec<&String> = names.iter().filter(|n| ["INTRCIO", "INTOSCIO", "INTRC_NOCLKOUT"].contains(&n.as_str())).collect();
    if internal.is_empty() {
        return None;
    }
    let pin = |f: &str| -> Option<String> {
        pins.iter().find(|p| p.get("functions").and_then(|x| x.as_array()).is_some_and(|a| a.iter().any(|v| v == f))).and_then(|p| p["name"].as_str().map(|s| s.to_string()))
    };
    let (osc1, osc2, clkout) = (pin("OSC1"), pin("OSC2"), pin("CLKOUT"));
    let external = |mode: &str, fosc: &str, sources: Vec<&str>, lo: i64, hi: i64, uses: Vec<(&Option<String>, &str)>| -> Value {
        let pins: Vec<Value> = uses.into_iter().filter_map(|(p, f)| p.as_ref().map(|p| json!([p, f]))).collect();
        json!({"mode": mode, "fosc": fosc, "sources": sources, "min_hz": lo, "max_hz": hi, "pins": pins})
    };
    let has = |n: &str| names.iter().any(|x| x == n);
    let mut modes = Vec::new();
    for (mode, lo, hi) in [("LP", 1, 200000), ("XT", 100000, 4000000), ("HS", 1000000, 20000000)] {
        if has(mode) {
            modes.push(external(mode, mode, vec!["Crystal", "Resonator"], lo, hi, vec![(&osc1, "OSC1"), (&osc2, "OSC2")]));
        }
    }
    if has("EC") {
        modes.push(external("EC", "EC", vec!["External"], 1, 20000000, vec![(&osc1, "CLKIN")]));
    }
    let rc = names.iter().find(|n| n.starts_with("EXTRC") && n.ends_with("IO")).cloned();
    if let Some(rc) = &rc {
        modes.push(external("RC", rc, vec!["RC"], 1, 20000000, vec![(&osc1, "OSC1")]));
    }
    // la variante del mismo modo con CLKOUT en la pata OSC2 (INTRCCLK junto a INTRCIO, EXTRCCLK junto a EXTRCIO)
    let mut output = Vec::new();
    if let Some(clkout) = &clkout {
        let with_clkout = |prefix: &str| names.iter().find(|n| n.starts_with(prefix) && (n.ends_with("CLK") || n.ends_with("CLKOUT")) && !n.ends_with("NOCLKOUT")).cloned();
        if let Some(on) = with_clkout("INT") {
            output.push(json!({"mode": "INTOSC", "off": internal[0], "on": on, "pin": [clkout, "CLKOUT"]}));
        }
        if let (Some(rc), Some(on)) = (&rc, with_clkout("EXTRC")) {
            output.push(json!({"mode": "RC", "off": rc, "on": on, "pin": [clkout, "CLKOUT"]}));
        }
    }
    // calibración de fábrica: el PIC guarda la constante como RETLW en la última palabra de programa y el arranque la carga en OSCCAL
    let mut internal_obj = Map::new();
    internal_obj.insert("fosc".into(), json!(internal[0]));
    internal_obj.insert("reset_hz".into(), json!(4000000));
    internal_obj.insert("reset_ircf".into(), json!(6));
    internal_obj.insert("frequencies".into(), json!([{"hz": 4000000, "ircf": 6}]));
    let hex = |s: &str| i64::from_str_radix(s.trim_start_matches("0x"), 16).ok();
    if chip.ini.get("OSCHOW").is_some_and(|v| v.to_uppercase() == "RETLW") {
        if let (Some(osccal), Some(rom)) = (chip.ini.get("OSCCAL").and_then(|s| hex(s)), chip.ini.get("ROMSIZE").and_then(|s| hex(s))) {
            internal_obj.insert("calibration".into(), json!({"how": "retlw", "register": "OSCCAL", "address": format!("0x{osccal:02X}"), "word": format!("0x{:03X}", rom - 1)}));
        }
    }
    Some(json!({
        "schema_version": 1,
        "sources": [format!("EDC del DFP ({}.PIC): valores de FOSC. Sin OSCCON: el oscilador interno es de 4 MHz fijos (se calibra con OSCCAL). Los limites de frecuencia de cada modo son los tipicos de la gama; confirmalos con el datasheet.", chip.name)],
        "internal": Value::Object(internal_obj),
        "modes": modes,
        "clock_output": output,
    }))
}

/// Genera el Device Pack de un PIC a partir del texto de su EDC. `origin` es el archivo del que sale (se cita su nombre) e `ini` el `.ini` de XC8.
pub fn build(edc_xml: &str, origin: &str, ini: BTreeMap<String, String>) -> Result<BuiltPack, String> {
    let doc = Document::parse_with_options(edc_xml, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }).map_err(|e| format!("EDC no valido: {e}"))?;
    let mut chip = chip::read(&doc, origin)?;
    chip.ini = ini;
    let (mut regs, mut order, covered) = regs_of(&chip);
    let (banks, size, sfr, own, common) = data_zones(&chip);
    let pins = pins_of(&chip);
    let gpio_port = pins.iter().any(|p| p.get("port").is_some_and(|v| v == "GP"));
    let (per, counts, warnings) = peripherals_of(&regs, &pins);
    let mut gpr_ranges: Vec<Value> = Vec::new();
    let mut ram = 0;
    for b in 0..banks {
        for (i, f) in own.get(&b).cloned().unwrap_or_default() {
            gpr_ranges.push(json!({"start": hex3(i), "end": hex3(f - 1)}));
            ram += f - i;
        }
    }
    let hex_of = |v: &Value, k: &str| i64::from_str_radix(v[k].as_str().unwrap().trim_start_matches("0x"), 16).unwrap();
    let mut covered_addr: BTreeSet<i64> = BTreeSet::new();
    for r in &sfr {
        covered_addr.extend(hex_of(r, "start")..=hex_of(r, "end"));
    }
    for g in &gpr_ranges {
        covered_addr.extend(hex_of(g, "start")..=hex_of(g, "end"));
    }
    if let Some((b, e, mirrors)) = &common {
        for m in mirrors {
            covered_addr.extend(*m..*m + (e - b));
        }
    }
    // sin zona comun, la RAM que se repite en otro banco no es un hueco: se declara aparte
    let mut mirrored = Vec::new();
    if common.is_none() {
        for g in chip.gprs.iter().filter(|g| g.shadow.is_some_and(|s| !s.is_empty())) {
            mirrored.push(json!({"start": hex3(g.begin), "end": hex3(g.end - 1)}));
            covered_addr.extend(g.begin..g.end);
        }
    }
    let mut holes = Vec::new();
    for b in 0..banks {
        let base = b * size;
        let mut a = base;
        while a < base + size {
            if !covered_addr.contains(&a) {
                let start = a;
                while a < base + size && !covered_addr.contains(&a) {
                    a += 1;
                }
                holes.push(json!({"start": hex3(start), "end": hex3(a - 1)}));
            } else {
                a += 1;
            }
        }
    }
    let status = regs.get("STATUS").ok_or_else(|| format!("{}: el EDC no define STATUS", chip.name))?;
    let select: Vec<&str> = ["RP0", "RP1"].into_iter().filter(|b| status.bits.iter().any(|x| x.as_deref() == Some(b))).collect();
    let common_json = match &common {
        // baseline: un solo banco y sin zona comun; el rango es el de la RAM de usuario
        None if chip.baseline => {
            let (a, b) = (gpr_ranges.first().map(|g| hex_of(g, "start")).unwrap_or(0), gpr_ranges.last().map(|g| hex_of(g, "end")).unwrap_or(0));
            json!({"start": hex3(a), "end": hex3(b), "mirrors": []})
        }
        Some((b, e, mirrors)) => json!({"start": hex3(*b), "end": hex3(e - 1), "mirrors": mirrors.iter().map(|m| hex3(*m)).collect::<Vec<_>>()}),
        // sin zona comun (PIC16F873A): el compilador pone su bloque en 70h-7Fh del banco 0 y reserva F0h-FFh en el 1
        None => json!({"start": "0x070", "end": "0x07F", "mirrors": []}),
    };
    let src = format!("EDC del DFP ({}.PIC)", chip.name);
    // baseline: el reset empieza en la ultima palabra (que lleva el MOVLW del OSCCAL) y no hay interrupciones: el vector de interrupcion es el mismo
    let program_json = if chip.baseline {
        let last = hex3(chip.words - 1);
        json!({"words": chip.words, "word_bits": 12, "reset_vector": last, "interrupt_vector": last, "stack_levels": chip.stack, "source": src})
    } else {
        json!({"words": chip.words, "word_bits": 14, "reset_vector": "0x0000", "interrupt_vector": "0x0004", "stack_levels": chip.stack, "source": src})
    };
    let memory = json!({
        "schema_version": 2,
        "program": program_json,
        "data": {
            "banks": banks, "bank_size": size, "sfr": sfr, "unimplemented": holes,
            "bank_select": {"register": "STATUS", "bits": select},
            "gpr": gpr_ranges,
            "mirrored": mirrored,
            "common": common_json,
            "ram_bytes": ram, "source": src,
        },
        "eeprom": {"bytes": chip.eeprom},
    });
    // las direcciones de las zonas SFR sin registro
    let mut unimpl = Vec::new();
    for r in &sfr {
        for a in hex_of(r, "start")..=hex_of(r, "end") {
            if !covered.contains_key(&a) {
                unimpl.push(json!(hex3(a)));
            }
        }
    }
    let mut reg_list = Vec::new();
    if chip.baseline {
        // TRIS y OPTION no estan en el espacio de datos del baseline (son instrucciones): se ven en direcciones ocultas, 0x40 + f para `TRIS f` y 0x42 para OPTION
        for (name, addr, bits) in [
            ("OPTION_REG", 0x42, ["PS0", "PS1", "PS2", "PSA", "T0SE", "T0CS", "GPPU", "GPWU"].map(Some).to_vec()),
            ("TRISIO", 0x46, vec![Some("TRISIO0"), Some("TRISIO1"), Some("TRISIO2"), Some("TRISIO3"), None, None, None, None]),
        ] {
            regs.insert(name.into(), Reg { name: name.into(), addresses: vec![addr], bits: bits.into_iter().map(|b| b.map(String::from)).collect(), por: "1111 1111".into() });
            order.push(name.into());
        }
    }
    // un nombre de bit nombra un solo bit: si el EDC lo repite en otro registro (SEG0 en el LCD, PH0 en el PWM) queda en el primero
    let mut bit_names = HashSet::new();
    for n in &order {
        let r = &regs[n];
        let mut item = Map::new();
        item.insert("name".into(), json!(r.name));
        item.insert("addresses".into(), json!(r.addresses.iter().map(|a| hex3(*a)).collect::<Vec<_>>()));
        let bits: Vec<Option<&String>> = r.bits.iter().map(|b| b.as_ref().filter(|b| bit_names.insert((*b).clone()))).collect();
        item.insert("bits".into(), json!(bits));
        item.insert("por".into(), json!(r.por));
        item.insert("page".into(), json!(1));
        if n == "INDF" || n == "EECON2" {
            item.insert("physical".into(), json!(false));
        }
        reg_list.push(Value::Object(item));
    }
    let registers = json!({
        "schema_version": 1,
        "source": format!("EDC del DFP ({}.PIC); `page` no viene en el EDC y vale 1", chip.name),
        "unimplemented": unimpl,
        "registers": reg_list,
    });
    let io = pins.iter().filter(|p| p.contains_key("port") && !p.contains_key("input_only")).count();
    let mut counts_json = Map::new();
    if chip.eeprom != 0 {
        counts_json.insert("eeprom_bytes".into(), json!(chip.eeprom));
    }
    for (k, v) in &counts {
        if v.as_i64() != Some(0) {
            counts_json.insert(k.clone(), v.clone());
        }
    }
    let group = Regex::new(r"PIC(\d+)").unwrap().captures(&chip.name).map(|m| m[1].to_string()).unwrap_or_default();
    let base = Path::new(origin).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let device = json!({
        "schema_version": 1,
        "name": chip.name,
        "vendor": "Microchip",
        "family": if chip.baseline { format!("PIC{group} baseline (PIC12)") } else { format!("PIC{group} mid-range (PIC14)") },
        "cpu": {"core": if chip.baseline { "baseline12" } else { "pic14" }, "data_bits": 8, "instruction_bits": if chip.baseline { 12 } else { 14 }, "instruction_count": if chip.baseline { 33 } else { 35 }, "max_clock_hz": 20000000, "clocks_per_instruction": 4,
                "default_clock_hz": 4000000, "vdd_min_uv": 2000000, "vdd_max_uv": 5500000},
        "io_pins": io,
        "peripherals": Value::Object(counts_json),
        "pyxpic": {"support_level": "experimental", "max_int_bits": 32},
        "sources": [
            format!("EDC del DFP de Microchip: {base} (edc/{}.PIC)", chip.name),
            "Generado por devices/pack_from_dfp.py. El EDC no trae paginas del datasheet, frecuencia maxima ni tension de alimentacion: max_clock_hz (20 MHz), default_clock_hz (4 MHz) y vdd_min_uv/vdd_max_uv son los tipicos de la gama y hay que confirmarlos con el datasheet del chip. peripherals.json se dedujo de los registros.",
        ],
    });
    let package = format!("{}{}", if pins.len() <= 28 { "PDIP" } else { "PKG" }, pins.len());
    let pins_json = json!({"schema_version": 1, "packages": [{"name": package, "pin_count": pins.len(), "source": format!("EDC del DFP ({}.PIC, PinList): numeracion en el orden del EDC; comprueba el encapsulado con el datasheet", chip.name), "pins": pins}]});
    let peripherals = json!({"schema_version": 1, "source": format!("deducido de los registros y pines del EDC de {} (sin paginas del datasheet)", chip.name), "peripherals": per});
    let cfg = config_of(&chip);
    let osc = oscillator(&chip, &regs, &pins, &cfg);
    let mut files = vec![
        ("device.json".to_string(), device),
        ("memory.json".to_string(), memory),
        ("pins.json".to_string(), pins_json),
        ("config.json".to_string(), cfg),
        ("registers.json".to_string(), registers),
        ("peripherals.json".to_string(), peripherals),
    ];
    if let Some(osc) = osc {
        files.push(("oscillator.json".to_string(), osc));
    }
    Ok(BuiltPack { files, gpio_port, warnings })
}
