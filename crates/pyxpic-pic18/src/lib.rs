//! Backend PIC18 de PyxPic. El generador de código (IR → PIC18), el codificador y el simulador: las 75 instrucciones del juego clásico (DS39632E, tabla 26-2), sin el
//! juego extendido (`XINST = OFF`). Las direcciones de programa (`addr`) y los desplazamientos (`offset`) van en palabras de 16 bits.

pub mod codegen;
pub mod decode;
pub mod isa;
pub mod sim;

pub use codegen::{compile, is_supported, CodegenError, Compiled, Options};
pub use decode::decode;
pub use isa::{EncodeError, Instr};
pub use sim::Sim;
