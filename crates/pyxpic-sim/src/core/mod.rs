//! Un núcleo por familia. Cada uno ejecuta instrucciones sobre el [`crate::Bus`] y sella cada acceso con su hora dentro del ciclo de instrucción.

pub mod baseline12;
pub mod midrange14;
