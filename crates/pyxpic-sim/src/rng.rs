//! Generador reproducible (SplitMix64). Cada propósito (RAM, W, ruido de un pin...) usa su propio flujo derivado de la semilla maestra, así agregar un
//! consumidor no cambia lo que ven los demás.

#[derive(Clone, Debug)]
pub struct Rng(u64);

fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl Rng {
    /// El flujo `stream` de la semilla `seed`.
    pub fn stream(seed: u64, stream: u64) -> Rng {
        Rng(mix(seed ^ mix(stream.wrapping_add(0x9E37_79B9_7F4A_7C15))))
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        mix(self.0)
    }

    pub fn next_u8(&mut self) -> u8 {
        (self.next_u64() >> 32) as u8
    }

    pub fn next_bit(&mut self) -> bool {
        self.next_u64() >> 63 == 1
    }

    /// Un `f64` en [0, 1).
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_stream_gives_the_same_numbers() {
        let mut a = Rng::stream(7, 1);
        let mut b = Rng::stream(7, 1);
        assert!((0..4).all(|_| a.next_u64() == b.next_u64()));
    }

    #[test]
    fn streams_are_independent() {
        assert_ne!(Rng::stream(7, 1).next_u64(), Rng::stream(7, 2).next_u64());
        assert_ne!(Rng::stream(7, 1).next_u64(), Rng::stream(8, 1).next_u64());
    }

    #[test]
    fn f64_stays_in_unit_interval() {
        let mut r = Rng::stream(1, 1);
        assert!((0..1000).all(|_| (0.0..1.0).contains(&r.next_f64())));
    }
}
