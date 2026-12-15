//! Frontend del compilador PyxPic (solo corre en el host).
//!
//! Lee fuente con sintaxis Python, valida el subconjunto estatico y tipado de
//! PyxPic y produce un `Program` tipado para el IR. No hay ni habra interprete
//! ni VM de Python en el MCU (ver docs/spec/00_PRINCIPIOS_NO_INTERPRETE.md).

pub mod adc;
pub mod ast;
pub mod basic;
pub mod bits;
pub mod check;
pub mod clock;
pub mod comparator;
pub mod diag;
pub mod eeprom;
pub mod i2c;
pub mod lexer;
pub mod parser;
pub mod pragma;
pub mod pwm;
pub mod regs;
pub mod runtime;
pub mod spi;
pub mod target;
pub mod text;
pub mod timer;
pub mod types;
pub mod uart;
pub mod units;

pub use adc::{AdcCall, AdcClock, AdcConfig, AdcOp};
pub use bits::BitsOp;
pub use check::{time_unit, DelayUnit, PinDecl, Program};
pub use clock::{ClockKind, ClockOutput, ClockSettings, ClockSource, OscillatorMode, OscillatorProfile, PllProfile, SwitchProfile, Toggle};
pub use comparator::{CmpId, CmpRef, CompCall, CompOp, CvrefOp};
pub use diag::{Diagnostic, Diagnostics, Severity, Span};
pub use eeprom::{EepromCall, EepromOp};
pub use i2c::{I2cCall, I2cOp, I2cStart};
pub use pwm::{PwmCall, PwmId, PwmOp, PwmTiming};
pub use regs::{RegCall, RegOp};
pub use runtime::{pow2_exp, routine_for, RtKind};
pub use spi::{SpiCall, SpiOp, SpiStart};
pub use target::{PinClaim, PinInfo, RegInfo, TargetProfile};
pub use text::{TextCall, TextOp};
pub use timer::{TimerCall, TimerId, TimerOp, TimerStart};
pub use types::Type;
pub use uart::{format_uint, FmtPart, UartBrg, UartCall, UartOp, UartStart};

pub struct Analysis {
    /// `Some` solo si no hubo errores.
    pub program: Option<Program>,
    pub diagnostics: Diagnostics,
}

/// Dispositivo declarado con `from pyxpic.device import PIC16F887`, sin analizar el resto del programa.
/// Sirve para elegir el Device Pack antes de la comprobacion completa.
pub fn declared_device(source: &str) -> Option<String> {
    let mut d = Diagnostics::default();
    if let Some((name, _)) = pragma::scan(source, &mut d).device {
        return Some(name);
    }
    let module = parser::parse(source, &mut d);
    module.items.iter().find_map(|it| match it {
        ast::Item::Import { module, names, .. } if module == "pyxpic.device" => names.first().map(|n| n.name.clone()),
        _ => None,
    })
}

/// `true` si el programa declara su reloj (`CLOCK: ...` o `CLOCK_HZ`): en ese caso el perfil de proyecto no lo cambia.
pub fn declares_clock(source: &str) -> bool {
    let mut d = Diagnostics::default();
    let module = parser::parse(source, &mut d);
    module.items.iter().any(|it| matches!(it, ast::Item::Var(v) if v.name.name == "CLOCK" || v.name.name == "CLOCK_HZ"))
}

/// Valida la declaracion de reloj de un perfil de proyecto (`Crystal 20MHz`) con las mismas reglas que el fuente. El error trae
/// los diagnosticos ya formateados.
pub fn parse_clock(text: &str, target: &TargetProfile) -> Result<ClockSource, String> {
    // `Crystal 20MHz`, `Internal`, `Crystal 8MHz HS`: la fuente, su frecuencia y, si hace falta, OSC_MODE
    let mut parts = text.split_whitespace();
    let mut line = format!("CLOCK: {}\n", parts.next().unwrap_or(""));
    if let Some(f) = parts.next() {
        line.push_str(&format!("FREQUENCY: {f}\n"));
    }
    if let Some(m) = parts.next() {
        line.push_str(&format!("OSC_MODE: {m}\n"));
    }
    let mut t = target.clone();
    t.project_clock = None;
    let res = analyze(&line, &t);
    match res.program.and_then(|p| p.clock_source) {
        Some(c) => Ok(c),
        None => {
            let shown = res.diagnostics.render(&line, "pyxpic.toml (clock)");
            Err(if shown.trim().is_empty() { format!("'{text}' no es una declaracion de reloj: Internal, Internal 8MHz o Crystal 16MHz") } else { shown })
        }
    }
}

/// Diagnosticos del verificador que, sobre un AST incompleto, pueden ser falsos porque dependen de una declaracion que el parser descarto: nombre o
/// funcion no definidos, asignar a lo no declarado, `global` de lo no declarado y el inicio (`start`) del ADC o la UART que estaba en codigo descartado.
const DEPEND_ON_DROPPED_CODE: &[&str] = &["PYP2043", "PYP2022", "PYP2020", "PYP2023", "PYP2171", "PYP2181", "PYP2150"];

