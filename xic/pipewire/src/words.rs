//! Memory shared with the server and with viewers, as words anyone may
//! change at any time. Mapping it is the caller's; what is outside reads as
//! zero and is not written.

use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Clone, Copy, Debug)]
pub struct Words<'a>(&'a [AtomicU32]);

impl<'a> Words<'a> {
    pub fn new(words: &'a [AtomicU32]) -> Self {
        Words(words)
    }

    /// The bytes these are.
    pub fn bytes(&self) -> usize {
        self.0.len() * 4
    }

    /// The word at `byte`, which is one of four.
    fn at(&self, byte: usize) -> Option<&'a AtomicU32> {
        debug_assert!(byte.is_multiple_of(4));
        self.0.get(byte / 4)
    }

    pub fn get(&self, byte: usize) -> u32 {
        self.at(byte).map_or(0, |w| w.load(Ordering::SeqCst))
    }

    pub fn set(&self, byte: usize, value: u32) {
        if let Some(word) = self.at(byte) {
            word.store(value, Ordering::SeqCst);
        }
    }

    /// Two words, not at once: for what is read only after a signal.
    pub fn set_long(&self, byte: usize, value: u64) {
        let bytes = value.to_ne_bytes();
        let half = |from: usize| [0, 1, 2, 3].map(|i| bytes[from + i]);
        self.set(byte, u32::from_ne_bytes(half(0)));
        self.set(byte + 4, u32::from_ne_bytes(half(4)));
    }

    pub fn get_long(&self, byte: usize) -> u64 {
        let (low, high) = (self.get(byte).to_ne_bytes(), self.get(byte + 4));
        let mut bytes = [0; 8];
        bytes[..4].copy_from_slice(&low);
        bytes[4..].copy_from_slice(&high.to_ne_bytes());
        u64::from_ne_bytes(bytes)
    }

    /// `from` made `to`; false if it was something else.
    pub fn exchange(&self, byte: usize, from: u32, to: u32) -> bool {
        let (success, failure) = (Ordering::SeqCst, Ordering::SeqCst);
        self.at(byte)
            .is_some_and(|w| w.compare_exchange(from, to, success, failure).is_ok())
    }

    /// One less; returns what it is then.
    pub fn less(&self, byte: usize) -> i32 {
        self.at(byte).map_or(-1, |w| {
            w.fetch_sub(1, Ordering::SeqCst).wrapping_sub(1) as i32
        })
    }
}
