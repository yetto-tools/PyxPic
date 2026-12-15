//! `build` y `check` para PIC18 (docs/plan-pic18.md, fase E): la configuración, el reloj de la CPU y el `.hex`. Solo el PIC18F2550.

use pyxpic_device::{ConfigField, DevicePack};
use pyxpic_frontend::ClockKind;

/// Lo que se programa si el programa no pide otra cosa: la memoria borrada deja el watchdog y la programación en baja tensión encendidos.
const DEFAULTS: [(&str, &str); 2] = [("WDT", "OFF"), ("LVP", "OFF")];
const PLL_INPUT_HZ: u64 = 4_000_000;
const PLL_HZ: u64 = 96_000_000;

#[derive(Debug)]
pub struct Build {
    pub compiled: pyxpic_pic18::Compiled,
    /// (dirección en bytes, valor) de cada byte de configuración.
    pub config: Vec<(u32, u8)>,
    /// Reloj de la CPU; `None` si el reloj es externo y no se declaró su frecuencia.
    pub cpu_hz: Option<u64>,
}

/// El campo `name` y su valor en las palabras a programar.
fn field<'a>(pack: &'a DevicePack, words: &[(u32, u16)], name: &str) -> Result<(&'a ConfigField, u64), String> {
    let found = pack.config.words.iter().find_map(|w| w.fields.iter().find(|f| f.name == name).map(|f| (w.address.0, f)));
    let (address, f) = found.ok_or_else(|| format!("el Device Pack de {} no tiene el ajuste {name}", pack.device.name))?;
    let word = words.iter().find(|w| w.0 == address).map(|w| w.1).ok_or_else(|| format!("el Device Pack no programa la palabra de {name}"))?;
    let value = f.positions().enumerate().fold(0, |v, (k, at)| v | (u64::from(word >> at & 1) << k));
    Ok((f, value))
}

fn name_of(f: &ConfigField, value: u64) -> Option<&str> {
    f.names.iter().find(|(_, v)| v.parse() == Ok(value)).map(|(n, _)| n.as_str())
}

/// El reloj de la CPU según `FOSC`, `PLLDIV` y `CPUDIV` (DS39632E figura 2-1). `source_hz`: la frecuencia del cristal o del reloj
/// externo; `internal_hz`: la del oscilador interno.
fn cpu_clock(pack: &DevicePack, words: &[(u32, u16)], source_hz: Option<u64>, internal_hz: u64) -> Result<Option<u64>, String> {
    let (fosc, value) = field(pack, words, "FOSC")?;
    let mode = name_of(fosc, value).ok_or_else(|| format!("FOSC = {value} no es un modo de oscilador de este dispositivo"))?;
    if mode.starts_with("INTOSC") {
        return Ok(Some(internal_hz));
    }
    let Some(source) = source_hz else { return Ok(None) };
    let pll = mode.contains("PLL");
    if pll {
        let (plldiv, value) = field(pack, words, "PLLDIV")?;
        let n: u64 = name_of(plldiv, value).and_then(|n| n.parse().ok()).ok_or("el Device Pack no dice cuánto divide PLLDIV")?;
        if source != PLL_INPUT_HZ * n {
            let wanted = if source % PLL_INPUT_HZ == 0 { format!("#pragma config PLLDIV = {}", source / PLL_INPUT_HZ) } else { "un cristal múltiplo de 4 MHz".into() };
            return Err(format!("FOSC = {mode}: la PLL necesita 4 MHz a su entrada y {source} Hz con PLLDIV = {n} no los dan; usa {wanted}"));
        }
    }
    // "[Primary Oscillator Src: /1][96 MHz PLL Src: /2]": el primer divisor sin PLL, el segundo con ella
    let (cpudiv, value) = field(pack, words, "CPUDIV")?;
    let divisor: u64 = cpudiv
        .values
        .get(&value.to_string())
        .and_then(|d| d.split("Src: /").nth(if pll { 2 } else { 1 }))
        .and_then(|d| d.split(']').next()?.parse().ok())
        .ok_or("el Device Pack no dice cuánto divide CPUDIV")?;
    Ok(Some(if pll { PLL_HZ } else { source } / divisor))
}