/// El lenguaje de un programa: Python (`.py`) o PyxPic BASIC (`.bas`). Los dos producen el mismo AST y comparten todo lo demas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Python,
    Basic,
}

impl Language {
    /// Por la extension del archivo: `.bas` es BASIC; cualquier otra cosa, Python.
    pub fn from_path(path: &str) -> Language {
        if std::path::Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("bas")) {
            Language::Basic
        } else {
            Language::Python
        }
    }
}

pub fn declared_device_in(lang: Language, source: &str) -> Option<String> {
    match lang {
        Language::Python => declared_device(source),
        Language::Basic => basic::declared_device(source),
    }
}

pub fn declares_clock_in(lang: Language, source: &str) -> bool {
    match lang {
        Language::Python => declares_clock(source),
        Language::Basic => basic::declares_clock(source),
    }
}

pub fn analyze_in(lang: Language, source: &str, target: &TargetProfile) -> Analysis {
    match lang {
        Language::Python => analyze(source, target),
        Language::Basic => {
            let mut d = Diagnostics::default();
            // BASIC: leer el programa es sintaxis; traducirlo (nombres, variables, comandos) y comprobarlo ya es semantica
            let module = basic::to_module(source, &mut d, target);
            d.phase = diag::Phase::Semantic;
            analyze_parsed(source, module, d, target)
        }
    }
}

pub fn analyze(source: &str, target: &TargetProfile) -> Analysis {
    let mut d = Diagnostics { phase: diag::Phase::Syntax, ..Default::default() };
    let module = parser::parse(source, &mut d);
    d.phase = diag::Phase::Semantic;
    analyze_parsed(source, module, d, target)
}

/// Lo que sigue al parser, comun a los dos lenguajes: la comprobacion de tipos y la construccion del `Program`.
fn analyze_parsed(source: &str, mut module: ast::Module, mut d: Diagnostics, target: &TargetProfile) -> Analysis {
    for it in &mut module.items {
        if let ast::Item::Func(f) = it {
            if let Some(a) = &mut f.asm {
                a.first_line = 1 + source[..a.offset.min(source.len())].matches('\n').count();
            }
        }
    }
    // `#pragma device` vale lo mismo que el import (o `DEVICE`) puesto en la primera linea; repetir el mismo PIC no es un error
    let pragmas = pragma::scan(source, &mut d);
    if let Some((name, span)) = pragmas.device {
        let same = module.items.iter().any(|it| matches!(it, ast::Item::Import { module, names, .. } if module == "pyxpic.device" && names.len() == 1 && names[0].name.eq_ignore_ascii_case(&name)));
        if !same {
            let names = vec![ast::Ident { name, span }];
            module.items.insert(0, ast::Item::Import { span, module: "pyxpic.device".into(), names });
        }
    }
    // Con errores de sintaxis no hay programa, pero se siguen comprobando los tipos de lo que el parser si leyo (la recuperacion descarta la
    // linea rota y su bloque): asi se ven los dos tipos de error a la vez. Los diagnosticos que dependen de lo que falta (un nombre o una
    // funcion cuya definicion era la linea rota) se descartan: serian falsos.
    if d.has_errors() {
        let mut partial = Diagnostics::default();
        check::check(&module, target, &mut partial);
        d.items.extend(partial.items.into_iter().filter(|x| x.severity == Severity::Error && !DEPEND_ON_DROPPED_CODE.contains(&x.code)));
        return Analysis { program: None, diagnostics: d };
    }
    let c = check::check(&module, target, &mut d);
    let program = (!d.has_errors()).then_some(Program {
        module,
        info: c.info,
        globals: c.globals,
        functions: c.functions,
        pins: c.pins,
        device: c.device,
        clock_hz: c.clock_hz,
        clock_defaulted: c.clock_defaulted,
        clock_source: c.clock_source,
        timer_calls: c.timer_calls,
        reg_calls: c.reg_calls,
        bits_calls: c.bits_calls,
        roms: c.roms,
        rom_gets: c.rom_gets,
        arrays: c.arrays,
        array_inits: c.array_inits,
        array_gets: c.array_gets,
        adc_calls: c.adc_calls,
        adc_config: c.adc_config,
        pwm_calls: c.pwm_calls,
        eeprom_calls: c.eeprom_calls,
        i2c_calls: c.i2c_calls,
        spi_calls: c.spi_calls,
        comp_calls: c.comp_calls,
        stack_use: c.stack_use,
        uart_calls: c.uart_calls,
        uart_fmt: c.uart_fmt,
        fixed_ops: c.fixed_ops,
        timer_ticks: c.timer_ticks,
        text_calls: c.text_calls,
    });
    Analysis { program, diagnostics: d }
}
