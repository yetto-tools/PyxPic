//! Referencia externa: MPLAB X SIM mediante `mdb` (el depurador de línea de comandos). Genera el guion, lee la evidencia que `mdb` imprime y la compara con el estado del
//! simulador tras el mismo número de instrucciones. Sin `mdb` el resultado es `UNSUPPORTED`; una evidencia de `mdb` ejecutada en otro equipo se aporta como archivo y se
//! identifica (versión del IDE, DFP, SHA-256 del HEX). Se localiza con `MDB` o en el `PATH`.

use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, PartialEq)]
pub enum Availability {
    Available(PathBuf),
    Missing(String),
}

pub fn locate() -> Availability {
    locate_exe(&std::env::var("MDB").unwrap_or_else(|_| "mdb".into()))
}

pub fn locate_exe(exe: &str) -> Availability {
    // sin entrada estándar: si `mdb` abre su consola interactiva, termina al leer el fin de archivo
    match Command::new(exe).arg("--version").stdin(std::process::Stdio::null()).output() {
        Ok(_) => Availability::Available(PathBuf::from(exe)),
        Err(e) => Availability::Missing(format!("no se pudo ejecutar `{exe}`: {e} (MPLAB X no está instalado o `mdb` no está en el PATH; se puede definir MDB)")),
    }
}

/// Una fase del guion: `stimuli` (líneas de `write pin RA0 low`...), `steps` instrucciones y los registros a leer.
#[derive(Clone, Debug)]
pub struct Phase {
    pub label: String,
    pub stimuli: Vec<String>,
    pub steps: u32,
    pub registers: Vec<u16>,
}

pub fn script(device: &str, mhz: u32, hex: &str, phases: &[Phase]) -> String {
    let mut s = format!("device {device}\nhwtool sim\nset oscillator.frequency {mhz}\nprogram {hex}\nreset MCLR\n");
    for p in phases {
        s += &format!("echo === {}\n", p.label);
        for st in &p.stimuli {
            s += &format!("{st}\n");
        }
        s += &format!("stepi {}\n", p.steps);
        for r in &p.registers {
            s += &format!("x /1xb {r:#x}\n");
        }
    }
    s + "quit\n"
}

/// Lo que `mdb` imprimió en cada fase: el nombre y los bytes leídos, en orden.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub label: String,
    pub bytes: Vec<u8>,
}

/// Lee la salida de `mdb`: `/*=== etiqueta*/` abre una fase (las demás anotaciones se ignoran) y cada línea de un solo byte hexadecimal (`3f   `) es una lectura de `x /1xb`.
pub fn parse_evidence(text: &str) -> Result<Vec<Section>, String> {
    let mut out: Vec<Section> = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("/*").and_then(|r| r.strip_suffix("*/")) {
            // `echo === fase` abre una fase; cualquier otro `echo` es una anotación de lo que sigue
            if let Some(label) = rest.strip_prefix("===") {
                out.push(Section { label: label.trim().to_string(), bytes: Vec::new() });
            }
        } else if l.len() == 2 && l.chars().all(|c| c.is_ascii_hexdigit()) {
            let s = out.last_mut().ok_or("una lectura antes de la primera etiqueta")?;
            s.bytes.push(u8::from_str_radix(l, 16).unwrap());
        }
    }
    if out.is_empty() {
        return Err("la evidencia no trae ninguna fase".into());
    }
    Ok(out)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mismatch {
    pub phase: String,
    pub index: usize,
    pub expected: u8,
    pub got: u8,
}

/// La primera diferencia entre lo que dijo `mdb` y lo que dio el simulador (fase por fase, byte por byte).
pub fn first_mismatch(reference: &[Section], got: &[Section]) -> Result<Option<Mismatch>, String> {
    if reference.len() != got.len() || reference.iter().zip(got).any(|(a, b)| a.label != b.label || a.bytes.len() != b.bytes.len()) {
        return Err("la evidencia y el resultado del simulador no tienen las mismas fases y lecturas".into());
    }
    for (a, b) in reference.iter().zip(got) {
        if let Some(i) = a.bytes.iter().zip(&b.bytes).position(|(x, y)| x != y) {
            return Ok(Some(Mismatch { phase: a.label.clone(), index: i, expected: a.bytes[i], got: b.bytes[i] }));
        }
    }
    Ok(None)
}

// ---------------------------------------------------------------------------------------------------------------------------------------------------------------------
// El caso del PIC16F887: ALU, SFR, Timer0 sin y con interrupción. El programa está escrito a mano en palabras (sin compilador) para que el HEX sea el mismo byte a byte en
// cualquier equipo y su SHA-256 identifique la evidencia.

use std::time::{Duration, Instant};

use pyxpic_sim::{Fill, System};

use crate::c23::Device;
use crate::hex::{sha256_hex, write_hex};

