//! Las líneas digitales que el chip maneja o recibe, como **formas de onda** (listas de flancos con su hora), no como bytes.
//!
//! Es provisional, como [`crate::analog`]: cuando llegue la red de pines (M3) esto pasa a ser el nivel de cada nodo. Mientras tanto el EUSART escribe aquí lo que saca por TX y lee
//! de aquí lo que llega por RX, y un decodificador puede mirar la señal exactamente como la vería un osciloscopio.

use crate::time::SimTime;

/// Un pin de entrada del SPI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpiPin {
    Sdi = 0,
    Sck = 1,
    Ss = 2,
}

#[derive(Default, Debug, Clone)]
pub struct Lines {
    /// Flancos de la línea TX del EUSART: (hora, nivel nuevo). Antes del primer flanco la línea está en reposo (1).
    pub tx_edges: Vec<(SimTime, bool)>,
    /// Cada carácter que el EUSART empezó a enviar: (byte, noveno bit, hora en que empieza el bit de inicio).
    pub tx_log: Vec<(u8, bool, SimTime)>,
    /// Flancos de la salida de cada módulo CCP (0 = CCP1/P1A, 1 = CCP2) cuando su pin es salida: (hora, nivel nuevo). Antes del primer flanco el pin está en 0.
    pub ccp_out: [Vec<(SimTime, bool)>; 2],
    /// Cada inicio de periodo de PWM: (módulo, hora, ciclo de trabajo de 10 bits que quedó enganchado).
    pub pwm_log: Vec<(u8, SimTime, u16)>,
    /// Salidas de los comparadores en sus pines (C1OUT, C2OUT) cuando `CxOE` y TRIS lo permiten: (hora, nivel nuevo).
    pub cmp_out: [Vec<(SimTime, bool)>; 2],
    /// Tensión de las referencias internas que ve el ADC (canales 14 y 15): CVREF y la referencia fija.
    pub cvref_v: f64,
    pub fvr_v: f64,
    /// Lo que el MSSP en modo SPI saca por SCK y SDO (cuando sus TRIS lo permiten): (hora, nivel nuevo).
    pub spi_sck_out: Vec<(SimTime, bool)>,
    pub spi_sdo_out: Vec<(SimTime, bool)>,
    /// SDO flotante (esclavo con SS en alto): (hora, `true` = flotante).
    pub spi_sdo_z: Vec<(SimTime, bool)>,
    spi_in: [Vec<(SimTime, bool)>; 3],
    ccp_in: [Vec<(SimTime, bool)>; 2],
    rx_edges: Vec<(SimTime, bool)>,
}

fn level_at(edges: &[(SimTime, bool)], t: SimTime) -> bool {
    // el último flanco con hora <= t; sin ninguno, la línea está en reposo (1)
    match edges.partition_point(|e| e.0 <= t) {
        0 => true,
        n => edges[n - 1].1,
    }
}

impl Lines {
    pub fn new() -> Lines {
        Lines::default()
    }

    /// Añade flancos a la línea RX (lo que un dispositivo externo manda al pin). Deben ir en orden de hora y después de los que ya hay.
    pub fn drive_rx(&mut self, edges: impl IntoIterator<Item = (SimTime, bool)>) {
        for e in edges {
            assert!(self.rx_edges.last().is_none_or(|l| l.0 <= e.0), "los flancos de RX deben ir en orden de hora");
            self.rx_edges.push(e);
        }
    }

    pub fn rx_level(&self, t: SimTime) -> bool {
        level_at(&self.rx_edges, t)
    }

    /// Lo que un dispositivo externo manda al pin de captura del módulo `k` (flancos en orden de hora; en reposo 0).
    pub fn drive_ccp_in(&mut self, k: usize, edges: impl IntoIterator<Item = (SimTime, bool)>) {
        self.ccp_in[k].extend(edges);
    }

    pub fn ccp_in_level(&self, k: usize, t: SimTime) -> bool {
        match self.ccp_in[k].partition_point(|e| e.0 <= t) {
            0 => false,
            n => self.ccp_in[k][n - 1].1,
        }
    }

