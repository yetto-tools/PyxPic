//! Generador de codigo PIC14: IR tipada -> instrucciones nativas (ABI en docs/abi-pic14.md).
//!
//! Enteros de 8, 16 y 32 bits y bool. Los datos usan toda la RAM de proposito general del dispositivo
//! (primero el banco 0); el codigo corre en el banco 0 y cada acceso a otro banco lo selecciona y lo restaura
//! (`lower_banks`). Sin multiplicacion/division ni
//! desplazamientos por variable (necesitan rutinas de runtime) ni u32/i32. Programas de hasta
//! 2048 palabras (no se maneja PCLATH). Todo corre en el host; el MCU ejecuta solo instrucciones nativas.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;

use pyxpic_frontend::timer::{GateSource, TimerSource};
use pyxpic_ir::ir::{
    AdcCall, AdcOp, BinOp, BitsOp, CmpOp, CmpRef, CompCall, CompOp, CvrefOp, DelayUnit, EepromCall, EepromOp, Function, I2cCall, I2cOp, Module, Operand, Pin, Place, PwmCall, PwmOp, RegCall, RegOp,
    SpiCall, SpiOp, Terminator, TimerCall, TimerId, TimerOp, TimerStart, Type, UartCall, UartOp, UnaryOp,
};

use crate::asm::{assemble_fragment_with, AsmError, FragItem};
use crate::debuginfo::{DebugFunction, DebugInfo, DebugVariable, LineRange, VariableKind};
use crate::hex::Image;
use crate::isa::{
    disassemble,
    Dest::{F, W},
    Inst,
    Inst::*,
};
use crate::overlay;
use crate::samples::{BLINK_CONFIG1, BLINK_CONFIG2, CONFIG1, CONFIG2};

// ---- registros y zonas de memoria (DS40001291H p.27-28; reparto en docs/abi-pic14.md) ----------
const STATUS: u8 = 0x03;
const PCLATH: u8 = 0x0A;
const PCL: u8 = 0x02;
const BIT_C: u8 = 0;
const BIT_Z: u8 = 2;
const BIT_RP0: u8 = 5;
const BIT_RP1: u8 = 6;
const BIT_IRP: u8 = 7;
/// Bloque de 16 bytes de la ABI dentro de la zona comun (visible en todos los bancos): contexto de la ISR, temporales y retorno de 16 bits.
/// Empieza en `Options::abi_base` (70h en los PIC16 de 4 bancos; 20h en el PIC12F675, donde toda la RAM es comun). Desplazamientos:
const W_TEMP: u8 = 0;
const STATUS_TEMP: u8 = 1;
const PCLATH_TEMP: u8 = 2;
/// FSR de la interrupcion (solo si la interrupcion usa arreglos); FSR esta en 04h en todos los bancos.
const FSR_TEMP: u8 = 3;
const FSR: u8 = 0x04;
const INDF: u8 = 0x00;
const SCRATCH_MAIN: u8 = 4; // 4 bytes
const SCRATCH_ISR: u8 = 8; // 4 bytes
const RETV_MAIN: u8 = 12;
const RETV_ISR: u8 = 13;
/// Tamano del bloque de la ABI.
pub const ABI_BYTES: u16 = 16;
const PAGE_WORDS: usize = 2048;
/// PORTA..PORTE estan en 05h-09h (banco 0) y TRISA..TRISE en 85h-89h (banco 1): mismo desplazamiento de 7 bits. ANSEL y ANSELH salen del Device Pack.

/// (registro de 7 bits de PORTx/TRISx, bit) de un pin; puertos A-E y el GPIO de los PIC12F6xx (`GP`, que el Device Pack llama `G`: GPIO=05h, TRISIO=85h).
fn port_reg(p: &Pin) -> Result<(u8, u8), CodegenError> {
    if p.port == 'G' && p.bit <= 7 {
        return Ok((0x05, p.bit));
    }
    if !('A'..='E').contains(&p.port) || p.bit > 7 {
        return unsupported(format!("el pin {} (el backend solo maneja los puertos A a E y GP, bits 0-7)", p.name));
    }
    Ok((0x05 + (p.port as u8 - b'A'), p.bit))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodegenError {
    NoMain,
    Unsupported(String),
    /// `block` es 0 si no alcanza el total; si no, el tamaño del bloque contiguo (un arreglo o una variable) que no cabe en ningun banco.
    OutOfRam {
        needed: usize,
        available: usize,
        block: usize,
    },
    TooLarge {
        words: usize,
    },
    /// Una funcion no cabe en una pagina de 2048 palabras: `CALL`/`GOTO` solo alcanzan 11 bits y no puede partirse.
    FunctionTooLarge {
        name: String,
        words: usize,
    },
    /// El dispositivo no es compatible con este backend o con el programa.
    Device(String),
    /// Errores del ensamblador de una funcion `@asm_function` (con la linea del fuente).
    Asm(Vec<AsmError>),
}

impl fmt::Display for CodegenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CodegenError::NoMain => f.write_str("falta la funcion 'main'"),
            CodegenError::Unsupported(s) => write!(f, "no soportado todavia por el backend PIC14: {s}"),
            CodegenError::OutOfRam { needed, available, block: 0 } => {
                write!(f, "la RAM del dispositivo no alcanza ({needed} bytes necesarios, {available} disponibles en todos los bancos)")
            }
            CodegenError::OutOfRam { needed, available, block } => {
                write!(
                    f,
                    "la RAM del dispositivo no alcanza: un bloque contiguo de {block} bytes no cabe en lo que queda de ningun banco ({needed} bytes necesarios, {available} disponibles en total)"
                )
            }
            CodegenError::Device(s) => f.write_str(s),
            CodegenError::Asm(errs) => {
                let lines: Vec<String> = errs.iter().map(|e| format!("linea {}:{}: error[{}]: {}", e.line, e.col, e.code, e.message)).collect();
                write!(f, "ensamblador en linea:\n  {}", lines.join("\n  "))
            }
            CodegenError::FunctionTooLarge { name, words } => write!(f, "la funcion '{name}' ocupa {words} palabras y no cabe en una pagina de {PAGE_WORDS}: dividela en funciones mas pequenas"),
            CodegenError::TooLarge { words } => write!(f, "el programa ocupa {words} palabras y no cabe en la memoria de programa del dispositivo"),
        }
    }
}

impl std::error::Error for CodegenError {}

fn unsupported<T>(msg: impl Into<String>) -> Result<T, CodegenError> {
    Err(CodegenError::Unsupported(msg.into()))
}

/// Parametros del dispositivo y de la salida (se rellenan desde el Device Pack).
#[derive(Clone, Debug)]
pub struct Options {
    /// Nombre del dispositivo (`PIC16F887`): el backend solo genera codigo para los que conoce.
    pub device: String,
    /// Palabras de la memoria de programa.
    pub program_words: u32,
    /// Rangos de RAM de proposito general que usa el compilador, (primera, ultima) direccion de 9 bits, sin la zona comun (70h-7Fh y sus espejos).
    /// El primero es el del banco 0 y se llena antes que los demas.
    pub ram: Vec<(u16, u16)>,
    /// Palabras de configuracion que se programan: (direccion, valor). Un PIC puede tener una o varias.
    pub config: Vec<(u32, u16)>,
    /// Relojes del oscilador por ciclo de instruccion (4 en PIC16): convierte tiempo en ciclos.
    pub clocks_per_cycle: u32,
    /// Mapa de registros del dispositivo (`registers.json` del Device Pack): el ensamblador en linea y los
    /// temporizadores los usan por nombre.
    pub registers: pyxpic_device::Registers,
    /// Pin de cada canal analogico `ANn` -> (puerto, bit), del Device Pack: el ADC pone su TRIS en entrada.
    pub analog_pins: BTreeMap<u8, (char, u8)>,
    /// Pines que son entrada de un comparador (`CIN+`, `C1IN-`...), del Device Pack: en los PIC cuyo comparador arranca encendido
    /// hay que apagarlo para usarlos como E/S digital aunque no tengan canal `ANn` (PIC16F630, PIC12F629).
    pub comparator_pins: BTreeSet<(char, u8)>,
    /// Direccion (7 bits) del primer byte del bloque de 16 bytes de la ABI, dentro de la zona comun: 0x70 salvo en los PIC cuya RAM es toda comun.
    pub abi_base: u8,
    /// Calibracion de fabrica del oscilador interno guardada como `RETLW` en la memoria de programa: (palabra del RETLW, direccion de datos de OSCCAL).
    /// El arranque la carga (`CALL palabra; MOVWF OSCCAL`) y el programa no puede usar esa palabra.
    pub osc_calibration: Option<(u16, u16)>,
    /// Zona comun (7 bits, inclusiva): sus bytes se leen igual desde todos los bancos y no necesitan cambio de banco.
    pub common: (u8, u8),
    /// Locales y temporales que no estan vivos a la vez comparten RAM (#26). Sin esto cada uno tiene su byte (para comparar).
    pub overlay: bool,
    /// Generar `Compiled::debug`. No cambia el codigo.
    pub debug: bool,
}

/// Registros del PIC16F887 (`devices/pic16f887/registers.json`, incluido en el binario) para los usos sin pack.
fn builtin_registers() -> pyxpic_device::Registers {
    pyxpic_device::Registers::parse(include_str!("../../../devices/pic16f887/registers.json")).expect("registers.json incluido es valido")
}

/// Canales analogicos del PIC16F887 (DS40001291H p.7); una prueba comprueba que coinciden con `pins.json`.
pub fn builtin_analog_pins() -> BTreeMap<u8, (char, u8)> {
    [
        (0, ('A', 0)),
        (1, ('A', 1)),
        (2, ('A', 2)),
        (3, ('A', 3)),
        (4, ('A', 5)),
        (5, ('E', 0)),
        (6, ('E', 1)),
        (7, ('E', 2)),
        (8, ('B', 2)),
        (9, ('B', 3)),
        (10, ('B', 1)),
        (11, ('B', 4)),
        (12, ('B', 0)),
        (13, ('B', 5)),
    ]
    .into_iter()
    .collect()
}

impl Default for Options {
    /// PIC16F887 con oscilador interno INTOSCIO, WDT apagado y MCLR interno (los valores de `blink_rd0`).
    /// Con un Device Pack, `pyxpic build --config` las elige por nombre (#33).
    fn default() -> Self {
        Options {
            device: "PIC16F887".into(),
            program_words: 8192,
            ram: vec![(0x20, 0x6F), (0xA0, 0xEF), (0x110, 0x16F), (0x190, 0x1EF)],
            config: vec![(CONFIG1, BLINK_CONFIG1), (CONFIG2, BLINK_CONFIG2)],
            clocks_per_cycle: 4,
            registers: builtin_registers(),
            analog_pins: builtin_analog_pins(),
            comparator_pins: BTreeSet::new(),
            abi_base: 0x70,
            osc_calibration: None,
            common: (0x70, 0x7F),
            overlay: true,
            debug: false,
        }
    }
}

/// `CMCON` con `CM<2:0> = 111`: comparadores apagados y RA0-RA3 digitales (PIC16F628A, DS40044G p.63-64).
const CMCON_COMPARATORS_OFF: u8 = 0x07;

/// `ADCON1` con `PCFG<3:0> = 0110`: todos los pines del ADC como E/S digital (PIC16F876A, DS39582C p.128).
const ADCON1_ALL_DIGITAL: u8 = 0x06;

/// Los PIC donde el codigo de la UART del SDK esta probado.
const UART_DEVICES: &[&str] = &["PIC16F887", "PIC16F628A", "PIC16F876A"];

/// `true` si el backend genera codigo para un PIC con el nucleo `core` (el `cpu.core` de su Device Pack): la gama media clasica. Lo propio
/// de cada chip (registros, RAM, pines, configuracion) sale del pack.
pub fn is_supported(core: &str) -> bool {
    core.eq_ignore_ascii_case("pic14")
}

/// Lo que el backend todavia no hace en `device`; `None` si no hay limites propios del dispositivo.
pub fn device_limits(device: &str) -> Option<&'static str> {
    if device.eq_ignore_ascii_case("PIC16F887") {
        None
    } else if UART_DEVICES.iter().any(|d| d.eq_ignore_ascii_case(device)) {
        Some("solo GPIO, esperas, registros, UART y el lenguaje (sin los demas perifericos del SDK)")
    } else {
        Some("solo GPIO, esperas, registros y el lenguaje (sin perifericos del SDK); no probado en hardware")
    }
}

#[derive(Debug, Clone)]
pub struct GlobalSym {
    pub name: String,
    pub addr: u16,
    pub ty: Type,
    /// Constante `Const`: se sustituye por su valor al compilar y no ocupa RAM (`addr` no es valido).
    pub is_const: bool,
}

/// Un arreglo de RAM ya ubicado: nombre, direccion del primer elemento (9 bits) y capacidad.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArraySym {
    pub name: String,
    pub addr: u16,
    pub len: usize,
}

/// El generador de baudios de la UART: lo pedido, lo que da y su configuracion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UartReport {
    pub baud: u32,
    pub achieved: f64,
    pub error_pct: f64,
    pub brgh: bool,
    pub brg16: bool,
    pub n: u16,
    pub fosc_hz: u32,
}

/// Una espera generada: lo pedido, los ciclos de instruccion emitidos y el tiempo real que dan.
#[derive(Debug, Clone)]
pub struct DelayReport {
    pub function: String,
    pub unit: DelayUnit,
    /// Cantidad pedida; `None` si es una variable.
    pub requested: Option<u64>,
    /// Constante: ciclos totales de la espera. Variable: ciclos por unidad.
    pub cycles: u64,
    /// Variable: ciclos fijos de entrada que se suman a `n` unidades (0 en constantes).
    pub fixed_cycles: u64,
    /// Duracion de un ciclo de instruccion en ns.
    pub cycle_ns: f64,
}

impl DelayReport {
    pub fn unit_ns(&self) -> f64 {
        match self.unit {
            DelayUnit::Cycles => self.cycle_ns,
            DelayUnit::Us => 1e3,
            DelayUnit::Ms => 1e6,
            DelayUnit::S => 1e9,
        }
    }
    pub fn requested_ns(&self) -> Option<f64> {
        self.requested.map(|n| n as f64 * self.unit_ns())
    }
    /// Constante: duracion total real. Variable: duracion real de una unidad.
    pub fn achieved_ns(&self) -> f64 {
        self.cycles as f64 * self.cycle_ns
    }
}

#[derive(Debug)]
pub struct Compiled {
    pub timing: Vec<DelayReport>,
    /// La velocidad que dio el generador de baudios de la UART (`UART.start`), si el programa la usa.
    pub uart: Option<UartReport>,
    pub image: Image,
    pub globals: Vec<GlobalSym>,
    pub arrays: Vec<ArraySym>,
    /// (nombre, direccion de palabra del punto de entrada).
    pub functions: Vec<(String, u32)>,
    pub listing: String,
    pub flash_words: usize,
    pub ram_bytes: usize,
    /// Los mismos bytes repartidos por banco.
    pub ram_by_bank: [usize; 4],
    /// Solo con `Options::debug`.
    pub debug: Option<DebugInfo>,
}

// ---- ensamblado con etiquetas ---------------------------------------------------------------
type Label = usize;

#[derive(Clone, Copy)]
enum Item {
    Inst(Inst),
    /// Depuracion, sin palabras: lo que sigue sale de (archivo, linea).
    Mark(u16, u32),
    /// Depuracion, sin palabras: los locales vivos a partir de aqui (indice en `Gen::live_sets`).
    Live(u32),
    /// Una instruccion sobre un dato de otro banco (1 a 3), con la direccion ya reducida a 7 bits; `lower_banks` le pone el cambio de banco.
    Data(u8, Inst),
    Goto(Label),
    Call(Label),
    Label(Label),
    Org(u32),
    /// Relleno antes de una tabla de `n` entradas: la primera va en `pc + 1` y las `n` deben caber en un bloque de 256 palabras
    /// (`ADDWF PCL,F` no propaga el acarreo al byte alto del PC).
    RomPad(u32),
    /// `MOVLW` con PC<12:8> de la primera entrada de la tabla (la direccion de la etiqueta + 1).
    HighOf(Label),
    /// Inicio de una funcion o rutina (modo de varias paginas: se coloca entera dentro de una pagina de 2048 palabras).
    FuncStart(Label),
    FuncEnd,
    /// Dos instrucciones `BCF`/`BSF PCLATH,4` y `PCLATH,3` con la pagina de la etiqueta (no tocan W).
    PageSet(Label),
    /// Lo mismo con la pagina del codigo que se esta ejecutando: restablece la invariante PCLATH<4:3> = pagina actual.
    PageHere,
}

#[derive(Default)]
struct Asm {
    items: Vec<Item>,
    names: Vec<String>,
}

impl Asm {
    fn label(&mut self, name: impl Into<String>) -> Label {
        self.names.push(name.into());
        self.names.len() - 1
    }
    fn i(&mut self, inst: Inst) {
        self.items.push(Item::Inst(inst));
    }
    fn place(&mut self, l: Label) {
        self.items.push(Item::Label(l));
    }
    fn goto(&mut self, l: Label) {
        self.items.push(Item::Goto(l));
    }
    fn call(&mut self, l: Label) {
        self.items.push(Item::Call(l));
    }
}

// ---- asignacion de memoria ----------------------------------------------------------------
fn size(ty: Type) -> Result<usize, CodegenError> {
    match ty {
        Type::Bool => Ok(1),
        Type::Int { bits: 8, .. } => Ok(1),
        Type::Int { bits: 16, .. } => Ok(2),
        Type::Int { bits: 24, .. } => Ok(3),
        Type::Int { bits: 32, .. } => Ok(4),
        Type::Void => Ok(0),
        other => unsupported(format!("el tipo {other} (solo 8, 16, 24 y 32 bits y bool)")),
    }
}

#[derive(Clone, Copy)]
enum B {
    Imm(u8),
    Reg(u16),
}

struct Alloc {
    /// 5 bytes de contadores para las esperas (solo si el programa las usa; solo contexto principal). Siempre en el banco 0: su duracion es exacta.
    delay_ws: u16,
    /// Bloque de trabajo de las rutinas de runtime de cada contexto (main, interrupcion): 0 si no las usa.
    rt: [u16; 2],
    /// Ancho en bytes del bloque de trabajo de cada contexto (2, 3 o 4): A, B y R miden lo mismo; el bloque ocupa `3 * ancho + 3` bytes.
    rt_w: [usize; 2],
    /// Los bytes 2 y 3 del valor de retorno de 24 o 32 bits de cada contexto (el byte 0 sale en W y el 1 en RETV): 0 si ninguna funcion lo devuelve.
    ret_hi: [u16; 2],
    globals: Vec<u16>,
    /// Direccion del primer elemento de cada arreglo de RAM.
    arrays: Vec<u16>,
    /// Los arreglos que alguna funcion viva usa (o tienen direccion fija, son persistentes o los nombra el ensamblador en linea); los demas no ocupan RAM.
    used_arrays: HashSet<usize>,
    locals: HashMap<usize, Vec<u16>>,
    temps: HashMap<usize, Vec<u16>>,
    used: usize,
    by_bank: [usize; 4],
}

/// Un bloque contiguo de RAM por ubicar; `bank0` si no puede estar en otro banco.
struct Block {
    len: usize,
    bank0: bool,
}

/// Ubica los bloques. Si todo cabe en el primer rango (banco 0) salen seguidos y en orden. Si no, primero los que exigen el banco 0 y despues
/// los demas, en orden, en el primer rango donde quepan enteros (un bloque no se parte entre bancos).
fn place_blocks(blocks: &[Block], ram: &[(u16, u16)]) -> Result<Vec<u16>, CodegenError> {
    let total: usize = blocks.iter().map(|b| b.len).sum();
    let cap: Vec<usize> = ram.iter().map(|&(a, z)| (z - a + 1) as usize).collect();
    let available: usize = cap.iter().sum();
    if total > available {
        return Err(CodegenError::OutOfRam { needed: total, available, block: 0 });
    }
    let mut addr = vec![0u16; blocks.len()];
    let mut used = vec![0usize; ram.len()];
    let mut order: Vec<usize> = (0..blocks.len()).collect();
    if total > cap[0] {
        order.sort_by_key(|&i| !blocks[i].bank0); // estable: los demas conservan su orden
    }
    for i in order {
        let b = &blocks[i];
        if b.len == 0 {
            continue;
        }
        let limit = if b.bank0 && total > cap[0] { 1 } else { ram.len() };
        let Some(r) = (0..limit).find(|&r| used[r] + b.len <= cap[r]) else {
            return Err(CodegenError::OutOfRam { needed: total, available, block: b.len });
        };
        addr[i] = ram[r].0 + used[r] as u16;
        used[r] += b.len;
    }
    Ok(addr)
}

/// El nombre aparece como palabra en el texto de ensamblador.
fn mentions(text: &str, name: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|w| w == name)
}

/// Los arreglos que el programa puede tocar: los que usan las funciones vivas (`ArrGet`, `ArrSet`, `&arreglo`), los de direccion fija o persistentes, los
/// que apuntan tablas de punteros a funcion y los que el ensamblador en linea nombra.
fn used_arrays(m: &Module, live: &[usize], asm_texts: &[&str]) -> HashSet<usize> {
    use pyxpic_ir::ir::{AddrTarget, Inst};
    let mut used = HashSet::new();
    for &fi in live {
        for b in &m.functions[fi].blocks {
            for i in &b.insts {
                match i {
                    Inst::ArrGet { arr, .. } | Inst::ArrSet { arr, .. } => {
                        used.insert(*arr);
                    }
                    Inst::AddrOf { target: AddrTarget::Array(a), .. } => {
                        used.insert(*a);
                    }
                    _ => {}
                }
            }
        }
    }
    for (t, _) in &m.absolute {
        if let AddrTarget::Array(a) = t {
            used.insert(*a);
        }
    }
    for t in &m.persistent {
        if let AddrTarget::Array(a) = t {
            used.insert(*a);
        }
    }
    for r in &m.init_funcs {
        if let AddrTarget::Array(a) = r.target {
            used.insert(a);
        }
    }
    for (ai, (name, _)) in m.arrays.iter().enumerate() {
        if asm_texts.iter().any(|t| mentions(t, name)) {
            used.insert(ai);
        }
    }
    used
}

