//! The dice: a small seeded generator of our own, biased to edge values.

/// A small generator of our own (xorshift).
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    fn roll(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, bound: u64) -> u64 {
        self.roll() % bound.max(1)
    }

    pub fn one_in(&mut self, times: u64) -> bool {
        self.below(times) == 0
    }

    pub fn of<T: Copy>(&mut self, choices: &[T]) -> T {
        choices[self.below(choices.len() as u64) as usize]
    }

    /// A number as a client with bad intentions would pick it.
    pub fn number(&mut self) -> u32 {
        const EDGES: [u32; 20] = [
            0,
            1,
            2,
            3,
            4,
            16,
            64,
            100,
            256,
            4096,
            16_384,
            65_536,
            0x00ff_ffff,
            0x3fff_ffff,
            0x7fff_fffc,
            0x7fff_ffff,
            0x8000_0000,
            0xff00_0000,
            u32::MAX - 1,
            u32::MAX,
        ];
        match self.below(4) {
            0 => self.of(&EDGES),
            1 => self.below(64) as u32,
            2 => (self.below(2048) as u32).wrapping_sub(1024),
            _ => self.roll() as u32,
        }
    }

    pub fn small(&mut self) -> u32 {
        match self.one_in(8) {
            true => self.number(),
            false => self.below(130) as u32,
        }
    }
}
