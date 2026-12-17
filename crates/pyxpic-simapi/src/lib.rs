//! La interfaz común de los simuladores de PyxPic.
//!
//! Dos motores la implementan: el simulador congelado `pyxpic_pic14::sim::Sim` (la referencia dorada) y el motor nuevo `pyxpic_sim` a través de su `Pic14Adapter`.
//! Una prueba escrita contra [`SimApi`] corre en los dos y así se comprueba que dan lo mismo.
//!
//! Solo está lo que las pruebas del compilador y del núcleo usan de verdad (por conteo sobre las ~640 pruebas del simulador viejo): leer y escribir RAM, avanzar por instrucciones,
//! correr hasta una condición, ciclos, PC, W y si el núcleo se detuvo (`SLEEP`). Los pines van aparte, en [`PinApi`], porque el motor nuevo no los tiene hasta el modelo de
//! pines (M3). Lo que dependa de atajos del simulador viejo (`uart_feed`, `adc_inputs`, `i2c.slaves`...) no está aquí: esas pruebas se quedan con el motor viejo o se traducen a pines.

pub trait SimApi {
    /// Un byte de RAM por su dirección (0 a 1FFh; la RAM común se refleja como en el chip).
    fn read(&self, addr: usize) -> u8;
    /// Escribe un byte de RAM sin efectos de periférico (como cargar un valor inicial en una prueba).
    fn write(&mut self, addr: usize, v: u8);
    /// Ejecuta una instrucción (o un ciclo con el núcleo dormido). `false` si el núcleo está detenido por `SLEEP` y no hay nada que lo despierte.
    fn step(&mut self) -> bool;
    /// El núcleo ejecutó `SLEEP` y sigue dormido.
    fn halted(&self) -> bool;
    /// Ciclos de instrucción transcurridos.
    fn cycles(&self) -> u64;
    fn pc(&self) -> u16;
    fn w(&self) -> u8;

    /// Ejecuta hasta que `stop` sea verdadero o se agoten `max_cycles`. Devuelve `true` si se cumplió `stop`.
    fn run_until(&mut self, max_cycles: u64, mut stop: impl FnMut(&Self) -> bool) -> bool
    where
        Self: Sized,
    {
        let limit = self.cycles() + max_cycles;
        while self.cycles() < limit {
            if stop(self) {
                return true;
            }
            if !self.step() {
                return stop(self);
            }
        }
        stop(self)
    }
}

/// Los pines de los puertos (`port` de 'A' a 'E'). Solo los implementa el simulador con el chip entero.
pub trait PinApi: SimApi {
    /// Lo que hay fuera de un pin: `Some(nivel)` lo impulsa, `None` lo deja suelto.
    fn set_input(&mut self, port: char, bit: u8, level: Option<bool>);
    /// Como `set_input` cuando el contador de ciclos llegue a `cycle`.
    fn schedule_input(&mut self, cycle: u64, port: char, bit: u8, level: Option<bool>);
    /// El nivel real del pin.
    fn pin_level(&self, port: char, bit: u8) -> bool;
    /// Lo que el chip impulsa en el pin: `Some(nivel)` si es salida, `None` si está en alta impedancia.
    fn pin(&self, port: char, bit: u8) -> Option<bool>;
}