fn allocate(m: &Module, live: &[usize], isr_ctx: &HashSet<usize>, opts: &Options) -> Result<Alloc, CodegenError> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut take = |len: usize, bank0: bool| -> usize {
        blocks.push(Block { len, bank0 });
        blocks.len() - 1
    };
    // el ensamblador en linea usa los nombres como direcciones sin cambiar de banco: lo que nombra se queda en el banco 0
    let asm_texts: Vec<&str> = live.iter().filter_map(|&fi| m.functions[fi].asm.as_ref().map(|a| a.text.as_str())).collect();
    // las que tienen direccion fija no se reparten: se reservan donde piden
    let fixed_of = |t: pyxpic_ir::ir::AddrTarget| m.absolute.iter().find(|(x, _)| *x == t).map(|(_, a)| *a);
    let mut fixed_blocks: Vec<(usize, u16, usize)> = Vec::new();
    let mut globals = Vec::new();
    for (gi, g) in m.globals.iter().enumerate() {
        if g.is_const {
            globals.push(None); // las constantes se sustituyen por su valor al compilar: no ocupan RAM
            continue;
        }
        if m.overlays.iter().any(|o| o.global as usize == gi) {
            globals.push(None); // comparte los bytes de su base: no reserva RAM propia
            continue;
        }
        let n = size(g.ty)?;
        // el ensamblador en linea nombra a la base o a cualquiera de los que comparten sus bytes
        let named = |name: &str| asm_texts.iter().any(|t| mentions(t, name) || mentions(t, &format!("_{name}")));
        let shared = named(&g.name) || m.overlays.iter().any(|o| o.base as usize == gi && named(&m.globals[o.global as usize].name));
        match fixed_of(pyxpic_ir::ir::AddrTarget::Global(gi as u32)) {
            Some(a) => {
                let b = take(0, false);
                fixed_blocks.push((b, a, n));
                globals.push(Some(b));
            }
            None => globals.push(Some(take(n, shared))),
        }
    }
    let used_arrays = used_arrays(m, live, &asm_texts);
    let arrays: Vec<usize> = m
        .arrays
        .iter()
        .enumerate()
        .map(|(ai, (_, n))| match fixed_of(pyxpic_ir::ir::AddrTarget::Array(ai)) {
            Some(a) => {
                let b = take(0, false);
                fixed_blocks.push((b, a, *n));
                b
            }
            // un arreglo que ninguna funcion viva toca (el struct local de una funcion de la biblioteca que el programa no usa) no ocupa RAM
            None if !used_arrays.contains(&ai) => take(0, false),
            None => take(*n, false),
        })
        .collect();
    // los locales de una funcion en ensamblador (y todos sin `overlay`) tienen byte fijo; el resto se reparte despues segun cuando estan vivos
    let mut locals: HashMap<usize, Vec<Option<usize>>> = HashMap::new();
    let mut temps: HashMap<usize, Vec<Option<usize>>> = HashMap::new();
    for &fi in live {
        let f = &m.functions[fi];
        let is_asm = f.asm.is_some();
        let mut slot = |ty: Type| size(ty).map(|n| (is_asm || !opts.overlay).then(|| take(n, is_asm)));
        locals.insert(fi, f.locals.iter().map(|l| slot(l.ty)).collect::<Result<Vec<_>, _>>()?);
        temps.insert(fi, f.temps.iter().map(|&t| slot(t)).collect::<Result<Vec<_>, _>>()?);
    }
    // ADC.read espera la adquisicion con la misma espera exacta que `delay_cycles`
    let uses_delay = live.iter().any(|&fi| {
        m.functions[fi].blocks.iter().any(|b| {
            b.insts.iter().any(|i| {
                matches!(
                    i,
                    pyxpic_ir::ir::Inst::Delay { .. }
                        | pyxpic_ir::ir::Inst::Adc { call: AdcCall { op: AdcOp::Read(_) }, .. }
                        | pyxpic_ir::ir::Inst::Comp { call: CompCall::Cmp(_, CompOp::Start { .. }) | CompCall::Cvref(CvrefOp::Start { .. } | CvrefOp::Set(_)), .. }
                )
            })
        })
    });
    let delay_ws = uses_delay.then(|| take(5, true));
    // cada contexto que use una rutina de runtime (`*`, `//`, `%`) tiene su propio bloque de 9 bytes
    // el ancho del bloque es el de la rutina mas ancha del contexto (minimo 2 bytes: el bloque de 9 bytes de siempre)
    let rt_width = |isr: bool| -> usize {
        let mut w = 0usize;
        for &fi in live.iter().filter(|fi| isr_ctx.contains(fi) == isr) {
            let f = &m.functions[fi];
            for i in f.blocks.iter().flat_map(|b| b.insts.iter()) {
                let pyxpic_ir::ir::Inst::Binary { dst, op, lhs, rhs } = i else { continue };
                let konst = |o: &Operand| if let Operand::Const { value, .. } = o { Some(*value) } else { None };
                let ty = m.place_ty(f, *dst);
                if pyxpic_frontend::routine_for(*op, ty, konst(lhs), konst(rhs)).is_some() {
                    w = w.max(size(ty).unwrap_or(2).max(2));
                }
            }
        }
        w
    };
    let rt_w = [rt_width(false), rt_width(true)];
    let rt = rt_w.map(|w| (w > 0).then(|| take(3 * w + 3, true))); // en el banco 0: sus costos no cambian
    let returns32 = |isr: bool| live.iter().filter(|fi| isr_ctx.contains(fi) == isr).any(|&fi| m.functions[fi].ret.bits() > 16);
    let ret_hi = [returns32(false), returns32(true)].map(|r| r.then(|| take(2, true)));

    // la RAM que dejan libre las variables de direccion fija
    let reserved: BTreeSet<u16> = fixed_blocks.iter().flat_map(|&(_, a, n)| (0..n as u16).map(move |k| a + k)).collect();
    let mut free_ram: Vec<(u16, u16)> = Vec::new();
    for &(lo, hi) in &opts.ram {
        let mut start = lo;
        for &r in reserved.range(lo..=hi) {
            if r > start {
                free_ram.push((start, r - 1));
            }
            start = r + 1;
        }
        if start <= hi && start >= lo {
            free_ram.push((start, hi));
        }
    }
    let mut addr = place_blocks(&blocks, &free_ram)?;
    for &(b, a, _) in &fixed_blocks {
        addr[b] = a;
    }
    let mut used: BTreeSet<u16> = blocks.iter().zip(&addr).flat_map(|(b, &a)| (0..b.len as u16).map(move |k| a + k)).collect();
    used.extend(&reserved);
    let at = |i: Option<usize>| i.map_or(0, |i| addr[i]);
    let all = |v: Vec<usize>| v.into_iter().map(|i| addr[i]).collect::<Vec<u16>>();
    let mut locals: HashMap<usize, Vec<u16>> = locals.into_iter().map(|(f, v)| (f, v.into_iter().map(at).collect())).collect();
    let mut temps: HashMap<usize, Vec<u16>> = temps.into_iter().map(|(f, v)| (f, v.into_iter().map(at).collect())).collect();
    if opts.overlay {
        for (item, a, n) in place_overlay(m, live, isr_ctx, opts, &used)? {
            let slots = match item.place {
                Place::Local(i) => &mut locals.get_mut(&item.function).expect("funcion viva")[i as usize],
                Place::Temp(i) => &mut temps.get_mut(&item.function).expect("funcion viva")[i as usize],
                Place::Global(_) => unreachable!("las globales no se solapan"),
            };
            *slots = a;
            used.extend((0..n as u16).map(|k| a + k));
        }
    }
    let mut by_bank = [0usize; 4];
    for &a in &used {
        by_bank[(a >> 7) as usize & 3] += 1;
    }
    Ok(Alloc { delay_ws: at(delay_ws), rt: rt.map(at), rt_w, ret_hi: ret_hi.map(at), globals: (0..globals.len()).map(|i| m.overlays.iter().find(|o| o.global as usize == i).map_or_else(|| at(globals[i]), |o| at(globals[o.base as usize]) + o.offset)).collect(), arrays: all(arrays), used_arrays, locals, temps, used: used.len(), by_bank })
}

/// Pone cada local y temporal en la primera direccion libre de su grafo de interferencia: (item, direccion, bytes). Los mas anchos primero;
/// ninguno se parte entre bancos.
fn place_overlay(m: &Module, live: &[usize], isr_ctx: &HashSet<usize>, opts: &Options, fixed: &BTreeSet<u16>) -> Result<Vec<(overlay::Item, u16, usize)>, CodegenError> {
    let graph = overlay::graph(m, live, isr_ctx);
    let mut sizes = Vec::with_capacity(graph.items.len());
    for item in &graph.items {
        let f = &m.functions[item.function];
        sizes.push(size(m.place_ty(f, item.place))?);
    }
    // Lo que mas se toca va primero y, asi, al banco 0 (fuera de el cada acceso cuesta instrucciones de cambio de banco): sin esto, una funcion
    // grande como `__fadd` puede pasar de 1300 a 2200 palabras solo porque sus variables caen en otro banco. Si ese orden no cabe, el de siempre.
    let mut accesses: HashMap<overlay::Item, usize> = HashMap::new();
    for &fi in live {
        for inst in m.functions[fi].blocks.iter().flat_map(|b| b.insts.iter()) {
            for place in pyxpic_ir::opt::read_places(inst).into_iter().chain(pyxpic_ir::opt::written(inst)) {
                *accesses.entry(overlay::Item { function: fi, place }).or_default() += 1;
            }
        }
    }
    let hot: Vec<usize> = graph.items.iter().enumerate().map(|(i, it)| accesses.get(it).copied().unwrap_or(0) * sizes[i]).collect();
    let mut by_use: Vec<usize> = (0..graph.items.len()).collect();
    by_use.sort_by_key(|&i| (std::cmp::Reverse(hot[i]), std::cmp::Reverse(sizes[i])));
    let mut by_size: Vec<usize> = (0..graph.items.len()).collect();
    by_size.sort_by_key(|&i| std::cmp::Reverse(sizes[i])); // estable: a igual ancho, en el orden del programa
    match place_in_order(&graph, &sizes, &by_use, opts, fixed) {
        Err(CodegenError::OutOfRam { .. }) => place_in_order(&graph, &sizes, &by_size, opts, fixed),
        other => other,
    }
}

/// Pone cada item en la primera direccion libre que no choque con los que interfieren, en el orden dado.
fn place_in_order(graph: &overlay::Graph, sizes: &[usize], order: &[usize], opts: &Options, fixed: &BTreeSet<u16>) -> Result<Vec<(overlay::Item, u16, usize)>, CodegenError> {
    let mut address: Vec<Option<u16>> = vec![None; graph.items.len()];
    for &i in order {
        let n = sizes[i] as u16;
        if n == 0 {
            address[i] = Some(0);
            continue;
        }
        // los tramos que ocupan los que no pueden compartir con este
        let mut busy: Vec<(u16, u16)> = graph.conflicts[i].iter().filter_map(|&j| address[j].filter(|_| sizes[j] > 0).map(|a| (a, a + sizes[j] as u16 - 1))).collect();
        busy.sort_unstable();
        let found = opts.ram.iter().find_map(|&(lo, hi)| {
            let mut at = lo;
            while at + n <= hi + 1 {
                if let Some(&(_, end)) = busy.iter().find(|&&(a, b)| a < at + n && b >= at) {
                    at = end + 1;
                } else if let Some(k) = (0..n).rev().find(|&k| fixed.contains(&(at + k))) {
                    at += k + 1;
                } else {
                    return Some(at);
                }
            }
            None
        });
        match found {
            Some(a) => address[i] = Some(a),
            None => {
                let placed: BTreeSet<u16> = address.iter().zip(sizes).filter_map(|(a, &n)| a.map(|a| (0..n as u16).map(move |k| a + k))).flatten().collect();
                let available = opts.ram.iter().map(|&(a, z)| (z - a + 1) as usize).sum();
                return Err(CodegenError::OutOfRam { needed: fixed.len() + placed.len() + sizes[i], available, block: 0 });
            }
        }
    }
    Ok(graph.items.iter().zip(address).zip(sizes).map(|((&item, a), &n)| (item, a.unwrap_or(0), n)).collect())
}

/// Con varias paginas una funcion no puede cruzar el limite de 2048 palabras, y colocarlas en el orden en que salen deja relleno en cada
/// pagina. Dentro de cada tramo de funciones seguidas se elige, para el hueco que queda en la pagina, la mas grande que cabe (y si ninguna
/// cabe, la mas grande en la pagina siguiente). Las funciones no dependen de su posicion: todas las llamadas llevan su `PageSet`.
fn reorder_functions(items: &mut Vec<Item>) {
    let words = |it: &Item| match it {
        Item::Inst(_) | Item::Goto(_) | Item::Call(_) | Item::HighOf(_) | Item::Data(..) => 1u32,
        Item::PageSet(_) | Item::PageHere => 2,
        _ => 0,
    };
    let n = items.len();
    let mut order: Vec<usize> = Vec::with_capacity(n);
    let mut pc = 0u32;
    let mut i = 0;
    while i < n {
        if !matches!(items[i], Item::FuncStart(_)) {
            match items[i] {
                Item::Org(a) => pc = a,
                Item::RomPad(k) => {
                    let first = pc + 1;
                    if (first & 0xFF) + k > 256 {
                        pc = first | 0xFF;
                    }
                }
                ref other => pc += words(other),
            }
            order.push(i);
            i += 1;
            continue;
        }
        // un tramo de funciones seguidas: (inicio, fin sin incluir, palabras)
        let mut blocks: Vec<(usize, usize, u32)> = Vec::new();
        let mut j = i;
        while j < n && matches!(items[j], Item::FuncStart(_)) {
            let start = j;
            let mut size = 0;
            while j < n && !matches!(items[j], Item::FuncEnd) {
                size += words(&items[j]);
                j += 1;
            }
            j += 1;
            blocks.push((start, j.min(n), size));
        }
        while !blocks.is_empty() {
            let room = 0x800 - (pc & 0x7FF);
            let fitting = blocks.iter().enumerate().filter(|(_, b)| b.2 <= room).max_by_key(|(_, b)| b.2).map(|(k, _)| k);
            let k = fitting.unwrap_or_else(|| blocks.iter().enumerate().max_by_key(|(_, b)| b.2).map(|(k, _)| k).expect("hay bloques"));
            let (start, end, size) = blocks.remove(k);
            if (pc & 0x7FF) + size > 0x800 {
                pc = (pc + 0x7FF) & !0x7FF;
            }
            pc += size;
            order.extend(start..end);
        }
        i = j;
    }
    let old: Vec<Item> = std::mem::take(items);
    *items = order.into_iter().map(|k| old[k]).collect();
}

// ---- grafo de llamadas -----------------------------------------------------------------------
fn callees(f: &Function) -> HashSet<usize> {
    f.blocks.iter().flat_map(|b| b.insts.iter()).filter_map(|i| if let pyxpic_ir::ir::Inst::Call { func, .. } = i { Some(*func) } else { None }).collect()
}

fn reach(m: &Module, roots: &[usize]) -> HashSet<usize> {
    let mut seen = HashSet::new();
    let mut stack: Vec<usize> = roots.to_vec();
    while let Some(f) = stack.pop() {
        if seen.insert(f) {
            stack.extend(callees(&m.functions[f]));
        }
    }
    seen
}

fn reachable_blocks(f: &Function) -> Vec<bool> {
    let mut seen = vec![false; f.blocks.len()];
    let mut stack = vec![0usize];
    while let Some(b) = stack.pop() {
        if std::mem::replace(&mut seen[b], true) {
            continue;
        }
        match &f.blocks[b].term {
            Terminator::Jump(t) => stack.push(*t),
            Terminator::Branch { then_bb, else_bb, .. } => stack.extend([*then_bb, *else_bb]),
            _ => {}
        }
    }
    seen
}

// ---- bancos de datos --------------------------------------------------------------------------
fn is_skip(i: Inst) -> bool {
    matches!(i, Btfsc(..) | Btfss(..) | Decfsz(..) | Incfsz(..))
}

/// Pone el cambio de banco alrededor de cada instruccion con un dato fuera del banco 0 y vuelve al banco 0 (invariante de la ABI).
/// `BSF`/`BCF STATUS,RPx` no alteran W ni las banderas. Un salto condicional (`BTFSx`, `DECFSZ`, `INCFSZ`) salta **una** palabra: si el salto o
/// la instruccion que le sigue cambian de banco, se convierten en saltos con `GOTO` para que el banco se restaure por los dos caminos.
fn lower_banks(asm: &mut Asm) -> Result<(), CodegenError> {
    if !asm.items.iter().any(|i| matches!(i, Item::Data(..))) {
        return Ok(()); // todo en el banco 0: ni una palabra distinta
    }
    fn select(out: &mut Vec<Item>, bank: u8, on: bool) {
        for (mask, bit) in [(1, BIT_RP0), (2, BIT_RP1)] {
            if bank & mask != 0 {
                out.push(Item::Inst(if on { Bsf(STATUS, bit) } else { Bcf(STATUS, bit) }));
            }
        }
    }
    fn parts(item: Item) -> Option<(u8, Inst)> {
        match item {
            Item::Inst(i) => Some((0, i)),
            Item::Data(b, i) => Some((b, i)),
            _ => None,
        }
    }
    fn emit(out: &mut Vec<Item>, item: Item) {
        match item {
            Item::Data(bank, inst) => {
                select(out, bank, true);
                out.push(Item::Inst(inst));
                select(out, bank, false);
            }
            other => out.push(other),
        }
    }
    let items = std::mem::take(&mut asm.items);
    let mut out = Vec::with_capacity(items.len() * 2);
    let mut i = 0;
    while i < items.len() {
        let item = items[i];
        let Some((skip_bank, skip)) = parts(item).filter(|(_, inst)| is_skip(*inst)) else {
            emit(&mut out, item);
            i += 1;
            continue;
        };
        let Some(&next) = items.get(i + 1) else { return unsupported("error interno: salto condicional al final del codigo") };
        let next_bank = if let Item::Data(b, _) = next { b } else { 0 };
        if skip_bank == 0 && next_bank == 0 {
            // el siguiente puede ser otro salto condicional: no debe necesitar banco, porque este solo salta una palabra
            if parts(next).is_some_and(|(_, n)| is_skip(n)) && matches!(items.get(i + 2), Some(Item::Data(..))) {
                return unsupported("error interno: dos saltos condicionales seguidos antes de un acceso a otro banco");
            }
            out.push(Item::Inst(skip));
            i += 1;
            continue;
        }
        if matches!(next, Item::Label(_) | Item::PageSet(_) | Item::PageHere) || parts(next).is_some_and(|(_, n)| is_skip(n)) {
            return unsupported("error interno: un salto condicional sobre otro banco seguido de algo que no es una instruccion simple");
        }
        let end = asm.label("banco.fin");
        let inverse = match skip {
            Btfsc(f, b) => Some(Btfss(f, b)),
            Btfss(f, b) => Some(Btfsc(f, b)),
            _ => None,
        };
        match inverse {
            // el salto no cambia de banco: se invierte y un GOTO rodea la instruccion con su cambio de banco
            Some(inv) if skip_bank == 0 => {
                out.push(Item::Inst(inv));
                out.push(Item::Goto(end));
                emit(&mut out, next);
            }
            _ => {
                let (run, skipped) = (asm.label("banco.si"), asm.label("banco.no"));
                select(&mut out, skip_bank, true);
                out.push(Item::Inst(skip));
                out.push(Item::Goto(run));
                out.push(Item::Goto(skipped));
                out.push(Item::Label(run));
                select(&mut out, skip_bank, false);
                emit(&mut out, next);
                out.push(Item::Goto(end));
                out.push(Item::Label(skipped));
                select(&mut out, skip_bank, false);
            }
        }
        out.push(Item::Label(end));
        i += 2;
    }
    asm.items = out;
    Ok(())
}

// ---- generador ------------------------------------------------------------------------------
struct Gen<'a> {
    /// Dispositivo para el que se genera.
    device: String,
    m: &'a Module,
    al: Alloc,
    asm: Asm,
    fn_labels: HashMap<usize, Label>,
    /// Cuantos `asm("...")` en linea se llevan expandidos: da etiquetas distintas a cada sitio (una funcion duplicada se expande dos veces).
    inline_sites: usize,
    /// La instruccion que sigue es otro `asm("...")` en linea: el banco que deja este sigue seleccionado, como en XC8.
    keep_bank: bool,
    isr_ctx: HashSet<usize>,
    /// La interrupcion (o algo que llama) usa arreglos: su prologo guarda FSR y su epilogo lo restaura.
    saves_fsr: bool,
    cur: usize,
    clock_hz: Option<u32>,
    cpc: u32,
    timing: Vec<DelayReport>,
    registers: pyxpic_device::Registers,
    analog_pins: BTreeMap<u8, (char, u8)>,
    comparator_pins: BTreeSet<(char, u8)>,
    uart_report: Option<UartReport>,
    /// Tablas constantes usadas: la etiqueta de cada una y el orden en que se emiten.
    rom_labels: HashMap<usize, Label>,
    rom_order: Vec<usize>,
    /// Rutinas de runtime pedidas: (en la interrupcion, tipo, bytes) -> etiqueta, y el orden en que se emiten.
    rt_labels: HashMap<(bool, u8, usize), Label>,
    rt_order: Vec<(bool, u8, usize)>,
    /// Al emitir una rutina, el contexto al que pertenece (su memoria de trabajo).
    force_isr: Option<bool>,
    abi: u8,
    osc_calibration: Option<(u16, u16)>,
    common: (u8, u8),
    /// Programa de mas de una pagina de 2048 palabras: cada llamada entre funciones carga PCLATH (docs/abi-pic14.md, 4).
    multi: bool,
    /// Depuracion: los conjuntos de locales vivos que marcan los `Item::Live` (funcion, indices de local).
    debug: bool,
    live_sets: Vec<(usize, Vec<u32>)>,
}

