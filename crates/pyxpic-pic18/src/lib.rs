//! Backend PIC18 de PyxPic. Por ahora solo el codificador: las 75 instrucciones del juego clásico (DS39632E, tabla 26-2), sin el
//! juego extendido (`XINST = OFF`). Las direcciones de programa (`addr`) y los desplazamientos (`offset`) van en palabras de 16 bits.

pub mod isa;

pub use isa::{EncodeError, Instr};
