//! Random numbers: a xorshift64 per feature, seeded by whoever makes it, so tests are
//! deterministic. There is no `rand` crate.

/// xorshift64 state, never 0 once seeded (`Default` is the unseeded 0).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed | 1)
    }

    /// Not given a seed yet.
    pub fn unseeded(&self) -> bool {
        self.0 == 0
    }

    /// The state as it is now, to seed another from.
    pub fn state(&self) -> u64 {
        self.0
    }

    /// The next 64 bits.
    pub fn bits(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// A number in `0..n` (`0` when `n` is under 1).
    pub fn below(&mut self, n: i32) -> i32 {
        (self.bits() % n.max(1) as u64) as i32
    }

    /// A number in `0..1`, from the top 53 bits.
    pub fn unit(&mut self) -> f64 {
        (self.bits() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A number in `0..1`, in steps of `1 / steps`.
    pub fn share(&mut self, steps: i32) -> f64 {
        f64::from(self.below(steps)) / f64::from(steps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seed_is_made_odd_and_the_shifts_are_13_7_17() {
        let mut rng = Rng::new(2);
        assert_eq!(rng.state(), 3);
        let mut x = 3u64;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        assert_eq!(rng.bits(), x);
    }
}