impl<'a> Gen<'a> {
    fn f(&self) -> &'a Function {
        &self.m.functions[self.cur]
    }

    /// `CALL` a una funcion o rutina: con varias paginas se carga PCLATH con la pagina destino y despues se restablece la actual
    /// (solo instrucciones de bit: W lleva el valor devuelto).
    fn call_to(&mut self, l: Label) {
        if self.multi {
            self.asm.items.push(Item::PageSet(l));
            self.asm.call(l);
            self.asm.items.push(Item::PageHere);
        } else {
            self.asm.call(l);
        }
    }

    /// Prologo de una interrupcion (p.219): W y STATUS a la RAM comun, PCLATH, y banco 0 / IRP = 0. Sin RAM comun (PIC16F873A), `W_TEMP`
    /// cae en el banco que estuviera activo (por eso el bloque de la ABI se reserva en todos) y hay que pasar al banco 0 antes de seguir.
    fn isr_prologue(&mut self) {
        let no_common = self.common.0 > self.common.1;
        self.asm.i(Movwf(self.abi + W_TEMP));
        self.asm.i(Swapf(STATUS, W));
        if no_common {
            self.asm.i(Bcf(STATUS, BIT_RP0));
            self.asm.i(Bcf(STATUS, BIT_RP1));
        }
        self.asm.i(Movwf(self.abi + STATUS_TEMP));
        self.asm.i(Movf(PCLATH, W));
        self.asm.i(Movwf(self.abi + PCLATH_TEMP));
        if self.saves_fsr {
            self.asm.i(Movf(FSR, W));
            self.asm.i(Movwf(self.abi + FSR_TEMP));
        }
        self.asm.i(Clrf(PCLATH));
        self.asm.i(Bcf(STATUS, BIT_RP0));
        self.asm.i(Bcf(STATUS, BIT_RP1));
        self.asm.i(Bcf(STATUS, BIT_IRP));
    }

    fn in_isr(&self) -> bool {
        self.force_isr.unwrap_or_else(|| self.isr_ctx.contains(&self.cur))
    }

    fn scratch(&self) -> u16 {
        u16::from(self.abi + if self.in_isr() { SCRATCH_ISR } else { SCRATCH_MAIN })
    }

    fn retv(&self) -> u16 {
        u16::from(self.abi + if self.in_isr() { RETV_ISR } else { RETV_MAIN })
    }

    fn place_addr(&self, p: Place) -> u16 {
        match p {
            Place::Global(i) => self.al.globals[i as usize],
            Place::Local(i) => self.al.locals[&self.cur][i as usize],
            Place::Temp(i) => self.al.temps[&self.cur][i as usize],
        }
    }

    fn ty_of(&self, op: &Operand) -> Type {
        self.m.operand_ty(self.f(), op)
    }

    fn bytes(&self, op: &Operand) -> Result<Vec<B>, CodegenError> {
        let ty = self.ty_of(op);
        let n = size(ty)?;
        Ok(match *op {
            Operand::Const { value, .. } => {
                let v = value.rem_euclid(1i128 << (8 * n)) as u64;
                (0..n).map(|i| B::Imm((v >> (8 * i)) as u8)).collect()
            }
            Operand::Place(p) => {
                let a = self.place_addr(p);
                (0..n).map(|i| B::Reg(a + i as u16)).collect()
            }
        })
    }

    fn regs(&self, p: Place) -> Result<Vec<u16>, CodegenError> {
        let n = size(self.m.place_ty(self.f(), p))?;
        let a = self.place_addr(p);
        Ok((0..n).map(|i| a + i as u16).collect())
    }

    // ---- primitivas (W es el unico acumulador) ----
    /// Una instruccion sobre el byte de datos `addr` (9 bits): fuera del banco 0 y de la zona comun queda marcada para `lower_banks`.
    /// No se usa dentro de `banked`, que ya tiene otro banco seleccionado.
    fn mem(&mut self, addr: u16, op: impl FnOnce(u8) -> Inst) {
        let (bank, f) = (((addr >> 7) & 3) as u8, (addr & 0x7F) as u8);
        self.asm.items.push(if bank == 0 || (self.common.0..=self.common.1).contains(&f) { Item::Inst(op(f)) } else { Item::Data(bank, op(f)) });
    }

    fn ld(&mut self, b: B) {
        match b {
            B::Imm(k) => self.asm.i(Movlw(k)),
            B::Reg(r) => self.mem(r, |f| Movf(f, W)),
        }
    }
    fn st(&mut self, r: u16) {
        self.mem(r, Movwf);
    }
    fn add_w(&mut self, b: B) {
        match b {
            B::Imm(k) => self.asm.i(Addlw(k)),
            B::Reg(r) => self.mem(r, |f| Addwf(f, W)),
        }
    }
    /// W = b - W
    /// `d = l + r` o `d = l - r` byte a byte con el acarreo (o el prestamo) del byte anterior. En el ultimo byte basta sumar el acarreo a un
    /// operando (el que sale se descarta); en un byte **intermedio** (de 32 bits) `0xFF + 1` perderia el acarreo de salida: ahi se suma en dos pasos
    /// y se une el de cada uno.
    fn addsub_bytes(&mut self, add: bool, d: &[u16], l: &[B], r: &[B]) {
        let n = d.len();
        for i in 0..n {
            if add {
                if i > 0 && i + 1 < n {
                    self.add_mid(d[i], l[i], r[i]);
                    continue;
                }
                self.ld(l[i]);
                if i > 0 {
                    self.asm.i(Btfsc(STATUS, BIT_C));
                    self.asm.i(Addlw(1)); // acarreo del byte anterior
                }
                self.add_w(r[i]);
            } else {
                if i > 0 && i + 1 < n {
                    self.sub_mid(d[i], l[i], r[i]);
                    continue;
                }
                self.ld(r[i]);
                if i > 0 {
                    self.asm.i(Btfss(STATUS, BIT_C));
                    self.asm.i(Addlw(1)); // prestamo del byte anterior (modular: correcto aun con 0xFF + 1)
                }
                self.sub_from(l[i]);
            }
            self.st(d[i]);
        }
    }

    /// Byte intermedio de una suma: `d = l + r + C` y C = el acarreo de salida (el de `l + r` o el de sumar el acarreo de entrada).
    fn add_mid(&mut self, d: u16, l: B, r: B) {
        let s0 = self.scratch();
        self.asm.i(Movlw(0));
        self.asm.i(Btfsc(STATUS, BIT_C));
        self.asm.i(Movlw(1));
        self.st(s0); // s0 = acarreo de entrada
        self.ld(l);
        self.add_w(r);
        self.st(d); // C = acarreo de l + r
        self.asm.i(Movlw(0));
        self.asm.i(Btfsc(STATUS, BIT_C));
        self.asm.i(Movlw(2));
        self.mem(s0, |f| Addwf(f, F)); // s0 = entrada + 2 * acarreo de l + r
        self.mem(s0, |f| Movf(f, W));
        self.asm.i(Andlw(1));
        self.mem(d, |f| Addwf(f, F)); // d += entrada; C = su acarreo
        self.mem(s0, |f| Btfsc(f, 1));
        self.asm.i(Bsf(STATUS, BIT_C)); // C = el de uno o el del otro
    }

    /// Byte intermedio de una resta: `d = l - r - !C` y C = 1 si no hubo prestamo (en los dos pasos).
    fn sub_mid(&mut self, d: u16, l: B, r: B) {
        let s0 = self.scratch();
        self.asm.i(Movlw(0));
        self.asm.i(Btfss(STATUS, BIT_C));
        self.asm.i(Movlw(1));
        self.st(s0); // s0 = prestamo de entrada
        self.ld(r);
        self.sub_from(l);
        self.st(d); // C = 1 si l >= r
        self.asm.i(Movlw(0));
        self.asm.i(Btfss(STATUS, BIT_C));
        self.asm.i(Movlw(2));
        self.mem(s0, |f| Addwf(f, F)); // s0 = entrada + 2 * prestamo de l - r
        self.mem(s0, |f| Movf(f, W));
        self.asm.i(Andlw(1));
        self.mem(d, |f| Subwf(f, F)); // d -= entrada; C = 1 si no hubo prestamo
        self.mem(s0, |f| Btfsc(f, 1));
        self.asm.i(Bcf(STATUS, BIT_C)); // prestamo si lo hubo en cualquiera de los dos
    }

    fn sub_from(&mut self, b: B) {
        match b {
            B::Imm(k) => self.asm.i(Sublw(k)),
            B::Reg(r) => self.mem(r, |f| Subwf(f, W)),
        }
    }
    fn and_w(&mut self, b: B) {
        match b {
            B::Imm(k) => self.asm.i(Andlw(k)),
            B::Reg(r) => self.mem(r, |f| Andwf(f, W)),
        }
    }
    fn or_w(&mut self, b: B) {
        match b {
            B::Imm(k) => self.asm.i(Iorlw(k)),
            B::Reg(r) => self.mem(r, |f| Iorwf(f, W)),
        }
    }
    fn xor_w(&mut self, b: B) {
        match b {
            B::Imm(k) => self.asm.i(Xorlw(k)),
            B::Reg(r) => self.mem(r, |f| Xorwf(f, W)),
        }
    }

    // ---- instrucciones de IR ----
    fn copy(&mut self, dst: Place, src: &Operand) -> Result<(), CodegenError> {
        let (d, s) = (self.regs(dst)?, self.bytes(src)?);
        for (r, b) in d.into_iter().zip(s) {
            self.ld(b);
            self.st(r);
        }
        Ok(())
    }

    fn binary(&mut self, dst: Place, op: BinOp, lhs: &Operand, rhs: &Operand) -> Result<(), CodegenError> {
        let d = self.regs(dst)?;
        let n = d.len();
        match op {
            BinOp::Add | BinOp::Sub => {
                let (l, r) = (self.bytes(lhs)?, self.bytes(rhs)?);
                self.addsub_bytes(op == BinOp::Add, &d, &l, &r);
            }
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => {
                let (l, r) = (self.bytes(lhs)?, self.bytes(rhs)?);
                for i in 0..n {
                    self.ld(l[i]);
                    match op {
                        BinOp::BitAnd => self.and_w(r[i]),
                        BinOp::BitOr => self.or_w(r[i]),
                        _ => self.xor_w(r[i]),
                    }
                    self.st(d[i]);
                }
            }
            BinOp::Shl | BinOp::Shr => {
                let Operand::Const { value: k, .. } = *rhs else {
                    let signed = self.m.place_ty(self.f(), dst).is_signed();
                    return self.var_shift(&d, op, signed, lhs, rhs);
                };
                let l = self.bytes(lhs)?;
                let signed = self.m.place_ty(self.f(), dst).is_signed();
                if op == BinOp::Shl || !signed {
                    self.shift_const(&d, &l, op, k.try_into().unwrap_or(usize::MAX));
                } else {
                    for i in 0..n {
                        self.ld(l[i]);
                        self.st(d[i]);
                    }
                    for _ in 0..k {
                        self.shift_step(&d, op, true);
                    }
                }
            }
            BinOp::Mul | BinOp::Div | BinOp::Mod => return self.runtime_binop(dst, op, lhs, rhs),
            BinOp::TrueDiv => unreachable!("'/' solo existe entre decimales al compilar: nunca llega a la IR"),
        }
        Ok(())
    }

    fn unary(&mut self, dst: Place, op: UnaryOp, src: &Operand) -> Result<(), CodegenError> {
        let (d, s) = (self.regs(dst)?, self.bytes(src)?);
        match op {
            UnaryOp::Not => {
                self.ld(s[0]);
                self.asm.i(Xorlw(1));
                self.st(d[0]);
            }
            UnaryOp::Invert => {
                for i in 0..d.len() {
                    self.ld(s[i]);
                    self.asm.i(Xorlw(0xFF));
                    self.st(d[i]);
                }
            }
            UnaryOp::Neg => {
                // -x = ~x + 1, con acarreo entre bytes
                for i in 0..d.len() {
                    self.ld(s[i]);
                    self.asm.i(Xorlw(0xFF));
                    if i == 0 {
                        self.asm.i(Addlw(1));
                    } else {
                        self.asm.i(Btfsc(STATUS, BIT_C));
                        self.asm.i(Addlw(1));
                    }
                    self.st(d[i]);
                }
            }
        }
        Ok(())
    }

    /// Deja C = (a >= b) con la semantica (con o sin signo) del tipo.
    fn sub_flags(&mut self, a: &[B], b: &[B], signed: bool) {
        let s0 = self.scratch();
        let hi = a.len() - 1;
        if signed {
            // a ^ 0x80 y b ^ 0x80 convierten la comparacion con signo en una sin signo
            self.ld(a[hi]);
            self.asm.i(Xorlw(0x80));
            self.st(s0);
            self.ld(b[hi]);
            self.asm.i(Xorlw(0x80));
            self.mem(s0, |f| Subwf(f, W));
        } else {
            self.ld(b[hi]);
            self.sub_from(a[hi]);
        }
        if hi > 0 {
            // de arriba abajo: el primer byte que difiere decide; si son iguales se sigue con el siguiente
            let done = self.asm.label("cmp.fin");
            for i in (0..hi).rev() {
                self.asm.i(Btfss(STATUS, BIT_Z));
                self.asm.goto(done); // los bytes altos difieren: C ya es el resultado
                self.ld(b[i]);
                self.sub_from(a[i]);
            }
            self.asm.place(done);
        }
    }

    fn compare(&mut self, dst: Place, op: CmpOp, lhs: &Operand, rhs: &Operand) -> Result<(), CodegenError> {
        let d = self.regs(dst)?[0];
        let ty = self.ty_of(lhs);
        let signed = ty.is_signed();
        let (l, r) = (self.bytes(lhs)?, self.bytes(rhs)?);
        match op {
            CmpOp::Eq | CmpOp::Ne => {
                self.ld(l[0]);
                self.xor_w(r[0]);
                if l.len() > 1 {
                    // la diferencia de cada byte, unida con OR: Z si todos son iguales
                    let s0 = self.scratch();
                    self.st(s0);
                    for i in 1..l.len() {
                        self.ld(l[i]);
                        self.xor_w(r[i]);
                        self.mem(s0, |f| Iorwf(f, if i + 1 == l.len() { W } else { F }));
                    }
                }
                self.asm.i(Movlw(0));
                self.st(d);
                self.asm.i(if op == CmpOp::Eq { Btfsc(STATUS, BIT_Z) } else { Btfss(STATUS, BIT_Z) });
                self.mem(d, |f| Incf(f, F));
            }
            _ => {
                // a >= b deja C=1; Lt/Gt son verdaderos con C=0, Ge/Le con C=1 (Gt y Le intercambian operandos)
                let (a, b, true_when_c) = match op {
                    CmpOp::Lt => (&l, &r, false),
                    CmpOp::Ge => (&l, &r, true),
                    CmpOp::Gt => (&r, &l, false),
                    _ => (&r, &l, true),
                };
                self.sub_flags(a, b, signed);
                self.asm.i(Movlw(0));
                self.st(d);
                self.asm.i(if true_when_c { Btfsc(STATUS, BIT_C) } else { Btfss(STATUS, BIT_C) });
                self.mem(d, |f| Incf(f, F));
            }
        }
        Ok(())
    }

    fn cast(&mut self, dst: Place, src: &Operand) -> Result<(), CodegenError> {
        let dty = self.m.place_ty(self.f(), dst);
        let d = self.regs(dst)?;
        if let Operand::Const { value, .. } = *src {
            let v = dty.wrap(value).rem_euclid(1i128 << (8 * d.len())) as u64;
            for (i, &r) in d.iter().enumerate() {
                self.asm.i(Movlw((v >> (8 * i)) as u8));
                self.st(r);
            }
            return Ok(());
        }
        let s = self.bytes(src)?;
        let signed_src = self.ty_of(src).is_signed();
        for i in 0..d.len().min(s.len()) {
            self.ld(s[i]);
            self.st(d[i]);
        }
        for i in s.len()..d.len() {
            // extension: con signo copia el bit 7 del ultimo byte; sin signo, ceros
            self.mem(d[i], Clrf);
            if signed_src {
                if let B::Reg(last) = s[s.len() - 1] {
                    self.mem(last, |f| Btfsc(f, 7));
                    self.mem(d[i], |f| Decf(f, F));
                }
            }
        }
        Ok(())
    }

    fn call_inst(&mut self, dst: Option<Place>, func: usize, args: &[Operand]) -> Result<(), CodegenError> {
        let callee = &self.m.functions[func];
        if callee.asm.as_ref().is_some_and(|a| a.inline) {
            return self.inline_asm(func);
        }
        for (i, a) in args.iter().enumerate() {
            let slot = self.al.locals[&func][i];
            let n = size(callee.locals[i].ty)?;
            let bytes = self.bytes(a)?;
            for (k, b) in bytes.into_iter().enumerate().take(n) {
                self.ld(b);
                self.st(slot + k as u16);
            }
        }
        let l = self.fn_labels[&func];
        self.call_to(l);
        if let Some(d) = dst {
            let d = self.regs(d)?;
            self.st(d[0]); // el byte bajo vuelve en W
            if d.len() >= 2 {
                let r = self.retv();
                self.mem(r, |f| Movf(f, W));
                self.st(d[1]);
            }
            for (k, &b) in d.iter().enumerate().skip(2) {
                let hi = self.al.ret_hi[self.in_isr() as usize] + (k - 2) as u16;
                self.mem(hi, |f| Movf(f, W));
                self.st(b);
            }
        }
        Ok(())
    }

    /// Pasa a digitales los pines `pins` que tras el reset no lo son (los que tienen canal `ANn` o entrada de comparador). Los registros que
    /// haya en el Device Pack dicen como: `ANSELx` por puerto (PIC16F72x), `ANSEL0`/`ANSEL1` (PIC16F785), `ANSEL`/`ANSELH`, o el campo `PCFG`
    /// de `ADCON1`; y los comparadores se apagan si su `CMCON` no arranca apagado. Siempre vuelve al banco 0.
    fn digitize(&mut self, pins: &[usize]) -> Result<(), CodegenError> {
        let used: Vec<(char, u8, Option<u8>)> = pins
            .iter()
            .map(|&i| &self.m.pins[i])
            .filter(|p| p.analog.is_some() || self.comparator_pins.contains(&(p.port, p.bit)))
            .map(|p| (p.port, p.bit, p.analog))
            .collect();
        if used.is_empty() {
            return Ok(());
        }
        let mask = |first: u8| used.iter().filter_map(|u| u.2).filter(|&an| an >= first && an < first + 8).fold(0u8, |m, an| m | 1 << (an - first));
        let mut clear: Vec<(u16, u8)> = Vec::new();
        if ('A'..='E').any(|x| self.registers.get(&format!("ANSEL{x}")).is_some()) {
            // el bit de ANSELx es el del puerto, no el numero de canal
            for port in 'A'..='E' {
                let m = used.iter().filter(|u| u.0 == port && u.2.is_some()).fold(0u8, |m, u| m | 1 << u.1);
                if m != 0 {
                    clear.push((self.reg_addr(&format!("ANSEL{port}"))?, m));
                }
            }
        } else if let Some(names) = [["ANSEL0", "ANSEL1"], ["ANSEL", "ANSELH"]].into_iter().find(|n| self.registers.get(n[0]).is_some()) {
            for (name, m) in names.into_iter().zip([mask(0), mask(8)]) {
                if m != 0 {
                    clear.push((self.reg_addr(name)?, m));
                }
            }
        } else if used.iter().any(|u| u.2.is_some()) {
            if let Some(value) = self.adcon1_all_digital()? {
                self.write_banked("ADCON1", value)?;
            }
        }
        let mut i = 0;
        while i < clear.len() {
            let bank = clear[i].0 >> 7;
            let n = clear[i..].iter().take_while(|r| r.0 >> 7 == bank).count();
            let group = clear[i..i + n].to_vec();
            self.banked(group[0].0, |g, _| {
                for (a, m) in group {
                    g.clear_mask((a & 0x7F) as u8, m);
                }
            });
            i += n;
        }
        let comparators = ["CMCON", "CMCON0"].into_iter().find_map(|n| self.registers.get(n).map(|r| (n, r.por.ends_with("111"))));
        if let Some((name, false)) = comparators {
            self.write_banked(name, CMCON_COMPARATORS_OFF)?;
        }
        Ok(())
    }

    /// El valor de `ADCON1` que deja digitales todos los pines, segun la forma de su campo `PCFG`: con 4 bits y `VCFG` aparte
    /// (PIC16F7x7) es `1111`; con 4 o 3 bits, `0110`. `None` si `ADCON1` no tiene `PCFG`; con otro ancho no se adivina: es un error.
    fn adcon1_all_digital(&self) -> Result<Option<u8>, CodegenError> {
        let Some(r) = self.registers.get("ADCON1") else { return Ok(None) };
        let has = |prefix: &str| r.bits.iter().flatten().filter(|b| b.starts_with(prefix)).count();
        match (has("PCFG"), has("VCFG")) {
            (0, _) => Ok(None),
            (4.., 1..) => Ok(Some(0x0F)),
            (3.., _) => Ok(Some(ADCON1_ALL_DIGITAL)),
            (bits, _) => unsupported(format!("dejar digitales los pines del {}: no se conoce el valor de ADCON1 con un PCFG de {bits} bits", self.device)),
        }
    }

    /// Pasa el pin a digital (si era analogico) y fija su direccion. Los TRIS estan en el banco 1 y
    /// ANSEL/ANSELH en el banco 3; siempre se vuelve al banco 0 (invariante de la ABI).
    fn pin_cfg(&mut self, pin: usize, output: bool) -> Result<(), CodegenError> {
        let p = &self.m.pins[pin];
        let (reg, bit) = port_reg(p)?;
        self.digitize(&[pin])?;
        self.asm.i(Bsf(STATUS, BIT_RP0));
        self.asm.i(if output { Bcf(reg, bit) } else { Bsf(reg, bit) });
        self.asm.i(Bcf(STATUS, BIT_RP0));
        Ok(())
    }

    /// `PORTD.output()` / `.input()`: lo mismo que `pin_cfg` para cada pin, pero con una escritura por registro (mascara) en vez de ocho.
    fn port_cfg(&mut self, pins: &[usize], output: bool) -> Result<(), CodegenError> {
        self.digitize(pins)?;
        let ps: Vec<&Pin> = pins.iter().map(|&i| &self.m.pins[i]).collect();
        let mut tris = 0u8;
        let mut reg = 0u8;
        for p in &ps {
            let (r, b) = port_reg(p)?;
            reg = r;
            tris |= 1 << b;
        }
        self.asm.i(Bsf(STATUS, BIT_RP0));
        if output {
            self.clear_mask(reg, tris);
        } else if tris.count_ones() == 1 {
            self.asm.i(Bsf(reg, tris.trailing_zeros() as u8));
        } else {
            self.asm.i(Movlw(tris));
            self.asm.i(Iorwf(reg, crate::Dest::F));
        }
        self.asm.i(Bcf(STATUS, BIT_RP0));
        Ok(())
    }

    /// Pone en 0 los bits de `mask` del registro `r` (ya en su banco): un `BCF` si es uno solo, o `MOVLW ~mask` + `ANDWF`.
    fn clear_mask(&mut self, r: u8, mask: u8) {
        match mask.count_ones() {
            0 => {}
            1 => self.asm.i(Bcf(r, mask.trailing_zeros() as u8)),
            _ => {
                self.asm.i(Movlw(!mask));
                self.asm.i(Andwf(r, crate::Dest::F));
            }
        }
    }

    // ---- esperas: tiempo -> ciclos de instruccion exactos ------------------------------------------
    fn cycles_for(&self, unit: DelayUnit, n: u128) -> Result<u128, CodegenError> {
        let Some(hz) = self.clock_hz else {
            return Err(CodegenError::Device("falta el reloj: declara 'CLOCK: Internal' y 'FREQUENCY: 4MHz' para generar las esperas".into()));
        };
        let (hz, cpc) = (hz as u128, self.cpc as u128);
        Ok(match unit {
            DelayUnit::Cycles => n,
            DelayUnit::Us => (n * hz + cpc * 500_000) / (cpc * 1_000_000),
            DelayUnit::Ms => (n * hz + cpc * 500) / (cpc * 1_000),
            DelayUnit::S => (n * hz + cpc / 2) / cpc,
        })
    }

    /// `p` ciclos sin efecto: `GOTO` a la instruccion siguiente (2 ciclos) y un `NOP` si sobra uno.
    fn pad(&mut self, mut p: u64) {
        while p >= 2 {
            let l = self.asm.label("relleno");
            self.asm.goto(l);
            self.asm.place(l);
            p -= 2;
        }
        if p == 1 {
            self.asm.i(Nop);
        }
    }

    /// Cuenta atras con 1 a 3 contadores (valores efectivos 1..=256; el registro 0 vale 256) en `ws`.
    /// Con una sola etiqueta de retorno: cada `DECFSZ` que no llega a 0 salta de vuelta al primero.
    fn count_loops(&mut self, ws: u16, v: &[u64]) {
        for (i, &k) in v.iter().enumerate() {
            self.asm.i(Movlw((k & 0xFF) as u8));
            self.mem(ws + i as u16, Movwf);
        }
        let l = self.asm.label("espera");
        self.asm.place(l);
        for i in 0..v.len() {
            self.mem(ws + i as u16, |f| Decfsz(f, F));
            self.asm.goto(l);
        }
    }

    /// Emite codigo que dura **exactamente** `n` ciclos. Formulas (derivadas del recuento de ciclos de
    /// `DECFSZ`/`GOTO` y comprobadas contra el simulador): un contador `3a+1`, dos `4+3a+770b-769`,
    /// tres `6+3a+770b+197122c-197889`; lo que sobra (hasta 6 ciclos) se completa con relleno.
    fn exact_cycles(&mut self, mut n: u64, ws: u16) {
        const BLOCK: u64 = 50_000_000;
        while n > BLOCK {
            self.exact_block(BLOCK, ws);
            n -= BLOCK;
        }
        self.exact_block(n, ws);
    }

    fn exact_block(&mut self, n: u64, ws: u16) {
        if n <= 16 {
            return self.pad(n);
        }
        if n <= 3 * 256 + 1 + 6 {
            let a = ((n - 1) / 3).clamp(1, 256);
            self.count_loops(ws, &[a]);
            return self.pad(n - (3 * a + 1));
        }
        if n <= 4 + (3 * 256 + 770 * 256 - 769) + 6 {
            let r = n + 769 - 4; // = 3a + 770b + relleno
            let b = ((r - 3) / 770).clamp(1, 256);
            let rem = r - 770 * b;
            let a = (rem / 3).clamp(1, 256);
            self.count_loops(ws, &[a, b]);
            return self.pad(rem - 3 * a);
        }
        let r = n + 197_889 - 6; // = 3a + 770b + 197122c + relleno
        let c = ((r - 773) / 197_122).clamp(1, 256);
        let r2 = r - 197_122 * c;
        let b = ((r2 - 3) / 770).clamp(1, 256);
        let rem = r2 - 770 * b;
        let a = (rem / 3).clamp(1, 256);
        self.count_loops(ws, &[a, b, c]);
        self.pad(rem - 3 * a);
    }

    fn delay(&mut self, unit: DelayUnit, amount: &Operand) -> Result<(), CodegenError> {
        if self.in_isr() {
            return unsupported("esperas dentro de la interrupcion (ocupan la CPU y comparten memoria con el contexto principal)");
        }
        let ws = self.al.delay_ws;
        let hz = self.clock_hz.ok_or_else(|| CodegenError::Device("falta el reloj: declara 'CLOCK: Internal' y 'FREQUENCY: 4MHz' para generar las esperas".into()))?;
        let cycle_ns = self.cpc as f64 * 1e9 / hz as f64;
        let function = self.f().name.clone();
        match *amount {
            Operand::Const { value, .. } => {
                let cyc = u64::try_from(self.cycles_for(unit, value as u128)?).map_err(|_| CodegenError::Device("la espera pedida no cabe en 64 bits de ciclos".into()))?;
                self.timing.push(DelayReport { function, unit, requested: Some(value as u64), cycles: cyc, fixed_cycles: 0, cycle_ns });
                self.exact_cycles(cyc, ws);
            }
            Operand::Place(_) => {
                // cantidad variable (u16): n vueltas de exactamente 1 unidad + 8 ciclos fijos de entrada
                let per = u64::try_from(self.cycles_for(unit, 1)?).unwrap_or(u64::MAX);
                if per < 9 {
                    return unsupported(format!("esperas con cantidad variable a este reloj: una unidad dura {per} ciclos y el bucle necesita al menos 9; usa una constante"));
                }
                self.timing.push(DelayReport { function, unit, requested: None, cycles: per, fixed_cycles: 8, cycle_ns });
                let b = self.bytes(amount)?;
                let (lo, hi) = (ws + 3, ws + 4);
                self.ld(b[0]);
                self.st(lo);
                self.ld(b[1]);
                self.st(hi);
                let (done, top) = (self.asm.label("espera.fin"), self.asm.label("espera.vuelta"));
                self.mem(lo, |f| Movf(f, W));
                self.mem(hi, |f| Iorwf(f, W));
                self.asm.i(Btfsc(STATUS, BIT_Z));
                self.asm.goto(done); // cantidad 0: no espera
                self.asm.place(top);
                self.exact_cycles(per - 9, ws);
                self.asm.i(Movlw(1));
                self.mem(lo, |f| Subwf(f, F));
                self.asm.i(Btfss(STATUS, BIT_C));
                self.mem(hi, |f| Decf(f, F)); // 16 bits: el prestamo baja el byte alto
                self.mem(lo, |f| Movf(f, W));
                self.mem(hi, |f| Iorwf(f, W));
                self.asm.i(Btfss(STATUS, BIT_Z));
                self.asm.goto(top);
                self.asm.i(Nop); // iguala la ultima vuelta: el salto no tomado cuesta 1 ciclo menos
                self.asm.place(done);
            }
        }
        Ok(())
    }

    fn pin_set(&mut self, pin: usize, value: &Operand) -> Result<(), CodegenError> {
        let (reg, bit) = port_reg(&self.m.pins[pin])?;
        match self.bytes(value)?[0] {
            B::Imm(k) => self.asm.i(if k != 0 { Bsf(reg, bit) } else { Bcf(reg, bit) }),
            B::Reg(r) => {
                // sin parpadeos intermedios: se decide antes de tocar el pin
                let (clear, end) = (self.asm.label("pin.clr"), self.asm.label("pin.fin"));
                self.mem(r, |f| Movf(f, W)); // Z = 1 si el valor es 0
                self.asm.i(Btfsc(STATUS, BIT_Z));
                self.asm.goto(clear);
                self.asm.i(Bsf(reg, bit));
                self.asm.goto(end);
                self.asm.place(clear);
                self.asm.i(Bcf(reg, bit));
                self.asm.place(end);
            }
        }
        Ok(())
    }

    /// Los perifericos del SDK estan escritos y probados con los registros del PIC16F887: en otro dispositivo se rechazan, salvo la UART
    /// en los PIC donde ademas se probo (`UART_DEVICES`).
    fn check_peripheral(&self, inst: &pyxpic_ir::ir::Inst) -> Result<(), CodegenError> {
        use pyxpic_ir::ir::Inst as I;
        let what = match inst {
            I::Timer { .. } => "temporizadores",
            I::Adc { .. } => "ADC",
            I::Pwm { .. } => "PWM",
            I::Eeprom { .. } => "EEPROM",
            I::I2c { .. } => "I2C",
            I::Spi { .. } => "SPI",
            I::Comp { .. } => "comparadores",
            I::Uart { .. } if !UART_DEVICES.iter().any(|d| d.eq_ignore_ascii_case(&self.device)) => "UART",
            _ => return Ok(()),
        };
        if self.device.eq_ignore_ascii_case("PIC16F887") {
            return Ok(());
        }
        unsupported(format!("{what} en el {}: por ahora solo GPIO, esperas, registros y el lenguaje (UART en {})", self.device, UART_DEVICES.join(", ")))
    }

    fn mark_live(&mut self, function: usize, alive: &std::collections::HashSet<Place>) {
        let mut locals: Vec<u32> = alive.iter().filter_map(|p| if let Place::Local(i) = p { Some(*i) } else { None }).collect();
        locals.sort_unstable();
        self.asm.items.push(Item::Live(self.live_sets.len() as u32));
        self.live_sets.push((function, locals));
    }

    fn inst(&mut self, inst: &pyxpic_ir::ir::Inst) -> Result<(), CodegenError> {
        self.check_peripheral(inst)?;
        use pyxpic_ir::ir::Inst as I;
        match inst {
            I::Line { file, line } => {
                if self.debug {
                    self.asm.items.push(Item::Mark(*file, *line));
                }
                Ok(())
            }
            I::Copy { dst, src } => self.copy(*dst, src),
            I::Unary { dst, op, src } => self.unary(*dst, *op, src),
            I::Binary { dst, op, lhs, rhs } => self.binary(*dst, *op, lhs, rhs),
            I::Compare { dst, op, lhs, rhs } => self.compare(*dst, *op, lhs, rhs),
            I::Cast { dst, src } => self.cast(*dst, src),
            I::Call { dst, func, args } => self.call_inst(*dst, *func, args),
            I::Delay { unit, amount } => self.delay(*unit, amount),
            I::Timer { call, dst, arg } => self.timer(call, *dst, arg.as_ref()),
            I::Reg { call, dst, arg } => self.reg(call, *dst, arg.as_ref()),
            I::Bits { op, dst, src } => self.bits(*op, *dst, src.as_ref()),
            I::Adc { call, dst } => self.adc(call, *dst),
            I::Comp { call, dst } => self.comp(call, *dst),
            I::Pwm { call, hi, dc } => self.pwm(call, hi.as_ref(), dc.as_ref()),
            I::Eeprom { call, dst, addr, val } => self.eeprom(call, *dst, addr.as_ref(), val.as_ref()),
            I::I2c { call, dst, arg } => self.i2c(call, *dst, arg.as_ref()),
            I::Spi { call, dst, arg } => self.spi(call, *dst, arg.as_ref()),
            I::Uart { call, dst, arg } => self.uart(call, *dst, arg.as_ref()),
            I::RomGet { dst, rom, index } => self.rom_get(*dst, *rom, index),
            I::FuncAddr { .. } | I::CallIndirect { .. } => unsupported("un puntero a funcion sin resolver (falta indirect::resolve antes del backend)"),
            I::AddrOf { dst, target } => self.addr_of(*dst, *target),
            I::Load { dst, ptr } => self.load_ptr(*dst, ptr),
            I::Store { ptr, value } => self.store_ptr(ptr, value),
            I::ArrGet { dst, arr, index } => self.arr_get(*dst, *arr, index),
            I::ArrSet { arr, index, value } => self.arr_set(*arr, index, value),
            I::PinCfg { pin, output } => self.pin_cfg(*pin, *output),
            I::PortCfg { pins, output } => self.port_cfg(pins, *output),
            I::PinSet { pin, value } => self.pin_set(*pin, value),
            I::PinToggle { pin } => {
                let (reg, bit) = port_reg(&self.m.pins[*pin])?;
                self.asm.i(Movlw(1 << bit));
                self.asm.i(Xorwf(reg, F));
                Ok(())
            }
            I::PinGet { dst, pin } => {
                let (reg, bit) = port_reg(&self.m.pins[*pin])?;
                let d = self.regs(*dst)?[0];
                self.mem(d, Clrf);
                self.asm.i(Btfsc(reg, bit));
                self.mem(d, |f| Incf(f, F));
                Ok(())
            }
        }
    }

    fn epilogue_return(&mut self, value: &Option<Operand>) -> Result<(), CodegenError> {
        if let Some(op) = value {
            let b = self.bytes(op)?;
            if b.len() >= 2 {
                self.ld(b[1]);
                let r = self.retv();
                self.st(r);
            }
            for (k, &byte) in b.iter().enumerate().skip(2) {
                self.ld(byte);
                let hi = self.al.ret_hi[self.in_isr() as usize] + (k - 2) as u16;
                self.st(hi);
            }
            self.ld(b[0]); // el byte bajo sale en W
        }
        if self.f().is_interrupt {
            // restaura PCLATH, STATUS (con los bits de banco) y W sin alterar STATUS (ejemplo 14-1, p.219)
            if self.saves_fsr {
                self.asm.i(Movf(self.abi + FSR_TEMP, W));
                self.asm.i(Movwf(FSR));
            }
            self.asm.i(Movf(self.abi + PCLATH_TEMP, W));
            self.asm.i(Movwf(PCLATH));
            self.asm.i(Swapf(self.abi + STATUS_TEMP, W));
            self.asm.i(Movwf(STATUS));
            self.asm.i(Swapf(self.abi + W_TEMP, F));
            self.asm.i(Swapf(self.abi + W_TEMP, W));
            self.asm.i(Retfie);
        } else {
            self.asm.i(Return);
        }
        Ok(())
    }

    /// Cuerpo de una funcion `@asm_function`: se ensambla en su sitio con los parametros y los globales por nombre.
    fn asm_function(&mut self, fi: usize) -> Result<(), CodegenError> {
        let a = self.m.functions[fi].asm.as_ref().expect("funcion de ensamblador");
        let frag = self.assemble_asm(fi, &a.text)?;
        let name = self.m.functions[fi].name.clone();
        let labels: BTreeMap<u32, Label> = frag.targets.iter().map(|&t| (t, self.asm.label(format!("{name}.asm{t}")))).collect();
        for (i, item) in frag.items.iter().enumerate() {
            if let Some(&l) = labels.get(&(i as u32)) {
                self.asm.place(l);
            }
            match item {
                FragItem::Inst(x) => self.asm.i(*x),
                FragItem::Goto(t) => self.asm.goto(labels[t]),
                FragItem::Call(t) => self.asm.call(labels[t]),
            }
        }
        Ok(())
    }

    /// `asm("...")` de C: el texto va en el sitio de la llamada, sin `CALL` ni `RETURN`. Los globales se nombran como en XC8 (`_x`), `BANKSEL _x`
    /// cambia el banco y el bloque deja siempre el banco 0 (la ABI del generador).
    fn inline_asm(&mut self, fi: usize) -> Result<(), CodegenError> {
        let a = self.m.functions[fi].asm.as_ref().expect("funcion de ensamblador");
        let first_line = a.first_line;
        let (mut text, mut touches_bank) = self.expand_banksel(fi, &a.text, first_line)?;
        touches_bank |= text.to_ascii_uppercase().contains("STATUS");
        if touches_bank {
            // lo que el bloque haya dejado en RP0/RP1 se deshace antes de seguir con el codigo generado
            text.push_str("    BCF 3,5\n    BCF 3,6\n");
        }
        text.push_str("    RETURN\n");
        let frag = self.assemble_asm(fi, &text)?;
        let last = frag.items.len() - 1; // el RETURN de arriba: no se emite
        // con otro asm() justo despues el banco seleccionado se queda; si no, los dos BCF de antes del RETURN lo devuelven al banco 0
        let end = if touches_bank && self.keep_bank { last - 2 } else { last };
        if let Some(i) = frag.items[..last].iter().position(|x| matches!(x, FragItem::Inst(Inst::Return | Inst::Retlw(_)))) {
            return Err(CodegenError::Asm(vec![AsmError {
                line: frag.lines[i],
                col: 1,
                code: "ASM007",
                message: "RETURN y RETLW no se usan en asm() en linea: el codigo va dentro de la funcion de C y volveria de ella sin su ABI; usa una funcion @asm_function".into(),
            }]));
        }
        self.inline_sites += 1;
        let site = self.inline_sites;
        let labels: BTreeMap<u32, Label> = frag.targets.iter().map(|&t| (t, self.asm.label(format!("asm{site}.t{t}")))).collect();
        for (i, item) in frag.items[..end].iter().enumerate() {
            if let Some(&l) = labels.get(&(i as u32)) {
                self.asm.place(l);
            }
            match item {
                FragItem::Inst(x) => self.asm.i(*x),
                FragItem::Goto(t) => self.asm.goto(labels[t]),
                FragItem::Call(t) => self.asm.call(labels[t]),
            }
        }
        for i in end..=last {
            if let Some(&l) = labels.get(&(i as u32)) {
                self.asm.place(l); // un salto al final del bloque cae en el codigo que sigue
            }
        }
        Ok(())
    }

    /// Cambia cada `BANKSEL simbolo` / `BANKSEL(simbolo)` del texto por los `BSF`/`BCF` de `STATUS` del banco que da la direccion del simbolo.
    /// Devuelve el texto y si cambio algo.
    fn expand_banksel(&self, fi: usize, text: &str, first_line: usize) -> Result<(String, bool), CodegenError> {
        let ext = self.asm_symbols(fi).0;
        let mut out = String::new();
        let mut changed = false;
        for (n, line) in text.lines().enumerate() {
            let code = line.split(';').next().unwrap_or("").trim();
            let word: String = code.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
            if !word.eq_ignore_ascii_case("BANKSEL") {
                out.push_str(line);
                out.push('\n');
                continue;
            }
            let symbol = code[word.len()..].trim().trim_start_matches('(').trim_end_matches(')').trim();
            let Some(&addr) = ext.get(symbol) else {
                return Err(CodegenError::Asm(vec![AsmError { line: first_line + n, col: 1, code: "ASM005", message: format!("BANKSEL: simbolo '{symbol}' no definido") }]));
            };
            let bank = (addr >> 7) & 3;
            for (bit, mask) in [(5, 1), (6, 2)] {
                out.push_str(&format!("    {} 3,{bit}\n", if bank & mask != 0 { "BSF" } else { "BCF" }));
            }
            changed = true;
        }
        Ok((out, changed))
    }

    /// Los simbolos que ve el ensamblador en linea de `fi` (registros y bits de `<xc.inc>`, `RETV`, globales, `_global` como los nombra XC8, y los
    /// parametros) y las macros de campo (`RB5`).
    fn asm_symbols(&self, fi: usize) -> (BTreeMap<String, i64>, BTreeMap<String, String>) {
        let m = self.m;
        let f = &m.functions[fi];
        let regs: Vec<crate::asm::EnvReg> =
            self.registers.registers.iter().filter(|r| r.physical).map(|r| crate::asm::EnvReg { name: r.name.clone(), addr: r.addresses[0].0, bits: r.bits.clone() }).collect();
        let (syms, macros) = crate::asm::xc_inc(&regs);
        let mut ext: BTreeMap<String, i64> = syms;
        ext.insert("RETV".into(), i64::from(self.abi + RETV_MAIN));
        for (i, g) in m.globals.iter().enumerate() {
            let addr = if g.is_const { g.init as i64 } else { self.al.globals[i] as i64 };
            ext.insert(g.name.clone(), addr);
            ext.entry(format!("_{}", g.name)).or_insert(addr);
        }
        for (i, l) in f.locals.iter().enumerate() {
            ext.insert(l.name.clone(), self.al.locals[&fi][i] as i64); // un parametro oculta a un global del mismo nombre
        }
        (ext, macros)
    }

    /// Ensambla `text` como cuerpo de `fi` con los simbolos de `asm_symbols`.
    fn assemble_asm(&mut self, fi: usize, text: &str) -> Result<crate::asm::Fragment, CodegenError> {
        let m = self.m;
        let f = &m.functions[fi];
        let a = f.asm.as_ref().expect("funcion de ensamblador");
        let (ext, macros) = self.asm_symbols(fi);
        let regs: Vec<crate::asm::EnvReg> =
            self.registers.registers.iter().filter(|r| r.physical).map(|r| crate::asm::EnvReg { name: r.name.clone(), addr: r.addresses[0].0, bits: r.bits.clone() }).collect();
        let syms = crate::asm::xc_inc(&regs).0;
        let reserved = |n: &str| (n == "RETV" || syms.contains_key(n) || macros.contains_key(n)) && text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|w| w == n);
        let mut clashes = Vec::new();
        for g in &m.globals {
            if reserved(&g.name) {
                clashes.push(g.name.clone());
            }
        }
        for l in &f.locals {
            if reserved(&l.name) {
                clashes.push(l.name.clone());
            }
        }
        if !clashes.is_empty() {
            clashes.sort();
            clashes.dedup();
            return Err(CodegenError::Asm(vec![AsmError {
                line: a.first_line,
                col: 1,
                code: "ASM005",
                message: format!(
                    "en '{}': {} coincide(n) con nombres que el ensamblador en linea predefine (los registros y bits del pack, y RETV) y que el bloque usa: renombra el parametro o el global",
                    f.name,
                    clashes.join(", ")
                ),
            }]));
        }
        assemble_fragment_with(text, a.first_line, &ext, &macros, a.inline).map_err(CodegenError::Asm)
    }

    fn function(&mut self, fi: usize, bb_labels: &[Label]) -> Result<(), CodegenError> {
        self.cur = fi;
        let f = self.f();
        let entry = self.fn_labels[&fi];
        self.asm.place(entry);
        if f.asm.is_some() {
            return self.asm_function(fi);
        }
        // con varias paginas el prologo va en el vector (0004h): el GOTO de un vector usaria PCLATH<4:3> de quien fue interrumpido
        if f.is_interrupt && !self.multi {
            self.isr_prologue();
        }
        let live = reachable_blocks(f);
        let order: Vec<usize> = (0..f.blocks.len()).filter(|&b| live[b]).collect();
        for (pos, &b) in order.iter().enumerate() {
            let next = order.get(pos + 1).copied();
            self.asm.place(bb_labels[b]);
            let block = &f.blocks[b];
            let live = self.debug.then(|| overlay::live_before(f));
            for (k, inst) in block.insts.iter().enumerate() {
                if let Some(live) = &live {
                    self.mark_live(fi, &live[b][k]);
                }
                let is_inline = |i: &pyxpic_ir::ir::Inst| matches!(i, pyxpic_ir::ir::Inst::Call { func, .. } if self.m.functions[*func].asm.as_ref().is_some_and(|a| a.inline));
                self.keep_bank = is_inline(inst) && block.insts[k + 1..].iter().find(|i| !matches!(i, pyxpic_ir::ir::Inst::Line { .. })).is_some_and(is_inline);
                self.inst(inst).map_err(|e| match e {
                    CodegenError::Unsupported(s) => CodegenError::Unsupported(format!("{s} (en la funcion '{}')", f.name)),
                    other => other,
                })?;
            }
            if let Some(live) = &live {
                self.mark_live(fi, &live[b][block.insts.len()]);
            }
            match &block.term {
                Terminator::Jump(t) => {
                    if Some(*t) != next {
                        self.asm.goto(bb_labels[*t]);
                    }
                }
                Terminator::Branch { cond, then_bb, else_bb } => {
                    match *cond {
                        Operand::Const { value, .. } => {
                            let t = if value != 0 { then_bb } else { else_bb };
                            if Some(*t) != next {
                                self.asm.goto(bb_labels[*t]);
                            }
                        }
                        Operand::Place(_) => {
                            let c = self.bytes(cond)?;
                            self.ld(c[0]); // MOVF afecta a Z: Z=1 si la condicion es falsa
                            if Some(*then_bb) == next {
                                self.asm.i(Btfsc(STATUS, BIT_Z));
                                self.asm.goto(bb_labels[*else_bb]);
                            } else if Some(*else_bb) == next {
                                self.asm.i(Btfss(STATUS, BIT_Z));
                                self.asm.goto(bb_labels[*then_bb]);
                            } else {
                                self.asm.i(Btfsc(STATUS, BIT_Z));
                                self.asm.goto(bb_labels[*else_bb]);
                                self.asm.goto(bb_labels[*then_bb]);
                            }
                        }
                    }
                }
                Terminator::Return(v) => self.epilogue_return(v)?,
                Terminator::Unreachable => self.asm.i(Sleep),
            }
        }
        Ok(())
    }
}