pub const CASE_ID: &str = "N4-mdb-pic16f887-nucleo";
/// Las palabras del programa (dirección de palabra, valor): vector de reinicio, ISR en 0x0004, programa principal y los dos registros de configuración.
pub fn case_words() -> Vec<(u32, u16)> {
    let code: [(u32, u16); 25] = [
        (0x00, 0x2807), // GOTO 0x07
        (0x04, 0x110B), // ISR: BCF INTCON,2 (T0IF)
        (0x05, 0x0AA1), //      INCF 0x21,F (cuenta de interrupciones)
        (0x06, 0x0009), //      RETFIE
        (0x07, 0x3005), // MOVLW 5
        (0x08, 0x00A0), // MOVWF 0x20
        (0x09, 0x3003), // MOVLW 3
        (0x0A, 0x0720), // ADDWF 0x20,W        W = 8
        (0x0B, 0x00A2), // MOVWF 0x22
        (0x0C, 0x3009), // MOVLW 9
        (0x0D, 0x0222), // SUBWF 0x22,W        W = 8 - 9 = 0xFF, C = 0
        (0x0E, 0x00A3), // MOVWF 0x23
        (0x0F, 0x1683), // BSF STATUS,RP0
        (0x10, 0x3080), // MOVLW 0x80          OPTION_REG: RBPU = 1, Timer0 interno, prescaler 1:2
        (0x11, 0x0081), // MOVWF OPTION_REG
        (0x12, 0x1283), // BCF STATUS,RP0
        (0x13, 0x3020), // MOVLW 0x20          INTCON: T0IE = 1, GIE = 0
        (0x14, 0x008B), // MOVWF INTCON
        (0x15, 0x30C8), // MOVLW 200
        (0x16, 0x00A4), // MOVWF 0x24
        (0x17, 0x0BA4), // DECFSZ 0x24,F
        (0x18, 0x2817), // GOTO 0x17
        (0x19, 0x178B), // BSF INTCON,GIE      T0IF ya está levantada: la interrupción entra aquí
        (0x1A, 0x0000), // NOP
        (0x1B, 0x281A), // GOTO 0x1A
    ];
    code.iter().copied().chain([(0x2007, 0x20F4), (0x2008, 0x3EFF)]).collect()
}

pub fn case_hex() -> String {
    write_hex(&case_words())
}

/// Las fases: cada una avanza `steps` instrucciones y lee estos registros (direcciones planas): 0x20 0x21 0x22 0x23 0x24 variables, 0x01 TMR0, 0x03 STATUS, 0x0B INTCON, 0x81 OPTION_REG.
pub fn case_phases() -> Vec<Phase> {
    let regs = vec![0x20, 0x21, 0x22, 0x23, 0x24, 0x01, 0x03, 0x0B, 0x81];
    [
        ("ALU (9 instrucciones)", 9),
        ("Timer0 configurado (6 instrucciones)", 6),
        ("espera con T0IF aun baja (100 instrucciones)", 100),
        ("T0IF levantada, antes de GIE (300 instrucciones)", 300),
        ("primeras interrupciones (1000 instrucciones)", 1000),
        ("régimen (3000 instrucciones)", 3000),
    ]
    .iter()
    .map(|(l, n)| Phase { label: l.to_string(), stimuli: vec![], steps: *n, registers: regs.clone() })
    .collect()
}

/// Lo que el simulador de PyxPic da en las mismas fases: se avanza instrucción a instrucción (`step`: una instrucción, o la entrada a la interrupción con ella).
pub fn sim_sections(dev: &Device, words: &[(u32, u16)], phases: &[Phase]) -> Result<Vec<Section>, String> {
    let mut sys = System::new_with(&dev.pack, &dev.sim, Some(&dev.el), Fill::Zero)?;
    sys.realistic_startup = false;
    sys.load_words(words.iter().copied());
    sys.reset(pyxpic_sim::ResetKind::Mclr, Fill::Zero);
    let mut out = Vec::new();
    for p in phases {
        for _ in 0..p.steps {
            sys.step();
        }
        out.push(Section { label: p.label.clone(), bytes: p.registers.iter().map(|r| sys.bus.peek(*r)).collect() });
    }
    Ok(out)
}

/// Quién produjo la evidencia: se guarda junto a la salida de `mdb` (`clave=valor`, una por línea).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Meta {
    pub hex_sha256: String,
    pub mplab_x: String,
    pub dfp: String,
    pub tool: String,
    pub commit: String,
}

impl Meta {
    pub fn render(&self) -> String {
        format!("hex_sha256={}\nmplab_x={}\ndfp={}\ntool={}\ncommit={}\n", self.hex_sha256, self.mplab_x, self.dfp, self.tool, self.commit)
    }

    pub fn parse(text: &str) -> Result<Meta, String> {
        let mut m = Meta::default();
        for l in text.lines().filter(|l| !l.trim().is_empty()) {
            let (k, v) = l.split_once('=').ok_or(format!("línea sin `=`: {l}"))?;
            let slot = match k.trim() {
                "hex_sha256" => &mut m.hex_sha256,
                "mplab_x" => &mut m.mplab_x,
                "dfp" => &mut m.dfp,
                "tool" => &mut m.tool,
                "commit" => &mut m.commit,
                other => return Err(format!("clave desconocida `{other}`")),
            };
            *slot = v.trim().to_string();
        }
        if m.hex_sha256.is_empty() || m.mplab_x.is_empty() || m.dfp.is_empty() {
            return Err("faltan hex_sha256, mplab_x o dfp: sin ellos la evidencia no es reproducible".into());
        }
        Ok(m)
    }
}

