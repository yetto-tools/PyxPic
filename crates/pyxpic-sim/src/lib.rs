//! Motor del simulador de PyxPic: sin código de interfaz.
//!
//! - [`time`]: tiempo de simulación en picosegundos y cola de eventos.
//! - [`rng`]: generador reproducible con un flujo por propósito (la misma semilla da la misma corrida).
//! - [`bus`]: el mapa de datos de un PIC construido desde `devices/<chip>/` (`registers.json`, `memory.json` y `simregs.json`):
//!   reset por tipo, bits implementados y acceso por bit. **Todo acceso pasa por el bus**, con la ruta (directo, indirecto...) a la vista de los periféricos.
//! - [`core`]: un núcleo por familia. Cada acceso a memoria lleva su marca de tiempo dentro del ciclo de instrucción (lectura en Q2, escritura en Q4).
//!
//! No depende de `pyxpic-pic14`: es una implementación independiente que se compara con el simulador viejo en `pyxpic-sim-conformance`.

pub mod bus;
pub mod core;
pub mod rng;
pub mod time;

pub use bus::{Bus, Fill, NoPeripherals, Path, Peripherals, ResetKind};
pub use time::SimTime;