/// Compila un modulo de IR a una imagen de memoria de programa lista para escribir como HEX.
pub fn compile(m: &Module, opts: &Options) -> Result<Compiled, CodegenError> {
    match compile_mode(m, opts, 0) {
        // no cabe en una pagina de 2048 palabras: se vuelve a generar cargando PCLATH en cada llamada
        Err(CodegenError::TooLarge { .. }) if opts.program_words as usize > PAGE_WORDS => match compile_mode(m, opts, 1) {
            // y si aun no cabe, con las funciones reordenadas por tamano para perder menos flash en el relleno entre paginas
            Err(CodegenError::TooLarge { .. }) => compile_mode(m, opts, 2),
            other => other,
        },
        other => other,
    }
}

/// `mode`: 0 una sola pagina, 1 varias paginas, 2 varias paginas con las funciones reordenadas por tamano.
fn compile_mode(m: &Module, opts: &Options, mode: u8) -> Result<Compiled, CodegenError> {
    let multi = mode > 0;
    if let Some(d) = &m.device {
        if !d.eq_ignore_ascii_case(&opts.device) {
            return Err(CodegenError::Device(format!("el programa declara '{d}' pero se compila para '{}'", opts.device)));
        }
    }
    if opts.ram.first().is_none_or(|r| r.0 >> 7 != 0) {
        return Err(CodegenError::Device("falta el rango de RAM del banco 0".into()));
    }
    let abi = (u16::from(opts.abi_base), u16::from(opts.abi_base) + ABI_BYTES - 1);
    if let Some(&(a, z)) = opts.ram.iter().find(|&&(a, z)| a > z || a >> 7 != z >> 7 || (a & 0x7F <= abi.1 && z & 0x7F >= abi.0) || z > 0x1FF) {
        return Err(CodegenError::Device(format!("rango de RAM invalido {a:#x}-{z:#x}: debe estar dentro de un banco y no tocar el bloque de la ABI ({:#x}-{:#x})", abi.0, abi.1)));
    }
    let main = m.functions.iter().position(|f| f.name == "main").ok_or(CodegenError::NoMain)?;
    let isrs: Vec<usize> = (0..m.functions.len()).filter(|&i| m.functions[i].is_interrupt).collect();
    let inits: Vec<usize> = (0..m.functions.len()).filter(|&i| m.functions[i].is_init).collect();
    let mut roots = vec![main];
    roots.extend(&isrs);
    roots.extend(&inits);
    let live_set = reach(m, &roots);
    let mut live: Vec<usize> = live_set.iter().copied().collect();
    live.sort_unstable();
    let isr_ctx = reach(m, &isrs);

    let al = allocate(m, &live, &isr_ctx, opts)?;
    // el `asm("...")` de C se expande en cada llamada: no tiene cuerpo propio ni etiqueta
    live.retain(|&fi| !m.functions[fi].asm.as_ref().is_some_and(|a| a.inline));
    let saves_fsr = live.iter().filter(|fi| isr_ctx.contains(fi)).any(|&fi| {
        m.functions[fi].blocks.iter().any(|b| {
            b.insts.iter().any(|i| matches!(i, pyxpic_ir::ir::Inst::ArrGet { .. } | pyxpic_ir::ir::Inst::ArrSet { .. } | pyxpic_ir::ir::Inst::Load { .. } | pyxpic_ir::ir::Inst::Store { .. }))
        })
    });
    let mut g = Gen {
        m,
        al,
        device: opts.device.clone(),
        asm: Asm::default(),
        fn_labels: HashMap::new(),
        inline_sites: 0,
        keep_bank: false,
        isr_ctx,
        saves_fsr,
        abi: opts.abi_base,
        osc_calibration: opts.osc_calibration,
        common: opts.common,
        cur: main,
        clock_hz: m.clock_hz,
        cpc: opts.clocks_per_cycle,
        timing: Vec::new(),
        registers: opts.registers.clone(),
        analog_pins: opts.analog_pins.clone(),
        comparator_pins: opts.comparator_pins.clone(),
        uart_report: None,
        rom_labels: HashMap::new(),
        rom_order: Vec::new(),
        rt_labels: HashMap::new(),
        rt_order: Vec::new(),
        force_isr: None,
        multi,
        debug: opts.debug,
        live_sets: Vec::new(),
    };
    for &fi in &live {
        let l = g.asm.label(m.functions[fi].name.clone());
        g.fn_labels.insert(fi, l);
    }
    let startup = g.asm.label("startup");
    let halt = g.asm.label("halt");

    // vectores
    g.asm.items.push(Item::Org(0));
    g.asm.goto(startup);
    g.asm.items.push(Item::Org(4));
    match isrs.as_slice() {
        [] => g.asm.i(Retfie),
        [isr] => {
            let l = g.fn_labels[isr];
            if multi {
                g.isr_prologue();
                g.asm.items.push(Item::PageSet(l));
            }
            g.asm.goto(l);
        }
        _ => return unsupported("mas de una funcion @interrupt"),
    }
    // arranque: inicializa todos los globales (la RAM no esta definida tras el reset), llama a main y duerme
    // (con varias paginas y una interrupcion, el prologo ocupa el vector y el arranque va a continuacion)
    if !(multi && !isrs.is_empty()) {
        g.asm.items.push(Item::Org(5));
    }
    g.asm.place(startup);
    // calibracion de fabrica del oscilador interno: como el arranque de XC8, CALL a la palabra con el RETLW y MOVWF OSCCAL (el valor llega en W)
    if let Some((word, osccal)) = g.osc_calibration {
        g.asm.items.push(Item::Inst(Call(word & 0x7FF)));
        g.banked(osccal, |g, f| g.asm.i(Movwf(f)));
    }
    // oscilador interno: IRCF distinto del 4 MHz del reset. Se escribe OSCCON (SCS = 0: manda FOSC, que ya es el interno) y se espera a
    // que el oscilador este estable (HTS para 8 MHz a 125 kHz, LTS para 31 kHz; DS40001291H p.64)
    if let Some(ircf) = m.clock_source.as_ref().and_then(|c| c.ircf).filter(|&i| i != pyxpic_frontend::clock::IRCF_RESET) {
        let osccon = g.reg_addr("OSCCON")?;
        if osccon >> 7 != 1 {
            return unsupported("OSCCON fuera del banco 1");
        }
        g.write_banked("OSCCON", ircf << 4)?;
        let (_, bit) = g.bit_loc(if ircf == 0 { "LTS" } else { "HTS" })?;
        let wait = g.asm.label("osc.estable");
        g.asm.i(Bsf(STATUS, BIT_RP0));
        g.asm.place(wait);
        g.asm.i(Btfss((osccon & 0x7F) as u8, bit));
        g.asm.goto(wait);
        g.asm.i(Bcf(STATUS, BIT_RP0));
    }
    for (i, gl) in m.globals.iter().enumerate() {
        if gl.is_const || m.persistent.contains(&pyxpic_ir::ir::AddrTarget::Global(i as u32)) || m.overlays.iter().any(|o| o.global as usize == i) {
            continue;
        }
        let n = size(gl.ty)?;
        let addr = g.al.globals[i];
        let v = gl.init.rem_euclid(1i128 << (8 * n.max(1))) as u64;
        for k in 0..n {
            let byte = (v >> (8 * k)) as u8;
            if byte == 0 {
                g.mem(addr + k as u16, Clrf);
            } else {
                g.asm.i(Movlw(byte));
                g.st(addr + k as u16);
            }
        }
    }
    // los arreglos de RAM empiezan en cero (o con su inicializador): hasta 4 elementos con CLRF; mas, un bucle con FSR (sin contador)
    for (ai, (_, n)) in m.arrays.iter().enumerate() {
        if m.persistent.contains(&pyxpic_ir::ir::AddrTarget::Array(ai)) || !g.al.used_arrays.contains(&ai) {
            continue;
        }
        let base = g.al.arrays[ai];
        if let Some(init) = m.array_inits.get(ai).filter(|v| !v.is_empty()) {
            // con valores iniciales: MOVLW/MOVWF por cada elemento distinto de cero (CLRF para los ceros)
            for (k, &byte) in init.iter().enumerate() {
                if byte == 0 {
                    g.mem(base + k as u16, Clrf);
                } else {
                    g.asm.i(Movlw(byte));
                    g.st(base + k as u16);
                }
            }
        } else if *n <= 4 {
            for k in 0..*n {
                g.mem(base + k as u16, Clrf);
            }
        } else {
            let top = g.asm.label("arr.cero");
            g.asm.i(Movlw((base & 0xFF) as u8));
            g.asm.i(Movwf(FSR));
            if base > 0xFF {
                g.asm.i(Bsf(STATUS, BIT_IRP));
            }
            g.asm.place(top);
            g.asm.i(Clrf(INDF));
            g.asm.i(Incf(FSR, F));
            g.asm.i(Movlw(((base + *n as u16) & 0xFF) as u8));
            g.asm.i(Xorwf(FSR, W));
            g.asm.i(Btfss(STATUS, BIT_Z));
            g.asm.goto(top);
            if base > 0xFF {
                g.asm.i(Bcf(STATUS, BIT_IRP));
            }
        }
    }
    let mut ports: Vec<u8> = Vec::new();
    for p in &m.pins {
        let (reg, _) = port_reg(p)?;
        if !ports.contains(&reg) {
            ports.push(reg);
        }
    }
    for reg in ports {
        g.asm.i(Clrf(reg)); // los latches de PORTx quedan indefinidos tras el reset
    }
    for &i in &inits {
        let l = g.fn_labels[&i];
        g.call_to(l); // la funcion @init_device va antes de main
    }
    let main_label = g.fn_labels[&main];
    let main_returns = m.functions[main].blocks.iter().any(|b| matches!(b.term, Terminator::Return(_)));
    if main_returns {
        g.call_to(main_label);
    } else {
        // sin CALL no hay call_to: con varias paginas hay que cargar PCLATH antes del GOTO
        if g.multi {
            g.asm.items.push(Item::PageSet(main_label));
        }
        g.asm.goto(main_label);
    }
    g.asm.place(halt);
    g.asm.i(Sleep);
    g.asm.goto(halt);

    for &fi in &live {
        let f = &m.functions[fi];
        let bb_labels: Vec<Label> = (0..f.blocks.len()).map(|b| g.asm.label(format!("{}.bb{b}", f.name))).collect();
        g.asm.items.push(Item::FuncStart(g.fn_labels[&fi]));
        g.function(fi, &bb_labels)?;
        g.asm.items.push(Item::FuncEnd);
    }
    g.emit_roms();
    g.emit_runtime();

    lower_banks(&mut g.asm)?;
    if mode == 2 {
        reorder_functions(&mut g.asm.items);
    }

    // ---- ensamblado: direcciones y etiquetas ----
    let mut addr_of = vec![None::<u32>; g.asm.names.len()];
    let mut pc = 0u32;
    // (direccion, item, 0 o 1 para las dos palabras de PageSet/PageHere)
    let mut placed: Vec<(u32, &Item, u8)> = Vec::new();
    // palabras de cada funcion (de FuncStart a FuncEnd): con varias paginas no puede cruzar el limite de 2048 palabras
    let item_words = |it: &Item| match it {
        Item::Inst(_) | Item::Goto(_) | Item::Call(_) | Item::HighOf(_) => 1u32,
        Item::PageSet(_) | Item::PageHere => 2,
        _ => 0,
    };
    let mut fsize: HashMap<usize, u32> = HashMap::new();
    let mut open: Option<(usize, u32)> = None;
    for (i, it) in g.asm.items.iter().enumerate() {
        match it {
            Item::FuncStart(_) => open = Some((i, 0)),
            Item::FuncEnd => {
                if let Some((s, n)) = open.take() {
                    fsize.insert(s, n);
                }
            }
            other => {
                if let Some((_, n)) = open.as_mut() {
                    *n += item_words(other);
                }
            }
        }
    }
    // depuracion: (direccion, linea o fin) y (direccion, conjunto de locales vivos o fin), y los tramos de cada funcion
    let mut marks: Vec<(u32, Option<(u16, u32)>)> = Vec::new();
    let mut lives: Vec<(u32, Option<u32>)> = Vec::new();
    let mut current: Option<(usize, u32)> = None;
    let mut spans: Vec<(usize, u32, u32)> = Vec::new();
    for (idx, it) in g.asm.items.iter().enumerate() {
        match it {
            Item::FuncStart(l) => {
                if multi {
                    let n = fsize.get(&idx).copied().unwrap_or(0);
                    if n as usize > PAGE_WORDS {
                        return Err(CodegenError::FunctionTooLarge { name: g.asm.names[*l].clone(), words: n as usize });
                    }
                    if (pc & 0x7FF) + n > 0x800 {
                        pc = (pc + 0x7FF) & !0x7FF; // la funcion empieza en la pagina siguiente
                    }
                }
                current = Some((*l, pc));
            }
            Item::FuncEnd => {
                // los tramos de la ultima linea y de los ultimos locales vivos acaban con la funcion
                marks.push((pc, None));
                lives.push((pc, None));
                if let Some((name, start)) = current.take() {
                    spans.push((name, start, pc));
                }
            }
            Item::PageSet(_) | Item::PageHere => {
                placed.push((pc, it, 0));
                placed.push((pc + 1, it, 1));
                pc += 2;
            }
            Item::Org(a) => pc = *a,
            Item::RomPad(n) => {
                let first = pc + 1;
                if (first & 0xFF) + n > 256 {
                    pc = first | 0xFF; // la primera entrada pasa al siguiente multiplo de 256
                }
            }
            Item::Label(l) => addr_of[*l] = Some(pc),
            Item::Mark(file, line) => marks.push((pc, Some((*file, *line)))),
            Item::Live(set) => lives.push((pc, Some(*set))),
            other => {
                placed.push((pc, other, 0));
                pc += 1;
            }
        }
    }
    let flash_words = placed.len();
    let top = placed.iter().map(|(a, _, _)| *a as usize + 1).max().unwrap_or(0);
    let mut limit = if multi { opts.program_words as usize } else { PAGE_WORDS.min(opts.program_words as usize) };
    // la ultima palabra guarda la calibracion de fabrica del oscilador (RETLW): el programa no la usa
    if let Some((word, _)) = opts.osc_calibration {
        limit = limit.min(word as usize);
    }
    if top > limit {
        return Err(CodegenError::TooLarge { words: top });
    }
    let mut image = Image::new();
    for (a, it, sub) in &placed {
        // los bits 12:11 de la direccion salen de PCLATH<4:3>: la instruccion lleva los 11 bajos
        let page_bit = |page: u32| if *sub == 0 { (page >> 1 & 1, 4u8) } else { (page & 1, 3u8) };
        let inst = match it {
            Item::Inst(i) => *i,
            Item::Goto(l) => Goto((addr_of[*l].expect("etiqueta sin colocar") & 0x7FF) as u16),
            Item::Call(l) => Call((addr_of[*l].expect("etiqueta sin colocar") & 0x7FF) as u16),
            Item::PageSet(_) | Item::PageHere => {
                let page = match it {
                    Item::PageSet(l) => addr_of[*l].expect("etiqueta sin colocar") >> 11 & 3,
                    _ => *a >> 11 & 3,
                };
                let (bit, n) = page_bit(page);
                if bit == 1 {
                    Bsf(PCLATH, n)
                } else {
                    Bcf(PCLATH, n)
                }
            }
            Item::HighOf(l) => Movlw(((addr_of[*l].expect("etiqueta sin colocar") + 1) >> 8 & 0x1F) as u8),
            _ => unreachable!(),
        };
        image.set(*a, inst.encode().expect("operandos validos")).expect("sin solapes");
    }
    for (addr, word) in &opts.config {
        image.set(*addr, *word).expect("config");
    }
    // datos iniciales de la EEPROM: como XC8, un byte por palabra (byte alto 0) desde la palabra 0x2100
    for (offset, bytes) in &m.eeprom {
        for (k, &b) in bytes.iter().enumerate() {
            let at = *offset as usize + k;
            if at >= 256 {
                return unsupported(format!("la EEPROM tiene 256 bytes y los datos llegan a la posicion {at}"));
            }
            image.set(0x2100 + at as u32, u16::from(b)).map_err(|_| CodegenError::Unsupported(format!("la posicion {at} de la EEPROM se define dos veces")))?;
        }
    }

    // ---- listado ----
    let mut by_addr: BTreeMap<u32, Vec<&str>> = BTreeMap::new();
    for (l, a) in addr_of.iter().enumerate() {
        if let Some(a) = a {
            by_addr.entry(*a).or_default().push(&g.asm.names[l]);
        }
    }
    let words: Vec<(u32, u16)> = image.iter().filter(|(a, _)| *a < 0x2000).collect();
    let mut listing = String::new();
    for (a, w) in &words {
        for name in by_addr.get(a).into_iter().flatten() {
            listing.push_str(&format!("{name}:\n"));
        }
        listing.push_str(&disassemble(&[*w], *a));
    }

    let debug = opts.debug.then(|| debug_info(m, &g, &live, &marks, &lives, &spans));
    let globals = m.globals.iter().enumerate().map(|(i, gl)| GlobalSym { name: gl.name.clone(), addr: g.al.globals[i], ty: gl.ty, is_const: gl.is_const }).collect();
    let functions = live.iter().map(|&fi| (m.functions[fi].name.clone(), addr_of[g.fn_labels[&fi]].unwrap())).collect();
    let arrays = m.arrays.iter().enumerate().map(|(i, (n, len))| ArraySym { name: n.clone(), addr: g.al.arrays[i], len: if g.al.used_arrays.contains(&i) { *len } else { 0 } }).collect();
    Ok(Compiled { timing: g.timing, uart: g.uart_report, image, globals, arrays, functions, listing, flash_words, ram_bytes: g.al.used, ram_by_bank: g.al.by_bank, debug })
}

