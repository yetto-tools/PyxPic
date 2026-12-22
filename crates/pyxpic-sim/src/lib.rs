//! Motor del simulador de PyxPic: sin código de interfaz.
//!
//! - [`time`]: tiempo de simulación en picosegundos y cola de eventos.
//! - [`rng`]: generador reproducible con un flujo por propósito (la misma semilla da la misma corrida).
//! - [`bus`]: el mapa de datos de un PIC construido desde `devices/<chip>/` (`registers.json`, `memory.json` y `simregs.json`):
//!   reset por tipo, bits implementados y acceso por bit. **Todo acceso pasa por el bus**, con la ruta (directo, indirecto...) a la vista de los periféricos.
//! - [`analog`] y [`adc`]: el entorno analógico (alimentación, temperatura, fuentes) y el ADC con su modelo de muestreo y errores.
//! - [`lines`] y [`eusart`]: las señales de los pines como formas de onda y el EUSART asíncrono que las usa.
//! - [`ccp`]: captura, comparación y PWM con los flancos de la salida como forma de onda.
//! - [`comparator`]: los comparadores, CVREF, la referencia fija y el latch SR.
//! - [`eeprom`]: la EEPROM de datos (secuencia 55h/AAh, escritura temporizada, WRERR, desgaste).
//! - [`periph`]: los periféricos (Timer0/1/2 y el perro guardián por ahora), construidos desde los datos del chip y vistos por todas las rutas de acceso.
//! - [`system`]: el chip entero (núcleo + bus + periféricos) con las interrupciones, SLEEP y el perro guardián.
//! - [`core`]: un núcleo por familia. Cada acceso a memoria lleva su marca de tiempo dentro del ciclo de instrucción (lectura en Q2, escritura en Q4).
//!
//! No depende de `pyxpic-pic14`: es una implementación independiente que se compara con el simulador viejo en `pyxpic-sim-conformance`.

pub mod adapter;
pub mod adc;
pub mod analog;
pub mod bus;
pub mod circuit;
pub mod ccp;
pub mod comparator;
pub mod consumption;
pub mod damage;
pub mod core;
pub mod eeprom;
pub mod eusart;
pub mod extclk;
pub mod i2c;
pub mod lines;
pub mod net;
pub mod mssp;
pub mod periph;
pub mod power;
pub mod pin;
pub mod ports;
pub mod rng;
pub mod stress;
pub mod thermal;
pub mod system;
pub mod variation;
pub mod time;

pub use analog::{AnalogEnv, ErrorProfile, TimingProfile};
pub use bus::{Bus, Fill, NoPeripherals, Path, Peripherals, ResetKind};
pub use lines::Lines;
pub use system::System;
pub use time::SimTime;