/// La versión de MPLAB X que sale de la ruta de `mdb` (`.../MPLABX/v6.35/...`), o `None`.
pub fn version_from_path(path: &str) -> Option<String> {
    path.replace('\\', "/").split('/').find(|c| c.len() > 2 && c.starts_with('v') && c[1..].chars().all(|x| x.is_ascii_digit() || x == '.') && c.contains('.')).map(String::from)
}

#[derive(Clone, Debug, PartialEq)]
pub enum RunError {
    Missing(String),
    Failed(String),
}

/// El guion del caso para este HEX (ruta con `/`).
pub fn case_script(hex_path: &str) -> String {
    script("PIC16F887", 4, hex_path, &case_phases())
}

/// Ejecuta el caso en `mdb` de verdad, con un plazo (el depurador no debe quedarse esperando). Devuelve la salida cruda y los metadatos.
pub fn run_case(exe: &str, workdir: &Path, timeout: Duration, dfp: &str) -> Result<(String, Meta), RunError> {
    let path = match locate_exe(exe) {
        Availability::Available(p) => p,
        Availability::Missing(why) => return Err(RunError::Missing(why)),
    };
    std::fs::create_dir_all(workdir).map_err(|e| RunError::Failed(format!("{}: {e}", workdir.display())))?;
    let hex = case_hex();
    let (hex_path, script_path) = (workdir.join("pic16f887-nucleo.hex"), workdir.join("pic16f887-nucleo.mdb"));
    std::fs::write(&hex_path, &hex).map_err(|e| RunError::Failed(e.to_string()))?;
    std::fs::write(&script_path, case_script(&hex_path.display().to_string().replace('\\', "/"))).map_err(|e| RunError::Failed(e.to_string()))?;
    let out_path = workdir.join("mdb-salida.txt");
    let out_file = std::fs::File::create(&out_path).map_err(|e| RunError::Failed(e.to_string()))?;
    let mut child = Command::new(&path)
        .arg(&script_path)
        .stdin(std::process::Stdio::null())
        .stdout(out_file.try_clone().map_err(|e| RunError::Failed(e.to_string()))?)
        .stderr(out_file)
        .spawn()
        .map_err(|e| RunError::Failed(format!("no se pudo lanzar mdb: {e}")))?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| RunError::Failed(e.to_string()))? {
            Some(s) => break s,
            None if started.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(RunError::Failed(format!("mdb no terminó en {} s: se detuvo", timeout.as_secs())));
            }
            None => std::thread::sleep(Duration::from_millis(100)),
        }
    };
    let raw = std::fs::read_to_string(&out_path).map_err(|e| RunError::Failed(e.to_string()))?;
    if !status.success() {
        return Err(RunError::Failed(format!("mdb terminó con {status}: {}", raw.trim())));
    }
    let tool = path.display().to_string();
    let meta =
        Meta {
            hex_sha256: sha256_hex(hex.as_bytes()), mplab_x: version_from_path(&tool).unwrap_or_else(|| "no identificada (ruta sin versión)".into()), dfp: dfp.into(), tool, commit: String::new()
        };
    Ok((raw, meta))
}

/// Compara una evidencia (salida de `mdb` y metadatos) con el simulador.
pub fn compare_evidence(dev: &Device, raw: &str, meta: &Meta) -> (crate::Status, String) {
    use crate::Status;
    let expected_sha = sha256_hex(case_hex().as_bytes());
    if meta.hex_sha256 != expected_sha {
        return (Status::Inconclusive, format!("la evidencia es de otro HEX ({} y el caso actual es {expected_sha}): no es comparable", meta.hex_sha256));
    }
    let reference = match parse_evidence(raw) {
        Ok(r) => r,
        Err(e) => return (Status::Fail, format!("la salida de mdb no se pudo leer: {e}")),
    };
    let got = match sim_sections(dev, &case_words(), &case_phases()) {
        Ok(g) => g,
        Err(e) => return (Status::Fail, format!("el simulador no pudo ejecutar el caso: {e}")),
    };
    let names = ["0x20", "0x21", "0x22", "0x23", "0x24", "TMR0", "STATUS", "INTCON", "OPTION_REG"];
    match first_mismatch(&reference, &got) {
        Err(e) => (Status::Fail, format!("salida de mdb incompleta: {e}")),
        Ok(None) => (Status::Pass, format!("{} fases y {} lecturas coinciden con MPLAB X {} (DFP {})", got.len(), got.iter().map(|s| s.bytes.len()).sum::<usize>(), meta.mplab_x, meta.dfp)),
        Ok(Some(m)) => (
            Status::Fail,
            format!(
                "primera diferencia en «{}», {}: MPLAB X {:#04x}, PyxPic {:#04x} (MPLAB X {}, DFP {})",
                m.phase,
                names.get(m.index).copied().unwrap_or("?"),
                m.expected,
                m.got,
                meta.mplab_x,
                meta.dfp
            ),
        ),
    }
}