// ---- informacion de depuracion -----------------------------------------------------------------
/// Junta tramos contiguos de `(direccion, valor)`: cada valor vale hasta la siguiente entrada.
fn ranges<T: Copy>(entries: &[(u32, Option<T>)]) -> Vec<(u32, u32, T)> {
    entries
        .iter()
        .enumerate()
        .filter_map(|(i, &(start, value))| {
            let end = entries.get(i + 1).map_or(start, |e| e.0);
            value.filter(|_| end > start).map(|v| (start, end, v))
        })
        .collect()
}

fn debug_info(m: &Module, g: &Gen, live: &[usize], marks: &[(u32, Option<(u16, u32)>)], lives: &[(u32, Option<u32>)], spans: &[(usize, u32, u32)]) -> DebugInfo {
    let mut lines: Vec<LineRange> = ranges(marks).into_iter().map(|(start, end, (file, line))| LineRange { start, end, file, line }).collect();
    lines.sort_by_key(|l| l.start);
    let functions = live
        .iter()
        .filter_map(|&fi| {
            let label = g.fn_labels[&fi];
            spans.iter().find(|s| s.0 == label).map(|&(_, start, end)| DebugFunction { name: m.functions[fi].name.clone(), start, end, is_interrupt: m.functions[fi].is_interrupt })
        })
        .collect();
    let describe = |name: &str, function: Option<&str>, address: u16, ty: Type, kind: VariableKind, live: Option<Vec<(u32, u32)>>| DebugVariable {
        name: name.to_string(),
        function: function.map(str::to_string),
        address,
        bytes: size(ty).unwrap_or(1) as u16,
        signed: ty.is_signed(),
        boolean: ty == Type::Bool,
        kind,
        live,
    };
    let mut variables = Vec::new();
    for (i, gl) in m.globals.iter().enumerate().filter(|(_, gl)| !gl.is_const) {
        variables.push(describe(&gl.name, None, g.al.globals[i], gl.ty, VariableKind::Global, None));
    }
    for (i, (name, len)) in m.arrays.iter().enumerate() {
        let mut v = describe(name, None, g.al.arrays[i], Type::Int { bits: 8, signed: false }, VariableKind::Array, None);
        v.bytes = *len as u16;
        variables.push(v);
    }
    let alive = ranges(lives);
    for &fi in live {
        let f = &m.functions[fi];
        for (i, local) in f.locals.iter().enumerate().filter(|(_, l)| !l.name.is_empty()) {
            // un parametro o local solapado solo tiene su valor mientras esta vivo; los del ensamblador en linea tienen byte propio
            let tracked = f.asm.is_none().then(|| {
                let mut out: Vec<(u32, u32)> = Vec::new();
                for &(start, end, set) in &alive {
                    let (function, locals) = &g.live_sets[set as usize];
                    if *function == fi && locals.binary_search(&(i as u32)).is_ok() {
                        match out.last_mut() {
                            Some(last) if last.1 == start => last.1 = end,
                            _ => out.push((start, end)),
                        }
                    }
                }
                out
            });
            let kind = if i < f.num_params { VariableKind::Parameter } else { VariableKind::Local };
            variables.push(describe(&local.name, Some(&f.name), g.al.locals[&fi][i], local.ty, kind, tracked));
        }
    }
    DebugInfo { files: m.files.clone(), lines, functions, variables }
}

// ---- temporizadores (pyxpic.periph.timer) ---------------------------------------------------------------
// Los registros y bits salen del Device Pack (registers.json) por nombre; ver docs/sdk-timer.md para el
// equivalente en ensamblador de cada operacion.
impl<'a> Gen<'a> {
    fn reg_addr(&self, name: &str) -> Result<u16, CodegenError> {
        self.registers.get(name).map(|r| r.addresses[0].0 as u16).ok_or_else(|| CodegenError::Device(format!("el Device Pack no define el registro {name}")))
    }

    /// (direccion del registro, numero de bit) del bit con nombre `name`.
    fn bit_loc(&self, name: &str) -> Result<(u16, u8), CodegenError> {
        for r in &self.registers.registers {
            if let Some(i) = r.bits.iter().position(|b| b.as_deref() == Some(name)) {
                return Ok((r.addresses[0].0 as u16, i as u8));
            }
        }
        Err(CodegenError::Device(format!("el Device Pack no define el bit {name}")))
    }

    fn bit_pos(&self, name: &str) -> Result<u8, CodegenError> {
        Ok(self.bit_loc(name)?.1)
    }

    /// Direccion de 7 bits de un registro del banco 0 (donde viven los datos del compilador).
    fn reg_bank0(&self, name: &str) -> Result<u8, CodegenError> {
        let a = self.reg_addr(name)?;
        if a > 0x7F {
            return Err(CodegenError::Unsupported(format!("{name} no esta en el banco 0")));
        }
        Ok(a as u8)
    }

    /// Selecciona el banco de `addr`, ejecuta `body` con su desplazamiento de 7 bits y vuelve al banco 0 (ABI).
    fn banked(&mut self, addr: u16, body: impl FnOnce(&mut Self, u8)) {
        let bank = (addr >> 7) & 3;
        if bank & 1 != 0 {
            self.asm.i(Bsf(STATUS, BIT_RP0));
        }
        if bank & 2 != 0 {
            self.asm.i(Bsf(STATUS, BIT_RP1));
        }
        body(self, (addr & 0x7F) as u8);
        if bank & 1 != 0 {
            self.asm.i(Bcf(STATUS, BIT_RP0));
        }
        if bank & 2 != 0 {
            self.asm.i(Bcf(STATUS, BIT_RP1));
        }
    }

    fn bit_op(&mut self, name: &str, set: bool) -> Result<(), CodegenError> {
        let (addr, b) = self.bit_loc(name)?;
        self.banked(addr, |g, f| g.asm.i(if set { Bsf(f, b) } else { Bcf(f, b) }));
        Ok(())
    }