/// `settings`: los de `#pragma config`, `--config`, el perfil y `CLOCK`, en ese orden de prioridad ya resuelto.
pub fn compile(module: &pyxpic_ir::ir::Module, pack: &DevicePack, settings: &[(String, String)]) -> Result<Build, String> {
    let name = &pack.device.name;
    if !name.eq_ignore_ascii_case("PIC18F2550") || !pyxpic_pic18::is_supported(&pack.device.cpu.core, &pack.registers) {
        return Err(format!("PyxPic todavía no compila {name}: de la familia PIC18 solo el PIC18F2550. Para este PIC usa C o ensamblador con XC8"));
    }
    let mut words = pack.config.build_words();
    for (n, v) in DEFAULTS {
        pack.config.apply(&mut words, n, v)?;
    }
    if !settings.iter().any(|(n, _)| n == "FOSC") {
        pack.config.apply(&mut words, "FOSC", "INTOSCIO_EC")?;
    }
    let mut seen = std::collections::BTreeSet::new();
    for (n, v) in settings {
        if !seen.insert(n) {
            return Err(format!("--config {n} se indica dos veces"));
        }
        pack.config.apply(&mut words, n, v)?;
    }
    let (xinst, value) = field(pack, &words, "XINST")?;
    if name_of(xinst, value) != Some("OFF") {
        return Err("PyxPic no genera el juego extendido de instrucciones: usa #pragma config XINST = OFF".into());
    }

    let internal = module.clock_source.as_ref().filter(|c| c.kind == ClockKind::Internal);
    let declared = module.clock_hz.filter(|_| !module.clock_defaulted).map(u64::from);
    let reset_hz = u64::from(pack.device.cpu.default_clock_hz);
    let internal_hz = internal.map_or(reset_hz, |c| u64::from(c.hz));
    let cpu_hz = cpu_clock(pack, &words, declared, internal_hz)?;
    let (fosc, value) = field(pack, &words, "FOSC")?;
    if internal.is_none() && name_of(fosc, value).is_some_and(|m| m.starts_with("INTOSC")) && declared.is_some_and(|hz| hz != reset_hz) {
        return Err(format!("el oscilador interno arranca a {reset_hz} Hz: para otra frecuencia declara 'CLOCK: Internal' y 'FREQUENCY'"));
    }

    let opts = pyxpic_pic18::Options {
        device: name.clone(),
        program_words: pack.memory.program.words,
        ram_bytes: u16::try_from(pack.memory.data.ram_bytes).map_err(|_| "la RAM del pack no cabe en el espacio de datos")?,
        registers: pack.registers.clone(),
        fcy: cpu_hz.map(|hz| (hz / u64::from(pack.device.cpu.clocks_per_instruction)) as u32),
        osccon: internal.and_then(|c| c.ircf).map(|ircf| ircf << 4),
    };
    let compiled = pyxpic_pic18::compile(module, &opts).map_err(|e| e.to_string())?;
    let config = words.iter().map(|&(a, w)| (a, w as u8)).collect();
    Ok(Build { compiled, config, cpu_hz })
}

fn record(out: &mut String, address: u16, kind: u8, data: &[u8]) {
    let mut bytes = vec![data.len() as u8, (address >> 8) as u8, address as u8, kind];
    bytes.extend_from_slice(data);
    bytes.push(bytes.iter().fold(0u8, |s, &b| s.wrapping_add(b)).wrapping_neg());
    out.push(':');
    bytes.iter().for_each(|b| out.push_str(&format!("{b:02X}")));
    out.push('\n');
}

/// Intel HEX con direcciones en bytes: el programa en 0 y cada byte de configuración en la suya (300000h...).
pub fn intel_hex(program: &[u8], config: &[(u32, u8)]) -> String {
    let mut out = String::new();
    let mut high = 0;
    let chunks = program.chunks(16).enumerate().map(|(i, c)| ((i * 16) as u32, c.to_vec()));
    for (address, data) in chunks.chain(config.iter().map(|&(a, v)| (a, vec![v]))) {
        if address >> 16 != high {
            high = address >> 16;
            record(&mut out, 0, 4, &(high as u16).to_be_bytes());
        }
        record(&mut out, address as u16, 0, &data);
    }
    record(&mut out, 0, 1, &[]);
    out
}
