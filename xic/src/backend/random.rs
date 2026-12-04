//! Randomness from the system.

use std::fs::File;
use std::io::{self, Read};

pub struct Random(File);

impl Random {
    pub fn system() -> io::Result<Self> {
        File::open("/dev/urandom").map(Random)
    }

    pub fn bytes(&mut self) -> io::Result<[u8; 16]> {
        let mut bytes = [0; 16];
        self.0.read_exact(&mut bytes)?;
        Ok(bytes)
    }
}