    /// `dst = TABLA[index]` (docs/sdk-tablas.md): una consulta de costo fijo con cualquier indice.
    ///
    /// ```text
    ///   MOVF  index,W
    ///   SUBLW n-1 / BTFSS STATUS,C / CLRW / SUBLW n-1   ; satura un indice >= n a n-1 (4 ciclos; se omite con 256 entradas)
    ///   MOVWF dst                                         ; dst hace de variable temporal: no hay RAM compartida
    ///   MOVLW HIGH(tabla+1) / MOVWF PCLATH                ; ADDWF PCL,F toma PC<12:8> de PCLATH
    ///   MOVF  dst,W / CALL tabla / MOVWF dst
    ///   CLRF  PCLATH                                      ; invariante de la ABI: PCLATH<4:3> = pagina 0
    /// tabla: ADDWF PCL,F / RETLW k0 / RETLW k1 ...        ; las n entradas no cruzan un limite de 256 palabras
    /// ```
    fn rom_get(&mut self, dst: Place, rom: usize, index: &Operand) -> Result<(), CodegenError> {
        let n = self.m.roms[rom].1.len();
        let d = self.regs(dst)?[0];
        let label = match self.rom_labels.get(&rom) {
            Some(&l) => l,
            None => {
                let l = self.asm.label(format!("rom.{}", self.m.roms[rom].0));
                self.rom_labels.insert(rom, l);
                self.rom_order.push(rom);
                l
            }
        };
        match self.bytes(index)?[0] {
            B::Imm(k) => self.asm.i(Movlw(k.min((n - 1) as u8))),
            B::Reg(r) => {
                self.mem(r, |f| Movf(f, W));
                if n < 256 {
                    self.asm.i(Sublw((n - 1) as u8));
                    self.asm.i(Btfss(STATUS, BIT_C));
                    self.asm.i(Clrw);
                    self.asm.i(Sublw((n - 1) as u8));
                }
            }
        }
        self.mem(d, Movwf);
        self.asm.items.push(Item::HighOf(label));
        self.asm.i(Movwf(PCLATH));
        self.mem(d, |f| Movf(f, W));
        self.asm.call(label);
        self.mem(d, Movwf);
        if self.multi {
            self.asm.items.push(Item::PageHere); // solo los bits de pagina: W lleva el valor
        } else {
            self.asm.i(Clrf(PCLATH));
        }
        Ok(())
    }

    /// Las tablas usadas, cada una con `ADDWF PCL,F` y un `RETLW` por entrada.
    fn emit_roms(&mut self) {
        for t in self.rom_order.clone() {
            let values = self.m.roms[t].1.clone();
            self.asm.items.push(Item::RomPad(values.len() as u32));
            self.asm.place(self.rom_labels[&t]);
            self.asm.i(Addwf(PCL, F));
            for v in values {
                self.asm.i(Retlw(v));
            }
        }
    }

    // ---- UART (pyxpic.periph.uart, docs/sdk-uart.md): los registros y bits salen del Device Pack por nombre ----
    fn write_banked(&mut self, name: &str, value: u8) -> Result<(), CodegenError> {
        let addr = self.reg_addr(name)?;
        self.asm.i(Movlw(value));
        self.banked(addr, |g, f| g.asm.i(Movwf(f)));
        Ok(())
    }

    /// `MOVF TXREG` + `NOP`: el NOP es obligatorio, TXIF solo es valido dos ciclos despues de escribir TXREG (p.150).
    fn uart_send(&mut self, arg: &Operand) -> Result<(), CodegenError> {
        let b = self.bytes(arg)?[0];
        let txreg = self.reg_bank0("TXREG")?;
        self.ld(b);
        self.asm.i(Movwf(txreg));
        self.asm.i(Nop);
        Ok(())
    }

    /// `TX9D` = bit 8 del valor (solo el bit 0 del byte alto; lo que sobre se ignora) y luego `TXREG` = byte bajo, con su `NOP`.
    fn uart_send9(&mut self, arg: &Operand) -> Result<(), CodegenError> {
        let bs = self.bytes(arg)?;
        match bs[1] {
            B::Imm(k) => self.bit_op("TX9D", k & 1 != 0)?,
            B::Reg(r) => {
                // sin saltos, de costo fijo: W = bit 0 del byte alto; TX9D = 0 y luego TXSTA |= W (TX9D es el bit 0 de TXSTA)
                let (addr, pos) = self.bit_loc("TX9D")?;
                if pos != 0 {
                    return Err(CodegenError::Unsupported("TX9D no es el bit 0 de su registro".into()));
                }
                self.mem(r, |f| Movf(f, W));
                self.asm.i(Andlw(1));
                self.banked(addr, |g, f| {
                    g.asm.i(Bcf(f, 0));
                    g.asm.i(Iorwf(f, F));
                });
            }
        }
        let txreg = self.reg_bank0("TXREG")?;
        self.ld(bs[0]);
        self.asm.i(Movwf(txreg));
        self.asm.i(Nop);
        Ok(())
    }

    /// `FSR` = byte bajo de la direccion del elemento `index`, con el indice saturado a `len - 1` (igual que las tablas Rom):
    ///
    /// ```text
    ///   MOVF  index,W / SUBLW len-1 / BTFSS STATUS,C / CLRW / SUBLW len-1   ; satura un indice >= len a len-1
    ///   ADDLW base / MOVWF FSR                                              ; 9 ciclos con el indice variable, sin importar el valor
    /// ```
    ///
    /// Un arreglo entero queda dentro de un banco. Con `IRP` = 0 (invariante de la ABI) `FSR` alcanza los bancos 0 y 1; para los bancos
    /// 2 y 3 se pone `IRP` = 1 solo durante el acceso a `INDF` (`indf`).
    fn arr_fsr(&mut self, arr: usize, index: B) {
        let len = self.m.arrays[arr].1;
        let base = (self.al.arrays[arr] & 0xFF) as u8;
        match index {
            B::Imm(k) => {
                self.asm.i(Movlw(base + (k as usize).min(len - 1) as u8));
            }
            B::Reg(r) => {
                self.mem(r, |f| Movf(f, W));
                self.asm.i(Sublw(len as u8 - 1));
                self.asm.i(Btfss(STATUS, BIT_C));
                self.asm.i(Clrw);
                self.asm.i(Sublw(len as u8 - 1));
                self.asm.i(Addlw(base));
            }
        }
        self.asm.i(Movwf(FSR));
    }

    /// Una instruccion sobre `INDF` apuntando al arreglo `arr`.
    fn indf(&mut self, arr: usize, inst: Inst) {
        let high = self.al.arrays[arr] > 0xFF;
        if high {
            self.asm.i(Bsf(STATUS, BIT_IRP));
        }
        self.asm.i(inst);
        if high {
            self.asm.i(Bcf(STATUS, BIT_IRP));
        }
    }

    /// `dst = &objeto`: la direccion (9 bits) como constante de dos bytes.
    fn addr_of(&mut self, dst: Place, target: pyxpic_ir::ir::AddrTarget) -> Result<(), CodegenError> {
        use pyxpic_ir::ir::AddrTarget as T;
        let addr = match target {
            T::Local(i) => self.place_addr(Place::Local(i)),
            T::Global(i) => self.place_addr(Place::Global(i)),
            T::Array(i) => self.al.arrays[i],
        };
        let d = self.regs(dst)?;
        self.ld(B::Imm(addr as u8));
        self.st(d[0]);
        self.ld(B::Imm((addr >> 8) as u8));
        self.st(d[1]);
        Ok(())
    }

    /// `FSR` e `IRP` apuntando a `ptr` (u16: el bit 8 es `IRP`). Devuelve si `IRP` pudo quedar en 1 (hay que borrarlo despues).
    fn point_fsr(&mut self, ptr: &Operand) -> Result<bool, CodegenError> {
        let b = self.bytes(ptr)?;
        self.ld(b[0]);
        self.asm.i(Movwf(FSR));
        match b[1] {
            B::Imm(k) => {
                let high = k & 1 != 0;
                self.asm.i(if high { Bsf(STATUS, BIT_IRP) } else { Bcf(STATUS, BIT_IRP) });
                Ok(high)
            }
            B::Reg(r) => {
                // el byte alto pasa por la RAM comun: entre BTFSC y BSF no puede entrar un cambio de banco
                let s = self.scratch() as u8;
                self.mem(r, |f| Movf(f, W));
                self.asm.i(Movwf(s));
                self.asm.i(Bcf(STATUS, BIT_IRP));
                self.asm.i(Btfsc(s, 0));
                self.asm.i(Bsf(STATUS, BIT_IRP));
                Ok(true)
            }
        }
    }

    /// `dst = *ptr`.
    fn load_ptr(&mut self, dst: Place, ptr: &Operand) -> Result<(), CodegenError> {
        let regs = self.regs(dst)?;
        let high = self.point_fsr(ptr)?;
        for (k, r) in regs.iter().enumerate() {
            if k > 0 {
                self.asm.i(Incf(FSR, F));
            }
            self.asm.i(Movf(INDF, W));
            self.st(*r);
        }
        if high {
            self.asm.i(Bcf(STATUS, BIT_IRP));
        }
        Ok(())
    }

    /// `*ptr = value`.
    fn store_ptr(&mut self, ptr: &Operand, value: &Operand) -> Result<(), CodegenError> {
        let v = self.bytes(value)?;
        let high = self.point_fsr(ptr)?;
        for (k, b) in v.iter().enumerate() {
            if k > 0 {
                self.asm.i(Incf(FSR, F));
            }
            self.ld(*b);
            self.asm.i(Movwf(INDF));
        }
        if high {
            self.asm.i(Bcf(STATUS, BIT_IRP));
        }
        Ok(())
    }

    /// `dst = ARR[index]`: un indice constante es un acceso directo; uno variable, con `FSR` e `INDF`.
    fn arr_get(&mut self, dst: Place, arr: usize, index: &Operand) -> Result<(), CodegenError> {
        let d = self.regs(dst)?[0];
        match self.bytes(index)?[0] {
            B::Imm(k) => {
                let addr = self.al.arrays[arr] + (k as usize).min(self.m.arrays[arr].1 - 1) as u16;
                self.mem(addr, |f| Movf(f, W));
            }
            r => {
                self.arr_fsr(arr, r);
                self.indf(arr, Movf(INDF, W));
            }
        }
        self.st(d);
        Ok(())
    }

    /// `ARR[index] = value`.
    fn arr_set(&mut self, arr: usize, index: &Operand, value: &Operand) -> Result<(), CodegenError> {
        let v = self.bytes(value)?[0];
        match self.bytes(index)?[0] {
            B::Imm(k) => {
                let addr = self.al.arrays[arr] + (k as usize).min(self.m.arrays[arr].1 - 1) as u16;
                self.ld(v);
                self.st(addr);
            }
            r => {
                self.arr_fsr(arr, r);
                self.ld(v);
                self.indf(arr, Movwf(INDF));
            }
        }
        Ok(())
    }

    fn uart_flag(&mut self, flag: &str, dst: Place) -> Result<(), CodegenError> {
        let (addr, bit) = self.bit_loc(flag)?;
        let d = self.regs(dst)?[0];
        self.mem(d, Clrf);
        self.asm.i(Btfsc(addr as u8, bit));
        self.mem(d, |f| Incf(f, F));
        Ok(())
    }

    fn uart_wait(&mut self, flag: &str) -> Result<(), CodegenError> {
        let (addr, bit) = self.bit_loc(flag)?;
        let top = self.asm.label("uart.espera");
        self.asm.place(top);
        self.asm.i(Btfss(addr as u8, bit));
        self.asm.goto(top);
        Ok(())
    }

    fn uart(&mut self, call: &UartCall, dst: Option<Place>, arg: Option<&Operand>) -> Result<(), CodegenError> {
        match call.op {
            UartOp::Start(st) => {
                let brg = st.brg.expect("el frontend resuelve el generador de baudios");
                let hz = self.clock_hz.ok_or_else(|| CodegenError::Device("UART.start necesita el reloj: declara 'CLOCK: Internal' y 'FREQUENCY: 4MHz'".into()))?;
                self.uart_report = Some(UartReport { baud: st.baud, achieved: brg.achieved(hz), error_pct: brg.error_pct(hz), brgh: brg.brgh, brg16: brg.brg16, n: brg.n, fosc_hz: hz });
                // 12.1.1.6 y 12.1.2.8: baudios, modo asincrono (SYNC = 0), SPEN, TXEN y CREN
                if self.registers.get("BAUDCTL").is_some() {
                    self.write_banked("BAUDCTL", (brg.brg16 as u8) << self.bit_pos("BRG16")?)?;
                    self.write_banked("SPBRGH", (brg.n >> 8) as u8)?;
                } else if self.registers.get("TRISC").is_some() {
                    // USART del PIC16F876A: RC6/TX y RC7/RX con su TRIS en 1 (DS39582C p.111)
                    self.bit_op("TRISC6", true)?;
                    self.bit_op("TRISC7", true)?;
                } else {
                    // USART del PIC16F628A: RB1/RX y RB2/TX necesitan su TRIS en 1; el periferico maneja la salida (DS40044G p.73 y p.80)
                    self.bit_op("TRISB1", true)?;
                    self.bit_op("TRISB2", true)?;
                }
                self.write_banked("SPBRG", brg.n as u8)?;
                let txsta = (1u8 << self.bit_pos("TXEN")?) | ((brg.brgh as u8) << self.bit_pos("BRGH")?) | ((st.bits9 as u8) << self.bit_pos("TX9")?);
                self.write_banked("TXSTA", txsta)?;
                let rcsta = (1u8 << self.bit_pos("SPEN")?) | (1u8 << self.bit_pos("CREN")?) | ((st.bits9 as u8) << self.bit_pos("RX9")?);
                self.write_banked("RCSTA", rcsta)?;
            }
            UartOp::Write => {
                self.uart_wait("TXIF")?;
                self.uart_send(arg.expect("Write lleva un byte"))?;
            }
            UartOp::Send => self.uart_send(arg.expect("Send lleva un byte"))?,
            UartOp::WriteText(_) | UartOp::WriteFmt | UartOp::ReadLine(_) | UartOp::WriteBuf(_) => unreachable!("la IR desarma write_text en un bucle"),
            UartOp::Write9 => {
                self.uart_wait("TXIF")?;
                self.uart_send9(arg.expect("Write9 lleva un valor"))?;
            }
            UartOp::Send9 => self.uart_send9(arg.expect("Send9 lleva un valor"))?,
            UartOp::Read9 | UartOp::Recv9 => {
                if call.op == UartOp::Read9 {
                    self.uart_wait("RCIF")?;
                }
                let d = self.regs(dst.expect("Read9/Recv9 llevan destino"))?;
                // RX9D es del caracter que esta a punto de salir del FIFO: se lee ANTES que RCREG, que lo saca (12.1.2.4)
                let (addr, bit) = self.bit_loc("RX9D")?;
                self.mem(d[1], Clrf);
                self.asm.i(Btfsc(addr as u8, bit));
                self.mem(d[1], |f| Incf(f, F));
                let rcreg = self.reg_bank0("RCREG")?;
                self.asm.i(Movf(rcreg, W));
                self.st(d[0]);
            }
            UartOp::Read | UartOp::Recv => {
                if call.op == UartOp::Read {
                    self.uart_wait("RCIF")?;
                }
                let d = self.regs(dst.expect("Read/Recv llevan destino"))?[0];
                let rcreg = self.reg_bank0("RCREG")?;
                self.asm.i(Movf(rcreg, W));
                self.st(d);
            }
            UartOp::TxReady => self.uart_flag("TXIF", dst.expect("TxReady lleva destino"))?,
            UartOp::RxReady => self.uart_flag("RCIF", dst.expect("RxReady lleva destino"))?,
            UartOp::Overrun => self.uart_flag("OERR", dst.expect("Overrun lleva destino"))?,
            UartOp::FramingError => self.uart_flag("FERR", dst.expect("FramingError lleva destino"))?,
            UartOp::Sending => {
                // TRMT esta en el banco 1: se lee con MOVF y se aisla con ANDLW (no se puede saltar entre bancos)
                let d = self.regs(dst.expect("Sending lleva destino"))?[0];
                let (addr, bit) = self.bit_loc("TRMT")?;
                self.mem(d, Clrf);
                self.banked(addr, |g, f| g.asm.i(Movf(f, W)));
                self.asm.i(Andlw(1 << bit));
                self.asm.i(Btfsc(STATUS, BIT_Z)); // TRMT = 0: el registro de desplazamiento esta ocupado
                self.mem(d, |f| Incf(f, F));
            }
            UartOp::ClearOverrun => {
                // OERR solo se borra apagando y volviendo a encender CREN (12.1.2.5)
                self.bit_op("CREN", false)?;
                self.bit_op("CREN", true)?;
            }
        }
        Ok(())
    }

    /// Intrinsecos de `pyxpic.bits`: cada uno es una instruccion (mas guardar el resultado).
    fn bits(&mut self, op: BitsOp, dst: Option<Place>, src: Option<&Operand>) -> Result<(), CodegenError> {
        match op {
            BitsOp::ClearCarry => self.asm.i(Bcf(STATUS, BIT_C)),
            BitsOp::SetCarry => self.asm.i(Bsf(STATUS, BIT_C)),
            BitsOp::Carry => {
                let d = self.regs(dst.expect("Carry lleva destino"))?[0];
                self.mem(d, Clrf);
                self.asm.i(Btfsc(STATUS, BIT_C));
                self.mem(d, |f| Incf(f, F));
            }
            BitsOp::Swap => {
                let d = self.regs(dst.expect("Swap lleva destino"))?[0];
                match self.bytes(src.expect("Swap lleva valor"))?[0] {
                    B::Imm(k) => self.asm.i(Movlw(k.rotate_left(4))),
                    B::Reg(r) if r == d => {
                        self.mem(r, |f| Swapf(f, F));
                        return Ok(());
                    }
                    B::Reg(r) => self.mem(r, |f| Swapf(f, W)),
                }
                self.st(d);
            }
            BitsOp::RolC | BitsOp::RorC => {
                let B::Reg(r) = self.bytes(src.expect("la rotacion lleva una variable"))?[0] else { unreachable!("el verificador exige una variable") };
                let rot = |dest| move |f| if op == BitsOp::RolC { Rlf(f, dest) } else { Rrf(f, dest) };
                match dst.map(|d| self.regs(d)).transpose()? {
                    // `x = rol_c(x)` o `rol_c(x)` suelto: se rota en su sitio, una sola instruccion
                    None => self.mem(r, rot(F)),
                    Some(d) if d[0] == r => self.mem(r, rot(F)),
                    Some(d) => {
                        self.mem(r, rot(W));
                        self.st(d[0]);
                    }
                }
            }
            BitsOp::BitSet(n) | BitsOp::BitClear(n) | BitsOp::BitTest(n) => {
                let regs = self.bytes(src.expect("el bit lleva una variable"))?;
                let B::Reg(r) = regs[(n / 8) as usize] else { unreachable!("el verificador exige una variable") };
                let bit = n % 8;
                match op {
                    BitsOp::BitSet(_) => self.mem(r, |f| Bsf(f, bit)),
                    BitsOp::BitClear(_) => self.mem(r, |f| Bcf(f, bit)),
                    _ => {
                        let d = self.regs(dst.expect("BitTest lleva destino"))?[0];
                        self.mem(d, Clrf);
                        self.mem(r, |f| Btfsc(f, bit));
                        self.mem(d, |f| Incf(f, F));
                    }
                }
            }
        }
        Ok(())
    }

    // ---- ADC (pyxpic.periph.adc, docs/sdk-adc.md): los registros y bits salen del Device Pack por nombre ----
    /// El pin del canal `ANn` como entrada analogica: `TRIS` = 1 y `ANSEL` = 1 (lo usan el ADC y los comparadores).
    fn analog_input(&mut self, n: u8) -> Result<(), CodegenError> {
        let (port, bit) = *self.analog_pins.get(&n).ok_or_else(|| CodegenError::Device(format!("el Device Pack no tiene el canal AN{n}")))?;
        let tris = self.reg_addr(&format!("TRIS{port}"))?;
        self.banked(tris, |g, f| g.asm.i(Bsf(f, bit)));
        self.bit_op(&format!("ANS{n}"), true)
    }

    fn adc_select(&mut self, n: u8) -> Result<(), CodegenError> {
        self.analog_input(n)?;
        // CHS<3:0> en ADCON0 sin tocar el reloj, GO ni ADON
        let adcon0 = self.reg_bank0("ADCON0")?;
        let chs0 = self.bit_pos("CHS0")?;
        self.asm.i(Movf(adcon0, W));
        self.asm.i(Andlw(!(0xF << chs0)));
        self.asm.i(Iorlw(n << chs0));
        self.asm.i(Movwf(adcon0));
        Ok(())
    }

    fn adc_result(&mut self, dst: Place) -> Result<(), CodegenError> {
        let d = self.regs(dst)?;
        let adresh = self.reg_bank0("ADRESH")?;
        let adresl = self.reg_addr("ADRESL")?;
        self.asm.i(Movf(adresh, W));
        self.st(d[1]);
        self.banked(adresl, |g, f| g.asm.i(Movf(f, W)));
        self.st(d[0]);
        Ok(())
    }

    fn adc(&mut self, call: &AdcCall, dst: Option<Place>) -> Result<(), CodegenError> {
        let (go_addr, go_bit) = self.bit_loc("GO_DONE")?;
        match call.op {
            AdcOp::Start(clock) => {
                let clock = clock.expect("el frontend resuelve el reloj del ADC");
                // ADCON1: resultado a la derecha (ADFM), referencias VDD y VSS; ADCON0: reloj, canal 0 y ADC encendido
                let adcon1 = self.reg_addr("ADCON1")?;
                let adfm = 1u8 << self.bit_pos("ADFM")?;
                self.asm.i(Movlw(adfm));
                self.banked(adcon1, |g, f| g.asm.i(Movwf(f)));
                let adcon0 = self.reg_bank0("ADCON0")?;
                let v = ((clock as u8) << self.bit_pos("ADCS0")?) | (1 << self.bit_pos("ADON")?);
                self.asm.i(Movlw(v));
                self.asm.i(Movwf(adcon0));
            }
            AdcOp::Select(n) => self.adc_select(n)?,
            AdcOp::Go => self.bit_op("GO_DONE", true)?,
            AdcOp::Done => {
                let d = self.regs(dst.expect("Done lleva destino"))?[0];
                self.mem(d, Clrf);
                self.asm.i(Btfss(go_addr as u8, go_bit));
                self.mem(d, |f| Incf(f, F));
            }
            AdcOp::Result => self.adc_result(dst.expect("Result lleva destino"))?,
            AdcOp::Read(n) => {
                self.adc_select(n)?;
                let hz = self.clock_hz.ok_or_else(|| CodegenError::Device("ADC.read necesita el reloj (declara 'CLOCK: Internal' y 'FREQUENCY: 4MHz') para la espera de adquisicion".into()))?;
                let cycles = pyxpic_frontend::adc::acquisition_cycles(hz, self.cpc, self.m.adc_acq_ns);
                self.delay(DelayUnit::Cycles, &Operand::Const { value: cycles as i128, ty: Type::Int { bits: 32, signed: false } })?;
                self.bit_op("GO_DONE", true)?;
                let top = self.asm.label("adc.espera");
                self.asm.place(top);
                self.asm.i(Btfsc(go_addr as u8, go_bit));
                self.asm.goto(top);
                self.adc_result(dst.expect("Read lleva destino"))?;
            }
        }
        Ok(())
    }

