//! IR tipada e independiente del destino.
//!
//! Modelo de memoria: no hay pila de datos. Cada local/parametro es un slot
//! estatico (el backend decide su direccion y banco). Los temporales son
//! registros virtuales que el backend asigna.

pub use pyxpic_frontend::ast::{BinOp, CmpOp};
pub use pyxpic_frontend::{
    AdcCall, AdcOp, BitsOp, CmpId, CmpRef, CompCall, CompOp, CvrefOp, DelayUnit, EepromCall, EepromOp, I2cCall, I2cOp, PwmCall, PwmId, PwmOp, PwmTiming, RegCall, RegOp, SpiCall, SpiOp, TimerCall,
    TimerId, TimerOp, TimerStart, Type, UartCall, UartOp,
};

pub type BlockId = usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum UnaryOp {
    Neg,
    Invert,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Place {
    Temp(u32),
    Local(u32),
    Global(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Operand {
    Const { value: i128, ty: Type },
    Place(Place),
}

/// Lo que apunta un `AddrOf`: una variable de RAM o un arreglo (su primer byte).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AddrTarget {
    Local(u32),
    Global(u32),
    Array(usize),
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Inst {
    /// Marca de depuracion (solo al compilar con informacion de depuracion): lo que sigue sale de esta linea del fuente `Module::files[file]`.
    /// No lee ni escribe nada y no genera codigo.
    Line {
        file: u16,
        line: u32,
    },
    Copy {
        dst: Place,
        src: Operand,
    },
    /// El tipo de la operacion es el de `dst`.
    Unary {
        dst: Place,
        op: UnaryOp,
        src: Operand,
    },
    /// Aritmetica modular en el tipo de `dst`. En desplazamientos `rhs` es un entero sin signo.
    Binary {
        dst: Place,
        op: BinOp,
        lhs: Operand,
        rhs: Operand,
    },
    /// `dst` es bool; `lhs` y `rhs` tienen el mismo tipo.
    Compare {
        dst: Place,
        op: CmpOp,
        lhs: Operand,
        rhs: Operand,
    },
    /// Conversion explicita (trunca/extiende) del tipo de `src` al de `dst`.
    Cast {
        dst: Place,
        src: Operand,
    },
    Call {
        dst: Option<Place>,
        func: usize,
        args: Vec<Operand>,
    },
    /// `RD0.output()` / `RD0.input()`: direccion del pin (y pasarlo a digital si era analogico).
    PinCfg {
        pin: usize,
        output: bool,
    },
    /// `PORTD.output()` / `PORTD.input()`: la direccion de todos los pines (del mismo puerto) y pasarlos a digital, con una sola escritura por registro.
    PortCfg {
        pins: Vec<usize>,
        output: bool,
    },
    /// `RD0.on()/off()/value(x)`: escribe el latch del pin (`value` es bool o u8; distinto de 0 = alto).
    PinSet {
        pin: usize,
        value: Operand,
    },
    PinToggle {
        pin: usize,
    },
    /// `RD0.value()`: lee el nivel del pin como u8 (0 o 1).
    PinGet {
        dst: Place,
        pin: usize,
    },
    /// Espera activa de `amount` en la unidad dada. Con `Cycles` y `Us` la cantidad es una constante; con `Ms` y `S`, una
    /// constante o un u16. El backend la convierte en ciclos de instruccion exactos segun el reloj.
    Delay {
        unit: DelayUnit,
        amount: Operand,
    },
    /// Operacion sobre un temporizador (`TMR2.start(...)`, `TMR1.value()`...). `dst` recibe el resultado de `Value`
    /// (u8/u16) y `Expired` (bool); `arg` es el valor de `Set`.
    Timer {
        call: TimerCall,
        dst: Option<Place>,
        arg: Option<Operand>,
    },
    /// Acceso a un registro (`STATUS.read()`, `OPTION_REG.write(v)`, `STATUS.Z.set()`...). `dst` recibe el resultado de
    /// `Read` y `Value` (u8); `arg` es el valor de `Write`.
    Reg {
        call: RegCall,
        dst: Option<Place>,
        arg: Option<Operand>,
    },
    /// Intrinseco de `pyxpic.bits`. `src` es la variable (o el valor de `Swap`); `dst` recibe el resultado de `Swap`, `RolC`,
    /// `RorC` (u8), `Carry` y `BitTest` (bool). `BitSet`/`BitClear` modifican `src` en su sitio.
    Bits {
        op: BitsOp,
        dst: Option<Place>,
        src: Option<Operand>,
    },
    /// `dst = TABLA[index]`: lectura de una tabla constante de la memoria de programa. Un indice mayor que el ultimo
    /// devuelve la ultima entrada (el backend lo comprueba; la consulta cuesta lo mismo con cualquier indice).
    RomGet {
        dst: Place,
        rom: usize,
        index: Operand,
    },
    /// `dst = &funcion`: el numero (u8, desde 1; 0 es "ninguna") de una funcion cuya direccion se toma. Lo asigna `indirect::resolve` al final
    /// del enlace, cuando se sabe que funciones tienen la direccion tomada en todo el programa.
    FuncAddr {
        dst: Place,
        func: usize,
    },
    /// Llamada por un puntero a funcion: `ptr` (u8) es un numero de `FuncAddr`. `indirect::resolve` la cambia por una cadena de comparaciones y
    /// llamadas directas a las funciones con la misma firma (`ret`, `params`); un numero que no es de ninguna deja `dst` en 0.
    CallIndirect {
        dst: Option<Place>,
        ptr: Operand,
        args: Vec<Operand>,
        ret: Type,
        params: Vec<Type>,
    },
    /// `dst = &objeto`: la direccion de datos (9 bits, en un u16) de una variable o arreglo. Una local cuya direccion se toma no comparte RAM
    /// con otras (el reparto la trata como siempre viva) y el optimizador no la sigue.
    AddrOf {
        dst: Place,
        target: AddrTarget,
    },
    /// `dst = *ptr`: lee `size(dst)` bytes (bajo primero) desde la direccion `ptr` (u16) de la RAM de datos. Sin comprobacion de rango:
    /// como en C, un puntero malo lee lo que haya.
    Load {
        dst: Place,
        ptr: Operand,
    },
    /// `*ptr = value`: escribe `size(value)` bytes (bajo primero) en la direccion `ptr` (u16).
    Store {
        ptr: Operand,
        value: Operand,
    },
    /// `dst = ARREGLO[index]`: un indice mayor que la capacidad se satura a la ultima posicion (comportamiento definido).
    ArrGet {
        dst: Place,
        arr: usize,
        index: Operand,
    },
    /// `ARREGLO[index] = value`, con el mismo indice saturado: nunca escribe fuera del arreglo.
    ArrSet {
        arr: usize,
        index: Operand,
        value: Operand,
    },
    /// Operacion del ADC (`ADC.start()`, `ADC.read(AN0)`...). `dst` recibe el resultado de `Done` (bool), `Result` y `Read` (u16).
    Adc {
        call: AdcCall,
        dst: Option<Place>,
    },
    /// Operacion de un modulo PWM (`PWM1.start(...)`, `PWM1.duty(v)`, `PWM1.stop()`). En `Duty`, `hi` es `CCPRxL` (los ocho bits
    /// altos del ciclo de trabajo) y `dc` es `DCxB` (los dos bajos, 0 a 3): el IR ya los separo, ambos u8.
    Pwm {
        call: PwmCall,
        hi: Option<Operand>,
        dc: Option<Operand>,
    },
    /// Operacion de la EEPROM de datos (`EEPROM.read(a)`, `EEPROM.write(a, v)`...). `addr` y `val` son u8; `dst` recibe el resultado
    /// de `Read` (u8) y de `Busy`/`Failed` (bool).
    Eeprom {
        call: EepromCall,
        dst: Option<Place>,
        addr: Option<Operand>,
        val: Option<Operand>,
    },
    /// Operacion del I2C maestro (`I2C.begin()`, `I2C.write(b)`...). `arg` es el byte de `Write` (u8); `dst` recibe su ACK (bool, `true` si el
    /// esclavo respondio). En `Read`, `arg` es el ACK que se responde (bool) y `dst` el byte recibido (u8). Todas esperan a que el MSSP termine, asi que el bus queda en reposo al volver.
    I2c {
        call: I2cCall,
        dst: Option<Place>,
        arg: Option<Operand>,
    },
    /// Operacion del SPI maestro. `arg` es el byte de `Transfer` (u8) y `dst` recibe el byte que llego a la vez (u8). Espera a que termine.
    Spi {
        call: SpiCall,
        dst: Option<Place>,
        arg: Option<Operand>,
    },
    /// Operacion de un comparador (`CMP1.start(...)`, `CMP1.out()`, `CMP1.stop()`) o de CVREF (`CVREF.start(step=8)`...). `dst` recibe el
    /// resultado de `Out` (bool).
    Comp {
        call: CompCall,
        dst: Option<Place>,
    },
    /// Operacion de la UART (`UART.start(baud=9600)`, `UART.write(x)`...). `arg` es el byte de `Write`/`Send`; `dst` recibe
    /// el resultado de `Read`/`Recv` (u8) y de las consultas de bandera (bool).
    Uart {
        call: UartCall,
        dst: Option<Place>,
        arg: Option<Operand>,
    },
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Terminator {
    Jump(BlockId),
    Branch {
        cond: Operand,
        then_bb: BlockId,
        else_bb: BlockId,
    },
    Return(Option<Operand>),
    /// Fin de camino que el frontend garantiza inalcanzable.
    Unreachable,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Block {
    pub insts: Vec<Inst>,
    pub term: Terminator,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Local {
    pub name: String,
    pub ty: Type,
    pub is_param: bool,
}

/// Cuerpo de una funcion `@asm_function`: texto ensamblador que el backend ensambla en su sitio.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct AsmBlock {
    pub text: String,
    /// Linea del fuente donde empieza `text`, para ubicar los errores del ensamblador.
    pub first_line: usize,
    /// `asm("...")` de C: el backend pone el texto en el sitio de cada llamada, sin `CALL` ni `RETURN`, y `text` no lleva `RETURN` al final.
    #[serde(default)]
    pub inline: bool,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Function {
    pub name: String,
    pub is_interrupt: bool,
    /// Funcion `@init_device`: el arranque la ejecuta antes de `main`.
    pub is_init: bool,
    /// Los primeros `num_params` locales son los parametros, en orden.
    pub num_params: usize,
    pub ret: Type,
    pub locals: Vec<Local>,
    pub temps: Vec<Type>,
    /// El bloque 0 es la entrada.
    pub blocks: Vec<Block>,
    /// Funcion `@asm_function`: su cuerpo es ensamblador (y `blocks` solo tiene un bloque vacio).
    pub asm: Option<AsmBlock>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Global {
    pub name: String,
    pub ty: Type,
    pub init: i128,
    pub is_const: bool,
}

/// Una funcion cuya direccion es el valor inicial de `target` (una variable, o un byte de un arreglo en `offset`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct InitFunc {
    pub target: AddrTarget,
    pub offset: usize,
    pub func: usize,
}

/// Pin de E/S usado por el programa (importado de `pyxpic.periph.gpio`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Pin {
    pub name: String,
    pub port: char,
    pub bit: u8,
    /// Canal analogico `ANn`, si el pin lo tiene.
    pub analog: Option<u8>,
}

/// Una variable que comparte RAM con otra, como los miembros de una `union`: `global` ocupa los bytes `offset..` de `base` (little-endian). `base` no es a su vez
/// un overlay y las dos son escalares enteros de RAM; el que ocupa los bytes es `base`, que es el que se reserva y se inicializa.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Overlay {
    pub global: u32,
    pub base: u32,
    pub offset: u16,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Module {
    /// Los archivos fuente a los que se refieren las marcas `Inst::Line`.
    pub files: Vec<String>,
    pub globals: Vec<Global>,
    /// Adquisicion del ADC en nanosegundos (`ADC.start(acquisition_us=...)`; por defecto el valor tipico de 11,5 us).
    pub adc_acq_ns: u32,
    /// Tablas constantes: nombre y entradas (u8).
    pub roms: Vec<(String, Vec<u8>)>,
    /// Arreglos de RAM (`buf: uint8[16]`): nombre y capacidad. Empiezan en cero.
    pub arrays: Vec<(String, usize)>,
    /// Los valores iniciales de cada arreglo; vacio si empieza en cero.
    pub array_inits: Vec<Vec<u8>>,
    /// Valores iniciales que son la direccion de una funcion (`void (*f)(void) = g;`): `indirect::resolve` los escribe en la variable o arreglo.
    pub init_funcs: Vec<InitFunc>,
    /// Variables y arreglos `__persistent`: el arranque no los pone a cero ni les da su valor inicial (conservan lo que tengan tras un reinicio).
    #[serde(default)]
    pub persistent: Vec<AddrTarget>,
    /// Variables y arreglos en una direccion de datos fija (`__at(0x30)`, `@ 0x30`).
    #[serde(default)]
    pub absolute: Vec<(AddrTarget, u16)>,
    /// Variables que comparten bytes con otra (`PICAXE`: `w0` es `b1:b0`).
    #[serde(default)]
    pub overlays: Vec<Overlay>,
    /// Datos iniciales de la EEPROM (`__eeprom`, `__EEPROM_DATA`): (direccion en la EEPROM, bytes). Van al `.hex`, no al arranque.
    #[serde(default)]
    pub eeprom: Vec<(u16, Vec<u8>)>,
    pub functions: Vec<Function>,
    pub pins: Vec<Pin>,
    /// Dispositivo declarado en el programa (`from pyxpic.device import PIC16F887`).
    pub device: Option<String>,
    /// Reloj efectivo (declarado o el del dispositivo por defecto).
    pub clock_hz: Option<u32>,
    pub clock_defaulted: bool,
    /// La fuente del reloj declarada con `CLOCK: Internal` + `FREQUENCY` (y las demas fuentes): fija `FOSC` y `OSCCON`.
    pub clock_source: Option<pyxpic_frontend::ClockSource>,
}

impl Module {
    pub fn operand_ty(&self, f: &Function, op: &Operand) -> Type {
        match op {
            Operand::Const { ty, .. } => *ty,
            Operand::Place(p) => self.place_ty(f, *p),
        }
    }

    pub fn place_ty(&self, f: &Function, p: Place) -> Type {
        match p {
            Place::Temp(i) => f.temps[i as usize],
            Place::Local(i) => f.locals[i as usize].ty,
            Place::Global(i) => self.globals[i as usize].ty,
        }
    }
}