    /// El nivel de la salida del módulo CCP `k` a la hora `t` (0 antes del primer flanco).
    pub fn ccp_out_level(&self, k: usize, t: SimTime) -> bool {
        match self.ccp_out[k].partition_point(|e| e.0 <= t) {
            0 => false,
            n => self.ccp_out[k][n - 1].1,
        }
    }

    /// Lo que un dispositivo externo manda a SDI, SCK (esclavo) o SS (flancos en orden de hora). En reposo: SDI y SS en 1, SCK en 0.
    pub fn drive_spi(&mut self, pin: SpiPin, edges: impl IntoIterator<Item = (SimTime, bool)>) {
        self.spi_in[pin as usize].extend(edges);
    }

    pub fn spi_in_level(&self, pin: SpiPin, t: SimTime) -> bool {
        let e = &self.spi_in[pin as usize];
        match e.partition_point(|x| x.0 <= t) {
            0 => pin != SpiPin::Sck,
            n => e[n - 1].1,
        }
    }

    /// Los flancos de un pin de entrada del SPI con hora en `(from, to]`.
    pub fn spi_in_edges(&self, pin: SpiPin, from: SimTime, to: SimTime) -> Vec<(SimTime, bool)> {
        let e = &self.spi_in[pin as usize];
        let a = e.partition_point(|x| x.0 <= from);
        let b = e.partition_point(|x| x.0 <= to);
        e[a..b].to_vec()
    }

    pub fn tx_level(&self, t: SimTime) -> bool {
        level_at(&self.tx_edges, t)
    }

    /// El primer flanco de bajada de RX con hora estrictamente mayor que `after`.
    pub fn rx_next_falling(&self, after: SimTime) -> Option<SimTime> {
        let start = self.rx_edges.partition_point(|e| e.0 <= after);
        self.rx_edges[start..].iter().find(|e| !e.1).map(|e| e.0)
    }

    /// Los flancos de un carácter asíncrono: bit de inicio, 8 bits de datos (LSb primero), el noveno si se da, y el de parada (`stop = false` es una trama con error de
    /// formato). La línea vuelve a reposo después. `bit_ps` es el periodo de un bit.
    pub fn frame(start: SimTime, bit_ps: f64, byte: u8, bit9: Option<bool>, stop: bool) -> Vec<(SimTime, bool)> {
        let mut levels: Vec<bool> = vec![false];
        levels.extend((0..8).map(|i| byte >> i & 1 != 0));
        if let Some(b) = bit9 {
            levels.push(b);
        }
        levels.push(stop);
        if !stop {
            levels.push(true); // el reposo que sigue a una parada en 0
        }
        let mut out = Vec::new();
        let mut cur = true;
        for (i, &l) in levels.iter().enumerate() {
            if l != cur {
                out.push((SimTime(start.0 + (i as f64 * bit_ps).round() as u64), l));
                cur = l;
            }
        }
        out
    }

    /// Los datos que un receptor ideal leería de la línea TX: (byte, noveno bit) por trama, muestreando a la mitad de cada bit. Sirve a las pruebas y a la interfaz.
    pub fn decode_tx(&self, bit_ps: f64, nine_bits: bool) -> Vec<(u8, bool)> {
        let mut out = Vec::new();
        let mut after = SimTime::ZERO;
        let falling = |a: SimTime| self.tx_edges.iter().find(|e| e.0 > a && !e.1).map(|e| e.0);
        while let Some(f) = falling(after) {
            let at = |bit: f64| SimTime(f.0 + (bit * bit_ps) as u64);
            let mut byte = 0u8;
            for i in 0..8 {
                byte |= (self.tx_level(at(1.5 + i as f64)) as u8) << i;
            }
            let b9 = nine_bits && self.tx_level(at(9.5));
            out.push((byte, b9));
            after = at(if nine_bits { 10.5 } else { 9.5 });
        }
        out
    }
}