    // ---- comparadores y CVREF (pyxpic.periph.comparator y pyxpic.periph.vref, docs/sdk-comparador.md): registros y bits del Device Pack por nombre ----
    /// La espera de asentamiento que el datasheet pide tras encender el modulo (`ns`), en ciclos de instruccion exactos.
    fn settle(&mut self, ns: u32) -> Result<(), CodegenError> {
        let hz =
            self.clock_hz.ok_or_else(|| CodegenError::Device("los comparadores y CVREF necesitan el reloj (declara 'CLOCK: Internal' y 'FREQUENCY: 4MHz') para la espera de asentamiento".into()))?;
        let cycles = pyxpic_frontend::adc::acquisition_cycles(hz, self.cpc, ns);
        self.delay(DelayUnit::Cycles, &Operand::Const { value: cycles as i128, ty: Type::Int { bits: 32, signed: false } })
    }

    fn comp(&mut self, call: &CompCall, dst: Option<Place>) -> Result<(), CodegenError> {
        match *call {
            CompCall::Cmp(id, op) => {
                let n = id.n();
                let con0 = self.reg_addr(&format!("CM{n}CON0"))?;
                match op {
                    CompOp::Start { neg, pos, invert } => {
                        // DS40001291H 8.2 (pp.87-90): las entradas como analogicas (TRIS y ANSEL), la referencia (CxR, CxRSEL, FVREN),
                        // CMxCON0 con CxON y, tras la espera del cambio de modo (CM05), la bandera CxIF en 0
                        self.analog_input(pyxpic_frontend::comparator::NEG_INPUTS[neg as usize].1)?;
                        match pos {
                            CmpRef::Pin => self.analog_input(id.pos_pin_an())?,
                            CmpRef::Cvref => self.bit_op(&format!("C{n}RSEL"), true)?,
                            CmpRef::Fixed => {
                                self.bit_op(&format!("C{n}RSEL"), false)?;
                                self.bit_op("FVREN", true)?;
                            }
                        }
                        let mut v = (1u8 << self.bit_pos(&format!("C{n}ON"))?) | neg;
                        if invert {
                            v |= 1 << self.bit_pos(&format!("C{n}POL"))?;
                        }
                        if pos != CmpRef::Pin {
                            v |= 1 << self.bit_pos(&format!("C{n}R"))?;
                        }
                        self.asm.i(Movlw(v));
                        self.banked(con0, |g, f| g.asm.i(Movwf(f)));
                        self.settle(call.settle_ns())?;
                        // leer CMxCON0 borra la condicion de discrepancia (8.4); luego CxIF en 0
                        self.banked(con0, |g, f| g.asm.i(Movf(f, W)));
                        self.bit_op(&format!("C{n}IF"), false)?;
                    }
                    CompOp::Stop => self.bit_op(&format!("C{n}ON"), false)?,
                    CompOp::Out => {
                        let d = self.regs(dst.expect("Out lleva destino"))?[0];
                        let out = self.bit_pos(&format!("C{n}OUT"))?;
                        self.mem(d, Clrf);
                        self.banked(con0, |g, f| g.asm.i(Movf(f, W)));
                        self.asm.i(Andlw(1 << out));
                        self.asm.i(Btfss(STATUS, BIT_Z));
                        self.mem(d, |f| Incf(f, F));
                    }
                }
            }
            CompCall::Cvref(op) => {
                let vrcon = self.reg_addr("VRCON")?;
                match op {
                    CvrefOp::Start { step, low_range } => {
                        // VREN, rango (VRR = 1 es el bajo), VRSS = 0 (VDD a VSS), VROE = 0 (sin sacarla al pin) y VR<3:0>
                        let mut v = (1u8 << self.bit_pos("VREN")?) | step;
                        if low_range {
                            v |= 1 << self.bit_pos("VRR")?;
                        }
                        self.asm.i(Movlw(v));
                        self.banked(vrcon, |g, f| g.asm.i(Movwf(f)));
                        self.settle(call.settle_ns())?;
                    }
                    CvrefOp::Set(step) => {
                        self.banked(vrcon, |g, f| {
                            g.asm.i(Movlw(0xF0));
                            g.asm.i(Andwf(f, W));
                            g.asm.i(Iorlw(step));
                            g.asm.i(Movwf(f));
                        });
                        self.settle(call.settle_ns())?;
                    }
                    CvrefOp::Stop => self.banked(vrcon, |g, f| g.asm.i(Clrf(f))),
                }
            }
        }
        Ok(())
    }

    // ---- I2C maestro (pyxpic.periph.i2c, docs/sdk-i2c.md): registros y bits del Device Pack por nombre ----
    /// Espera (con el banco de `name` seleccionado) a que el bit `name` baje: lo baja el hardware al terminar la operacion.
    fn i2c_wait_clear(&mut self, name: &str) -> Result<(), CodegenError> {
        let (addr, bit) = self.bit_loc(name)?;
        self.banked(addr, |g, f| {
            let top = g.asm.label("i2c.espera");
            g.asm.place(top);
            g.asm.i(Btfsc(f, bit));
            g.asm.goto(top);
        });
        Ok(())
    }

    fn i2c(&mut self, call: &I2cCall, dst: Option<Place>, arg: Option<&Operand>) -> Result<(), CodegenError> {
        match call.op {
            I2cOp::Start(st) => {
                let sspadd = st.sspadd.expect("el frontend resuelve SSPADD");
                let hz = self.clock_hz.ok_or_else(|| CodegenError::Device("I2C.start necesita el reloj: declara 'CLOCK: Internal' y 'FREQUENCY: 4MHz'".into()))?;
                // 13.4: SSPADD fija SCL; SMP (SSPSTAT<7>) activa el control de pendiente solo a 400 kHz
                self.write_banked("SSPADD", sspadd)?;
                self.write_banked("SSPSTAT", if st.slew_control(hz) { 0 } else { 1u8 << self.bit_pos("SMP")? })?;
                // SCL y SDA se dejan como entradas: el modulo maneja los pines
                self.bit_op("TRISC3", true)?;
                self.bit_op("TRISC4", true)?;
                // SSPEN = 1 y SSPM = 1000: maestro I2C (se hace al final, con todo lo demas ya configurado)
                self.write_banked("SSPCON", (1u8 << self.bit_pos("SSPEN")?) | (1u8 << self.bit_pos("SSPM3")?))?;
            }
            I2cOp::Begin | I2cOp::Restart | I2cOp::End => {
                let bit = match call.op {
                    I2cOp::Begin => "SEN",
                    I2cOp::Restart => "RSEN",
                    _ => "PEN",
                };
                self.bit_op(bit, true)?;
                self.i2c_wait_clear(bit)?;
            }
            I2cOp::Write => {
                let b = self.bytes(arg.expect("Write lleva un byte"))?[0];
                let sspbuf = self.reg_bank0("SSPBUF")?;
                self.ld(b);
                self.asm.i(Movwf(sspbuf));
                // R/W vale 1 mientras sale el byte y se lee su ACK (p.176)
                self.i2c_wait_clear("R_W")?;
                if let Some(dst) = dst {
                    let d = self.regs(dst)?[0];
                    let (addr, ackstat) = self.bit_loc("ACKSTAT")?;
                    self.mem(d, Clrf);
                    self.banked(addr, |g, f| g.asm.i(Movf(f, W)));
                    self.asm.i(Andlw(1 << ackstat));
                    // ACKSTAT = 0: el esclavo respondio
                    self.asm.i(Btfsc(STATUS, BIT_Z));
                    self.mem(d, |f| Incf(f, F));
                }
            }
            I2cOp::Read => {
                let ack = arg.expect("Read lleva el ACK");
                // 13.4.9: RCEN recibe un byte y el hardware lo baja al terminar
                self.bit_op("RCEN", true)?;
                self.i2c_wait_clear("RCEN")?;
                let sspbuf = self.reg_bank0("SSPBUF")?;
                self.asm.i(Movf(sspbuf, W)); // se lee siempre: baja BF
                if let Some(dst) = dst {
                    let d = self.regs(dst)?[0];
                    self.mem(d, Movwf);
                }
                // 13.4.10: ACKDT = 0 es ACK, 1 es NACK
                match *ack {
                    Operand::Const { value, .. } => self.bit_op("ACKDT", value == 0)?,
                    Operand::Place(_) => {
                        let b = self.bytes(ack)?[0];
                        self.bit_op("ACKDT", true)?;
                        self.ld(b);
                        self.asm.i(Iorlw(0));
                        let nack = self.asm.label("i2c.nack");
                        self.asm.i(Btfsc(STATUS, BIT_Z));
                        self.asm.goto(nack);
                        self.bit_op("ACKDT", false)?;
                        self.asm.place(nack);
                    }
                }
                self.bit_op("ACKEN", true)?;
                self.i2c_wait_clear("ACKEN")?;
            }
        }
        Ok(())
    }

    // ---- SPI maestro (pyxpic.periph.spi, docs/sdk-spi.md) ----
    fn spi(&mut self, call: &SpiCall, dst: Option<Place>, arg: Option<&Operand>) -> Result<(), CodegenError> {
        match call.op {
            SpiOp::Start(st) => {
                let sspm = st.sspm.expect("el frontend resuelve el divisor");
                // 13.3.2: apagar el modulo antes de reconfigurarlo
                self.write_banked("SSPCON", 0)?;
                self.write_banked("SSPSTAT", if st.cke() { 1u8 << self.bit_pos("CKE")? } else { 0 })?;
                // SCK y SDO salidas, SDI entrada
                self.bit_op("TRISC3", false)?;
                self.bit_op("TRISC4", true)?;
                self.bit_op("TRISC5", false)?;
                let ckp = if st.ckp() { 1u8 << self.bit_pos("CKP")? } else { 0 };
                self.write_banked("SSPCON", (1u8 << self.bit_pos("SSPEN")?) | ckp | sspm)?;
            }
            SpiOp::Transfer => {
                let b = self.bytes(arg.expect("Transfer lleva un byte"))?[0];
                let sspbuf = self.reg_bank0("SSPBUF")?;
                self.ld(b);
                self.asm.i(Movwf(sspbuf));
                let (addr, bf) = self.bit_loc("BF")?;
                self.banked(addr, |g, f| {
                    let top = g.asm.label("spi.espera");
                    g.asm.place(top);
                    g.asm.i(Btfss(f, bf));
                    g.asm.goto(top);
                });
                // se lee siempre: baja BF para el siguiente intercambio
                self.asm.i(Movf(sspbuf, W));
                if let Some(dst) = dst {
                    let d = self.regs(dst)?[0];
                    self.mem(d, Movwf);
                }
            }
        }
        Ok(())
    }

    // ---- EEPROM de datos (pyxpic.periph.eeprom, docs/sdk-eeprom.md): registros y bits del Device Pack por nombre ----
    fn eeprom(&mut self, call: &EepromCall, dst: Option<Place>, addr: Option<&Operand>, val: Option<&Operand>) -> Result<(), CodegenError> {
        let (eeadr, eedat, eecon1, eecon2) = (self.reg_addr("EEADR")?, self.reg_addr("EEDAT")?, self.reg_addr("EECON1")?, self.reg_addr("EECON2")?);
        let (eepgd, rd, wr, wren, wrerr) = (self.bit_pos("EEPGD")?, self.bit_pos("RD")?, self.bit_pos("WR")?, self.bit_pos("WREN")?, self.bit_pos("WRERR")?);
        match call.op {
            EepromOp::Read => {
                // DS40001291H 10.1.2: direccion en EEADR, EEPGD = 0 (memoria de datos), RD = 1 y el dato esta en EEDAT al ciclo siguiente
                let a = self.bytes(addr.expect("Read lleva direccion"))?[0];
                self.ld(a);
                self.banked(eeadr, |g, f| g.asm.i(Movwf(f)));
                self.banked(eecon1, |g, f| {
                    g.asm.i(Bcf(f, eepgd));
                    g.asm.i(Bsf(f, rd));
                });
                self.banked(eedat, |g, f| g.asm.i(Movf(f, W)));
                let d = self.regs(dst.expect("Read lleva destino"))?[0];
                self.st(d);
            }
            EepromOp::Write | EepromOp::StartWrite => {
                // 10.1.3: EEADR y EEDAT, EEPGD = 0, WREN = 1, interrupciones fuera, 55h y AAh a EECON2, WR = 1
                let a = self.bytes(addr.expect("Write lleva direccion"))?[0];
                self.ld(a);
                self.banked(eeadr, |g, f| g.asm.i(Movwf(f)));
                let v = self.bytes(val.expect("Write lleva valor"))?[0];
                self.ld(v);
                self.banked(eedat, |g, f| g.asm.i(Movwf(f)));
                // EEIF en 0 (sube al terminar la escritura) y WRERR en 0 (la escritura anterior ya se reviso)
                self.bit_op("EEIF", false)?;
                self.banked(eecon1, |g, f| {
                    g.asm.i(Bcf(f, eepgd));
                    g.asm.i(Bcf(f, wrerr));
                    g.asm.i(Bsf(f, wren));
                });
                let (_, gie) = self.bit_loc("GIE")?;
                let intcon = self.reg_bank0("INTCON")?;
                let (con1, con2) = ((eecon1 & 0x7F) as u8, (eecon2 & 0x7F) as u8);
                let seq = |g: &mut Self| {
                    g.asm.i(Movlw(0x55));
                    g.asm.i(Movwf(con2));
                    g.asm.i(Movlw(0xAA));
                    g.asm.i(Movwf(con2));
                    g.asm.i(Bsf(con1, wr));
                };
                // banco 3 (EECON1 y EECON2); las interrupciones solo se inhabilitan, y se vuelven a habilitar, si estaban habilitadas:
                // dentro de una interrupcion GIE ya esta en 0 y no se debe activar (AN576: se comprueba que GIE quede en 0)
                self.asm.i(Bsf(STATUS, BIT_RP0));
                self.asm.i(Bsf(STATUS, BIT_RP1));
                let plain = self.asm.label("ee.sin_irq");
                let done = self.asm.label("ee.fin");
                let recheck = self.asm.label("ee.gie");
                self.asm.i(Btfss(intcon, gie));
                self.asm.goto(plain);
                self.asm.i(Bcf(intcon, gie));
                self.asm.place(recheck);
                self.asm.i(Btfsc(intcon, gie));
                self.asm.goto(recheck);
                seq(self);
                self.asm.i(Bsf(intcon, gie));
                self.asm.goto(done);
                self.asm.place(plain);
                seq(self);
                self.asm.place(done);
                // WREN se baja ya: no afecta a la escritura en curso (10.1.3) y deja la proteccion contra escrituras accidentales puesta
                self.asm.i(Bcf(con1, wren));
                if call.op == EepromOp::Write {
                    let wait = self.asm.label("ee.espera");
                    self.asm.place(wait);
                    self.asm.i(Btfsc(con1, wr));
                    self.asm.goto(wait);
                }
                self.asm.i(Bcf(STATUS, BIT_RP0));
                self.asm.i(Bcf(STATUS, BIT_RP1));
            }
            EepromOp::Busy | EepromOp::Failed => {
                let (bit, d) = (if call.op == EepromOp::Busy { wr } else { wrerr }, self.regs(dst.expect("la consulta lleva destino"))?[0]);
                self.mem(d, Clrf);
                self.banked(eecon1, |g, f| g.asm.i(Movf(f, W)));
                self.asm.i(Andlw(1 << bit));
                self.asm.i(Btfss(STATUS, BIT_Z));
                self.mem(d, |f| Incf(f, F));
            }
        }
        Ok(())
    }

    // ---- PWM de los modulos CCP (pyxpic.periph.pwm, docs/sdk-pwm.md): registros y bits del Device Pack por nombre ----
    fn pwm(&mut self, call: &PwmCall, hi: Option<&Operand>, dc: Option<&Operand>) -> Result<(), CodegenError> {
        let n = call.pwm.ccp();
        let (ccpcon, ccprl) = (self.reg_bank0(&format!("CCP{n}CON"))?, self.reg_bank0(&format!("CCPR{n}L"))?);
        match call.op {
            PwmOp::Start(timing, duty) => {
                let t = timing.expect("el frontend resuelve el periodo del PWM");
                let pin = call.pwm.pin();
                let tris = self.reg_addr(&format!("TRIS{}", &pin[1..2]))?;
                let pin_bit: u8 = pin[2..].parse().expect("el pin es RPn");
                let (t2con, ton) = (self.reg_bank0("T2CON")?, self.bit_pos("TMR2ON")?);
                let (pir1, tmr2if) = self.bit_loc("TMR2IF")?;
                // DS40001291H 11.5.7: 1. el pin como entrada (sin salida mientras se configura)
                self.banked(tris, |g, f| g.asm.i(Bsf(f, pin_bit)));
                // 2. el periodo en PR2
                let pr2 = self.reg_addr("PR2")?;
                self.asm.i(Movlw(t.pr2));
                self.banked(pr2, |g, f| g.asm.i(Movwf(f)));
                // 3. y 4. modo PWM (CCPxM = 11xx, P1M = 00 en CCP1: una salida) con el ciclo de trabajo inicial
                self.asm.i(Movlw((duty >> 2) as u8));
                self.asm.i(Movwf(ccprl));
                let mode = (1 << self.bit_pos(&format!("CCP{n}M3"))?) | (1 << self.bit_pos(&format!("CCP{n}M2"))?) | (((duty & 3) as u8) << self.bit_pos(&format!("DC{n}B0"))?);
                self.asm.i(Movlw(mode));
                self.asm.i(Movwf(ccpcon));
                // 5. TMR2IF en 0 y Timer2 encendido con su prescaler; si ya corre (el otro modulo PWM) no se toca T2CON: escribirlo
                //    borra el preescalador y alargaria un periodo del otro modulo
                self.bit_op("TMR2IF", false)?;
                let running = self.asm.label("pwm.corre");
                self.asm.i(Btfsc(t2con, ton));
                self.asm.goto(running);
                self.asm.i(Movlw((t.t2ckps() << self.bit_pos("T2CKPS0")?) | (1 << ton)));
                self.asm.i(Movwf(t2con));
                self.asm.place(running);
                // 6. esperar a que empiece un periodo nuevo (TMR2IF) y solo entonces habilitar la salida
                let wait = self.asm.label("pwm.espera");
                self.asm.place(wait);
                self.asm.i(Btfss(pir1 as u8, tmr2if));
                self.asm.goto(wait);
                self.bit_op("TMR2IF", false)?;
                self.banked(tris, |g, f| g.asm.i(Bcf(f, pin_bit)));
            }
            PwmOp::Duty => {
                // CCPRxL = ocho bits altos; DCxB (CCPxCON<5:4>) = los dos bajos, sin tocar el modo
                let hi = self.bytes(hi.expect("Duty lleva hi"))?[0];
                self.ld(hi);
                self.asm.i(Movwf(ccprl));
                let dc0 = self.bit_pos(&format!("DC{n}B0"))?;
                self.asm.i(Movlw(!(3 << dc0)));
                self.asm.i(Andwf(ccpcon, F));
                match self.bytes(dc.expect("Duty lleva dc"))?[0] {
                    B::Imm(k) => self.asm.i(Movlw((k & 3) << dc0)),
                    B::Reg(r) => {
                        // 0..3 -> bits 5:4 (el nibble bajo pasa al alto)
                        debug_assert_eq!(dc0, 4);
                        self.mem(r, |f| Swapf(f, W));
                        self.asm.i(Andlw(3 << dc0));
                    }
                }
                self.asm.i(Iorwf(ccpcon, F));
            }
            PwmOp::Stop => self.asm.i(Clrf(ccpcon)),
        }
        Ok(())
    }

    // ---- rutinas de runtime: * // % y desplazamientos por una cantidad variable (docs/sdk-runtime.md) ----

    /// Base del bloque de trabajo de las rutinas del contexto actual: A, B y R (de `rt_w` bytes cada uno), CNT, M y SGN.
    fn rt_base(&self) -> u16 {
        if self.in_isr() {
            self.al.rt[1]
        } else {
            self.al.rt[0]
        }
    }

    fn rt_label(&mut self, isr: bool, kind: u8, n: usize) -> Label {
        if let Some(&l) = self.rt_labels.get(&(isr, kind, n)) {
            return l;
        }
        let name = match kind {
            0 => "mul",
            1 => "divmod",
            _ => "sdivmod",
        };
        let l = self.asm.label(format!("rt.{name}{}{}", n * 8, if isr { ".isr" } else { "" }));
        self.rt_labels.insert((isr, kind, n), l);
        self.rt_order.push((isr, kind, n));
        l
    }

    /// Un paso de desplazamiento de un bit sobre `d` (byte bajo primero).
    fn shift_step(&mut self, d: &[u16], op: BinOp, signed: bool) {
        match (op, signed) {
            (BinOp::Shl, _) => {
                self.asm.i(Bcf(STATUS, BIT_C));
                for &r in d {
                    self.mem(r, |f| Rlf(f, F));
                }
            }
            (_, false) => {
                self.asm.i(Bcf(STATUS, BIT_C));
                for &r in d.iter().rev() {
                    self.mem(r, |f| Rrf(f, F));
                }
            }
            (_, true) => {
                let hi = *d.last().unwrap();
                self.mem(hi, |f| Rlf(f, W)); // C = signo
                for &r in d.iter().rev() {
                    self.mem(r, |f| Rrf(f, F));
                }
            }
        }
    }

    /// Desplazamiento constante optimizado: mueve bytes completos y rota solo el resto de bits.
    /// La derecha con signo conserva la ruta anterior para no cambiar su extension de signo.
    fn shift_const(&mut self, d: &[u16], l: &[B], op: BinOp, k: usize) {
        let n = d.len();
        let width = n * 8;
        if k >= width {
            for &r in d {
                self.mem(r, Clrf);
            }
            return;
        }
        let bytes = k / 8;
        if op == BinOp::Shl {
            for i in (0..n).rev() {
                if i >= bytes {
                    self.ld(l[i - bytes]);
                    self.st(d[i]);
                } else {
                    self.mem(d[i], Clrf);
                }
            }
        } else {
            for i in 0..n {
                if i + bytes < n {
                    self.ld(l[i + bytes]);
                    self.st(d[i]);
                } else {
                    self.mem(d[i], Clrf);
                }
            }
        }
        for _ in 0..(k % 8) {
            self.shift_step(d, op, false);
        }
    }

    /// `x << n` / `x >> n` con `n` en una variable: un bucle en linea (sin CALL ni RAM propia; usa el byte de trabajo del
    /// contexto). La cantidad se acota al ancho del tipo: un desplazamiento de `8 * bytes` o mas da 0 (o el signo).
    fn var_shift(&mut self, d: &[u16], op: BinOp, signed: bool, lhs: &Operand, rhs: &Operand) -> Result<(), CodegenError> {
        let l = self.bytes(lhs)?;
        for i in 0..d.len() {
            self.ld(l[i]);
            self.st(d[i]);
        }
        let s0 = self.scratch();
        let rb = self.bytes(rhs)?;
        self.ld(rb[0]);
        self.st(s0);
        if let Some(&hi) = rb.get(1) {
            // un byte alto distinto de cero es una cantidad enorme
            let ok = self.asm.label("shift.cnt");
            match hi {
                B::Reg(r) => self.mem(r, |f| Movf(f, F)),
                B::Imm(k) => {
                    self.asm.i(Movlw(k));
                    self.asm.i(Iorlw(0));
                }
            }
            self.asm.i(Btfsc(STATUS, BIT_Z));
            self.asm.goto(ok);
            self.asm.i(Movlw(0xFF));
            self.st(s0);
            self.asm.place(ok);
        }
        let width = (8 * d.len()) as u8;
        let (capped, top, done) = (self.asm.label("shift.cap"), self.asm.label("shift.lazo"), self.asm.label("shift.fin"));
        self.asm.i(Movlw(width));
        self.mem(s0, |f| Subwf(f, W)); // C = (cantidad >= ancho)
        self.asm.i(Btfss(STATUS, BIT_C));
        self.asm.goto(capped);
        self.asm.i(Movlw(width));
        self.st(s0);
        self.asm.place(capped);
        self.asm.place(top);
        self.mem(s0, |f| Movf(f, F));
        self.asm.i(Btfsc(STATUS, BIT_Z));
        self.asm.goto(done);
        self.shift_step(d, op, signed);
        self.mem(s0, |f| Decf(f, F));
        self.asm.goto(top);
        self.asm.place(done);
        Ok(())
    }

    /// `*`, `//` y `%`: un desplazamiento o una mascara si el operando constante es una potencia de 2; si no, una llamada a la
    /// rutina del contexto, con los operandos en su bloque de RAM y el resultado leido de el.
    fn runtime_binop(&mut self, dst: Place, op: BinOp, lhs: &Operand, rhs: &Operand) -> Result<(), CodegenError> {
        let d = self.regs(dst)?;
        let n = d.len();
        let ty = self.m.place_ty(self.f(), dst);
        let konst = |o: &Operand| if let Operand::Const { value, .. } = o { Some(*value) } else { None };
        let (lk, rk) = (konst(lhs), konst(rhs));
        let kind = pyxpic_frontend::routine_for(op, ty, lk, rk);
        if kind.is_none() {
            let bits = (8 * n) as u32;
            match op {
                BinOp::Mul => {
                    // el operando constante es 0 o 2^k: se borra o se desplaza
                    let (c, other) = match lk {
                        Some(c) => (c, rhs),
                        None => (rk.expect("uno de los dos operandos es constante"), lhs),
                    };
                    let o = self.bytes(other)?;
                    match pyxpic_frontend::pow2_exp(c) {
                        Some(k) if k < bits => {
                            for i in 0..n {
                                self.ld(o[i]);
                                self.st(d[i]);
                            }
                            self.shift_const(&d, &o, BinOp::Shl, k as usize);
                        }
                        _ => {
                            for &r in &d {
                                self.mem(r, Clrf);
                            }
                        }
                    }
                }
                _ => {
                    let k = pyxpic_frontend::pow2_exp(rk.unwrap()).unwrap();
                    let l = self.bytes(lhs)?;
                    if op == BinOp::Div {
                        for i in 0..n {
                            self.ld(l[i]);
                            self.st(d[i]);
                        }
                        self.shift_const(&d, &l, BinOp::Shr, k as usize);
                    } else {
                        let mask = (1u64 << k) - 1;
                        for i in 0..n {
                            self.ld(l[i]);
                            self.asm.i(Andlw((mask >> (8 * i)) as u8));
                            self.st(d[i]);
                        }
                    }
                }
            }
            return Ok(());
        }
        let kind = kind.unwrap();
        let kind_id = match kind {
            pyxpic_frontend::RtKind::Mul => 0u8,
            pyxpic_frontend::RtKind::UDiv => 1,
            pyxpic_frontend::RtKind::SDiv => 2,
        };
        let isr = self.in_isr();
        let label = self.rt_label(isr, kind_id, n);
        let base = self.rt_base();
        let w = self.al.rt_w[self.in_isr() as usize] as u16;
        let (a, b, r) = (base, base + w, base + 2 * w);
        let (l, rr) = (self.bytes(lhs)?, self.bytes(rhs)?);
        for i in 0..n {
            self.ld(l[i]);
            self.st(a + i as u16);
            self.ld(rr[i]);
            self.st(b + i as u16);
        }
        self.call_to(label);
        // la multiplicacion y el modulo dejan el resultado en R; el cociente queda en A
        let from = if op == BinOp::Div { a } else { r };
        for i in 0..n {
            self.mem(from + i as u16, |f| Movf(f, W));
            self.st(d[i]);
        }
        Ok(())
    }

    /// Las rutinas pedidas, una copia por contexto (la memoria de trabajo es estatica y la interrupcion puede entrar a mitad).
    fn emit_runtime(&mut self) {
        let mut i = 0;
        while i < self.rt_order.len() {
            let (isr, kind, n) = self.rt_order[i];
            i += 1;
            self.force_isr = Some(isr);
            let base = if isr { self.al.rt[1] } else { self.al.rt[0] };
            let w = self.al.rt_w[isr as usize] as u16;
            let (a, b, r, cnt, m, sgn) = (base, base + w, base + 2 * w, base + 3 * w, base + 3 * w + 1, base + 3 * w + 2);
            let label = self.rt_labels[&(isr, kind, n)];
            self.asm.items.push(Item::FuncStart(label));
            self.asm.place(label);
            match kind {
                0 => self.emit_mul(n, a, b, r, cnt, m),
                1 => self.emit_udivmod(n, a, b, r, cnt, m),
                _ => {
                    let udiv = self.rt_label(isr, 1, n); // la division con signo llama a la sin signo
                    self.emit_sdivmod(n, a, b, r, sgn, udiv);
                }
            }
            self.asm.items.push(Item::FuncEnd);
        }
        self.force_isr = None;
    }

    fn emit_mul(&mut self, n: usize, a: u16, b: u16, r: u16, cnt: u16, m: u16) {
        for i in 0..n as u16 {
            self.mem(r + i, Clrf);
        }
        self.asm.i(Movlw(8 * n as u8));
        self.st(cnt);
        let top = self.asm.label("mul.lazo");
        self.asm.place(top);
        self.asm.i(Bcf(STATUS, BIT_C));
        for i in (0..n as u16).rev() {
            self.mem(b + i, |f| Rrf(f, F)); // C = bit bajo del multiplicador
        }
        self.mem(m, Clrf);
        self.asm.i(Btfsc(STATUS, BIT_C));
        self.mem(m, |f| Comf(f, F)); // M = 0xFF si el bit es 1
        for i in 0..n as u16 {
            if i > 0 && (i as usize) + 1 < n {
                // byte intermedio: el acarreo de entrada se suma aparte para no perder el de salida (como en `add_mid`)
                let s0 = self.scratch();
                self.asm.i(Movlw(0));
                self.asm.i(Btfsc(STATUS, BIT_C));
                self.asm.i(Movlw(1));
                self.st(s0);
                self.mem(a + i, |f| Movf(f, W));
                self.mem(m, |f| Andwf(f, W));
                self.mem(r + i, |f| Addwf(f, F));
                self.asm.i(Movlw(0));
                self.asm.i(Btfsc(STATUS, BIT_C));
                self.asm.i(Movlw(2));
                self.mem(s0, |f| Addwf(f, F));
                self.mem(s0, |f| Movf(f, W));
                self.asm.i(Andlw(1));
                self.mem(r + i, |f| Addwf(f, F));
                self.mem(s0, |f| Btfsc(f, 1));
                self.asm.i(Bsf(STATUS, BIT_C));
                continue;
            }
            self.mem(a + i, |f| Movf(f, W));
            self.mem(m, |f| Andwf(f, W));
            if i > 0 {
                self.asm.i(Btfsc(STATUS, BIT_C));
                self.asm.i(Addlw(1));
            }
            self.mem(r + i, |f| Addwf(f, F)); // R += A si el bit es 1
        }
        self.asm.i(Bcf(STATUS, BIT_C));
        for i in 0..n as u16 {
            self.mem(a + i, |f| Rlf(f, F));
        }
        self.mem(cnt, |f| Decfsz(f, F));
        self.asm.goto(top);
        self.asm.i(Return);
    }

    /// Division por restas con restauracion: el cociente se forma en A, el resto en R. Con divisor 0 todos los
    /// bits del cociente son 1 y el resto es el dividendo.
    fn emit_udivmod(&mut self, n: usize, a: u16, b: u16, r: u16, cnt: u16, m: u16) {
        for i in 0..n as u16 {
            self.mem(r + i, Clrf);
        }
        self.asm.i(Movlw(8 * n as u8));
        self.st(cnt);
        let (top, skip) = (self.asm.label("div.lazo"), self.asm.label("div.sig"));
        self.asm.place(top);
        self.asm.i(Bcf(STATUS, BIT_C));
        for i in 0..n as u16 {
            self.mem(a + i, |f| Rlf(f, F)); // el bit alto del dividendo sale por C...
        }
        for i in 0..n as u16 {
            self.mem(r + i, |f| Rlf(f, F)); // ...y entra por el bit bajo del resto; C = bit que se pierde del resto
        }
        self.mem(m, Clrf);
        self.asm.i(Btfsc(STATUS, BIT_C));
        self.mem(m, |f| Incf(f, F));
        let (rb, bb): (Vec<B>, Vec<B>) = ((0..n as u16).map(|i| B::Reg(r + i)).collect(), (0..n as u16).map(|i| B::Reg(b + i)).collect());
        self.sub_flags(&rb, &bb, false); // C = (R >= B)
        self.asm.i(Btfsc(STATUS, BIT_C));
        self.mem(m, |f| Incf(f, F));
        self.mem(m, |f| Movf(f, F));
        self.asm.i(Btfsc(STATUS, BIT_Z));
        self.asm.goto(skip); // R < B: no se resta
        let rregs: Vec<u16> = (0..n as u16).map(|i| r + i).collect();
        self.addsub_bytes(false, &rregs, &rb, &bb); // R -= B
        self.mem(a, |f| Bsf(f, 0)); // bit del cociente
        self.asm.place(skip);
        self.mem(cnt, |f| Decfsz(f, F));
        self.asm.goto(top);
        self.asm.i(Return);
    }

    fn neg_bytes(&mut self, x: u16, n: usize) {
        for i in 0..n as u16 {
            self.mem(x + i, |f| Comf(f, F));
        }
        self.mem(x, |f| Incf(f, F));
        // el acarreo del +1 sube mientras el byte anterior dio 0 (Z)
        for i in 1..n as u16 {
            self.asm.i(Btfsc(STATUS, BIT_Z));
            self.mem(x + i, |f| Incf(f, F));
        }
    }

    /// Division con signo: trunca hacia cero y el resto lleva el signo del dividendo (como C). Con divisor 0, igual que sin signo.
    fn emit_sdivmod(&mut self, n: usize, a: u16, b: u16, r: u16, sgn: u16, udiv: Label) {
        let hi = (n - 1) as u16;
        let (nz, apos, bpos, n1, n2) = (self.asm.label("sdiv.nz"), self.asm.label("sdiv.ap"), self.asm.label("sdiv.bp"), self.asm.label("sdiv.q"), self.asm.label("sdiv.r"));
        self.mem(b, |f| Movf(f, W));
        for i in 1..n as u16 {
            self.mem(b + i, |f| Iorwf(f, W));
        }
        self.asm.i(Btfss(STATUS, BIT_Z));
        self.asm.goto(nz);
        for i in 0..n as u16 {
            self.mem(a + i, |f| Movf(f, W));
            self.st(r + i); // resto = dividendo
            self.asm.i(Movlw(0xFF));
            self.st(a + i); // cociente = todo unos
        }
        self.asm.i(Return);
        self.asm.place(nz);
        self.mem(sgn, Clrf);
        self.mem(a + hi, |f| Btfss(f, 7));
        self.asm.goto(apos);
        self.neg_bytes(a, n);
        self.asm.i(Movlw(3));
        self.st(sgn);
        self.asm.place(apos);
        self.mem(b + hi, |f| Btfss(f, 7));
        self.asm.goto(bpos);
        self.neg_bytes(b, n);
        self.asm.i(Movlw(1));
        self.mem(sgn, |f| Xorwf(f, F));
        self.asm.place(bpos);
        self.call_to(udiv);
        self.mem(sgn, |f| Btfss(f, 0));
        self.asm.goto(n1);
        self.neg_bytes(a, n);
        self.asm.place(n1);
        self.mem(sgn, |f| Btfss(f, 1));
        self.asm.goto(n2);
        self.neg_bytes(r, n);
        self.asm.place(n2);
        self.asm.i(Return);
    }

    /// Acceso a un registro por su direccion de 9 bits: el banco lo pone `banked` y se vuelve al banco 0 (ABI).
    fn reg(&mut self, call: &RegCall, dst: Option<Place>, arg: Option<&Operand>) -> Result<(), CodegenError> {
        let addr = call.addr;
        let mask = call.bit.map_or(0, |b| 1u8 << b);
        match call.op {
            RegOp::Read => {
                let d = self.regs(dst.expect("Read lleva destino"))?[0];
                self.banked(addr, |g, f| g.asm.i(Movf(f, W)));
                self.st(d);
            }
            RegOp::Write => {
                let b = self.bytes(arg.expect("Write lleva valor"))?;
                self.ld(b[0]);
                self.banked(addr, |g, f| g.asm.i(Movwf(f)));
            }
            RegOp::Set => self.banked(addr, |g, f| g.asm.i(Bsf(f, call.bit.unwrap()))),
            RegOp::Clear => self.banked(addr, |g, f| g.asm.i(Bcf(f, call.bit.unwrap()))),
            RegOp::Toggle => {
                self.asm.i(Movlw(mask));
                self.banked(addr, |g, f| g.asm.i(Xorwf(f, F)));
            }
            RegOp::Value => {
                // el bit se aisla con ANDLW porque entre el BTFSC y el resultado habria que cambiar de banco
                let d = self.regs(dst.expect("Value lleva destino"))?[0];
                self.mem(d, Clrf);
                self.banked(addr, |g, f| g.asm.i(Movf(f, W)));
                self.asm.i(Andlw(mask));
                self.asm.i(Btfss(STATUS, BIT_Z));
                self.mem(d, |f| Incf(f, F));
            }
        }
        Ok(())
    }

    fn timer_flag(t: TimerId) -> &'static str {
        match t {
            TimerId::T0 => "T0IF",
            TimerId::T1 => "TMR1IF",
            TimerId::T2 => "TMR2IF",
        }
    }

    fn timer_enable(t: TimerId) -> &'static str {
        match t {
            TimerId::T0 => "T0IE",
            TimerId::T1 => "TMR1IE",
            TimerId::T2 => "TMR2IE",
        }
    }

    fn timer(&mut self, call: &TimerCall, dst: Option<Place>, arg: Option<&Operand>) -> Result<(), CodegenError> {
        let t = call.timer;
        match call.op {
            TimerOp::Start(st) => match t {
                TimerId::T0 => self.t0_start(&st),
                TimerId::T1 => self.t1_start(&st),
                TimerId::T2 => self.t2_start(&st),
            },
            TimerOp::Stop => match t {
                TimerId::T1 => self.bit_op("TMR1ON", false),
                TimerId::T2 => self.bit_op("TMR2ON", false),
                TimerId::T0 => unsupported("TMR0.stop no existe en el hardware"),
            },
            TimerOp::Value => {
                let d = self.regs(dst.expect("Value lleva destino"))?;
                match t {
                    TimerId::T0 | TimerId::T2 => {
                        let r = self.reg_bank0(if t == TimerId::T0 { "TMR0" } else { "TMR2" })?;
                        self.asm.i(Movf(r, W));
                        self.st(d[0]);
                    }
                    TimerId::T1 => {
                        // lectura de 16 bits coherente: H, L, H; si H cambio entre las dos lecturas se repite (DS40001291H 6.5.1)
                        let (h, l) = (self.reg_bank0("TMR1H")?, self.reg_bank0("TMR1L")?);
                        let retry = self.asm.label("tmr1.read");
                        self.asm.place(retry);
                        self.asm.i(Movf(h, W));
                        self.st(d[1]);
                        self.asm.i(Movf(l, W));
                        self.st(d[0]);
                        self.asm.i(Movf(h, W));
                        self.mem(d[1], |f| Subwf(f, W));
                        self.asm.i(Btfss(STATUS, BIT_Z));
                        self.asm.goto(retry);
                    }
                }
                Ok(())
            }
            TimerOp::Set => {
                let b = self.bytes(arg.expect("Set lleva valor"))?;
                match t {
                    TimerId::T0 | TimerId::T2 => {
                        let r = self.reg_bank0(if t == TimerId::T0 { "TMR0" } else { "TMR2" })?;
                        self.ld(b[0]);
                        self.st(r.into());
                    }
                    TimerId::T1 => {
                        // se pone a cero el byte bajo antes de escribir el alto para que un acarreo no ensucie la escritura
                        let (h, l) = (self.reg_bank0("TMR1H")?, self.reg_bank0("TMR1L")?);
                        self.asm.i(Clrf(l));
                        self.ld(b[1]);
                        self.st(h.into());
                        self.ld(b[0]);
                        self.st(l.into());
                    }
                }
                Ok(())
            }
            TimerOp::Expired => {
                let (addr, bit) = self.bit_loc(Self::timer_flag(t))?;
                if addr > 0x7F {
                    return unsupported("la bandera del temporizador no esta en el banco 0");
                }
                let d = self.regs(dst.expect("Expired lleva destino"))?[0];
                self.mem(d, Clrf);
                self.asm.i(Btfsc(addr as u8, bit));
                self.mem(d, |f| Incf(f, F));
                Ok(())
            }
            TimerOp::Clear => self.bit_op(Self::timer_flag(t), false),
            TimerOp::InterruptOn => {
                self.bit_op(Self::timer_enable(t), true)?;
                if t != TimerId::T0 {
                    self.bit_op("PEIE", true)?; // las interrupciones de perifericos pasan por PEIE
                }
                Ok(())
            }
            TimerOp::InterruptOff => self.bit_op(Self::timer_enable(t), false),
        }
    }

    /// Timer0: bits de OPTION_REG uno a uno (no se pisa RBPU ni INTEDG) y la secuencia del datasheet para
    /// cambiar la asignacion del preescalador (ejemplos 5-1 y 5-2, p.76).
    fn t0_start(&mut self, st: &TimerStart) -> Result<(), CodegenError> {
        let opt = self.reg_addr("OPTION_REG")?;
        let (t0cs, t0se, psa) = (self.bit_pos("T0CS")?, self.bit_pos("T0SE")?, self.bit_pos("PSA")?);
        let external = st.source == TimerSource::T0cki;
        let edge_falling = external && st.falling;
        if st.prescaler >= 2 {
            let ps = (st.prescaler.trailing_zeros() - 1) as u8; // 2 -> 000 ... 256 -> 111
            self.asm.i(Clrwdt);
            self.banked(opt, |g, f| {
                g.asm.i(if external { Bsf(f, t0cs) } else { Bcf(f, t0cs) });
                g.asm.i(if edge_falling { Bsf(f, t0se) } else { Bcf(f, t0se) });
                g.asm.i(Movlw(0xF0)); // conserva RBPU, INTEDG, T0CS y T0SE; pone PSA = 0 y PS<2:0>
                g.asm.i(Andwf(f, W));
                g.asm.i(Iorlw(ps));
                g.asm.i(Movwf(f));
            });
        } else {
            // 1:1: el preescalador pasa al WDT (PSA = 1)
            let tmr0 = self.reg_bank0("TMR0")?;
            self.asm.i(Clrwdt);
            self.asm.i(Clrf(tmr0)); // pone a cero TMR0 y el preescalador
            self.banked(opt, |g, f| {
                g.asm.i(Bsf(f, psa));
                g.asm.i(Clrwdt);
                g.asm.i(if external { Bsf(f, t0cs) } else { Bcf(f, t0cs) });
                g.asm.i(if edge_falling { Bsf(f, t0se) } else { Bcf(f, t0se) });
                g.asm.i(Movlw(0xF8));
                g.asm.i(Andwf(f, W));
                g.asm.i(Iorlw(0x05)); // el valor del ejemplo 5-1: el preescalador del WDT a 1:32
                g.asm.i(Movwf(f));
            });
            // Movwf(f) borra PSA con la mascara 0xF8 solo en los bits PS; PSA queda en 1 porque 0xF8 lo conserva
        }
        Ok(())
    }

    /// Timer1: todo T1CON se escribe de una vez (todos sus bits son de Timer1); la fuente de la compuerta
    /// (T1GSS) esta en CM2CON1.
    fn t1_start(&mut self, st: &TimerStart) -> Result<(), CodegenError> {
        let external = st.source != TimerSource::Internal;
        let mut v: u8 = 0;
        for (name, on) in [("TMR1ON", true), ("TMR1CS", external), ("T1SYNC", external && !st.sync), ("T1OSCEN", st.source == TimerSource::T1osc)] {
            if on {
                v |= 1 << self.bit_pos(name)?; // T1SYNC = 1: no sincronizar
            }
        }
        v |= (st.prescaler.trailing_zeros() as u8) << self.bit_pos("T1CKPS0")?; // 1,2,4,8 -> 0..3
        if let Some(g) = st.gate {
            v |= 1 << self.bit_pos("TMR1GE")?;
            if g.active_high {
                v |= 1 << self.bit_pos("T1GINV")?;
            }
            let gss = g.source == GateSource::T1g;
            self.bit_op("T1GSS", gss)?;
            if gss {
                self.bit_op("ANS13", false)?; // RB5/AN13/T1G arranca como analogico
            }
        }
        let t1con = self.reg_bank0("T1CON")?;
        self.asm.i(Movlw(v));
        self.asm.i(Movwf(t1con));
        Ok(())
    }

    /// Timer2: TMR2 a cero, PR2 y despues T2CON con TMR2ON; el periodo de la bandera es
    /// `prescaler * (PR2 + 1) * postscaler` ciclos de instruccion.
    fn t2_start(&mut self, st: &TimerStart) -> Result<(), CodegenError> {
        let (tmr2, t2con) = (self.reg_bank0("TMR2")?, self.reg_bank0("T2CON")?);
        let pr2 = self.reg_addr("PR2")?;
        let ckps: u8 = match st.prescaler {
            1 => 0,
            4 => 1,
            _ => 2,
        };
        let v = (((st.postscaler - 1) as u8) << self.bit_pos("TOUTPS0")?) | (1 << self.bit_pos("TMR2ON")?) | (ckps << self.bit_pos("T2CKPS0")?);
        self.asm.i(Clrf(tmr2)); // escribir T2CON no pone a cero TMR2 (p.83)
        self.asm.i(Movlw(st.period as u8));
        self.banked(pr2, |g, f| g.asm.i(Movwf(f)));
        self.asm.i(Movlw(v));
        self.asm.i(Movwf(t2con));
        Ok(())
    }
}
