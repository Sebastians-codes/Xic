//! The last while of encoded pictures, in memory taken once: a new one takes
//! the place of the oldest.

use std::collections::VecDeque;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kept {
    /// Where in the memory it begins; it may go on at the memory's start.
    start: usize,
    length: usize,
    key: bool,
    at: Duration,
}

/// One picture, in two parts where it crosses the memory's end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture<'a> {
    pub parts: [&'a [u8]; 2],
    /// It needs no other picture.
    pub key: bool,
    /// When it was shown.
    pub at: Duration,
}

impl Picture<'_> {
    pub fn length(&self) -> usize {
        self.parts.iter().map(|p| p.len()).sum()
    }
}

#[derive(Debug)]
pub struct Ring {
    memory: Box<[u8]>,
    /// Oldest first, one after the other in the memory.
    kept: VecDeque<Kept>,
    used: usize,
}

impl Ring {
    /// Of `bytes` memory, for about `pictures` pictures.
    pub fn new(bytes: usize, pictures: usize) -> Self {
        Ring {
            memory: vec![0; bytes].into(),
            kept: VecDeque::with_capacity(pictures),
            used: 0,
        }
    }

    pub fn clear(&mut self) {
        self.kept.clear();
        self.used = 0;
    }

    /// Keeps a picture, letting go of the oldest while it lacks room. One
    /// larger than all the memory is not kept, and nothing before it: what
    /// follows would build on it.
    pub fn push(&mut self, bytes: &[u8], key: bool, at: Duration) {
        if bytes.len() > self.memory.len() {
            self.clear();
            return;
        }
        while self.memory.len() - self.used < bytes.len() {
            let Some(oldest) = self.kept.pop_front() else {
                break;
            };
            self.used -= oldest.length;
        }
        let last = self.kept.back();
        let start = last.map_or(0, |k| (k.start + k.length) % self.memory.len().max(1));
        let first = bytes.len().min(self.memory.len() - start);
        self.memory[start..start + first].copy_from_slice(&bytes[..first]);
        self.memory[..bytes.len() - first].copy_from_slice(&bytes[first..]);
        self.used += bytes.len();
        self.kept.push_back(Kept {
            start,
            length: bytes.len(),
            key,
            at,
        });
    }

    /// The pictures of the last `length`, from one that needs no other: a
    /// little longer than asked for where it was kept, else all there is.
    pub fn last(&self, length: Duration) -> impl Iterator<Item = Picture<'_>> + Clone {
        let end = self.kept.back().map_or(Duration::ZERO, |k| k.at);
        let from = end.saturating_sub(length);
        let keys = || self.kept.iter().enumerate().filter(|(_, k)| k.key);
        let before = keys().rfind(|(_, k)| k.at <= from);
        let first = before.or_else(|| keys().next());
        let skipped = first.map_or(self.kept.len(), |(index, _)| index);
        self.kept.iter().skip(skipped).map(|k| self.picture(k))
    }

    fn picture(&self, kept: &Kept) -> Picture<'_> {
        let first = kept.length.min(self.memory.len() - kept.start);
        Picture {
            parts: [
                &self.memory[kept.start..kept.start + first],
                &self.memory[..kept.length - first],
            ],
            key: kept.key,
            at: kept.at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: fn(u64) -> Duration = Duration::from_secs;

    fn whole(ring: &Ring, seconds: u64) -> Vec<(Vec<u8>, u64)> {
        let all = ring.last(S(seconds));
        all.map(|p| (p.parts.concat(), p.at.as_secs())).collect()
    }

    /// Pictures of three bytes, a second apart, every third one a key.
    fn filled(bytes: usize, pictures: u8) -> Ring {
        let mut ring = Ring::new(bytes, 8);
        for n in 0..pictures {
            ring.push(&[n; 3], n % 3 == 0, S(n.into()));
        }
        ring
    }

    #[test]
    fn the_last_while_begins_at_a_key_no_later_than_asked() {
        let ring = filled(100, 9);
        let times: Vec<_> = whole(&ring, 4).iter().map(|p| p.1).collect();
        assert_eq!(times, [3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn asked_for_more_than_there_is_it_gives_all_from_the_first_key() {
        // Room for five: 4 to 8, of which 6 is the first key.
        let times: Vec<_> = whole(&filled(15, 9), 60).iter().map(|p| p.1).collect();
        assert_eq!(times, [6, 7, 8]);
    }

    #[test]
    fn a_picture_over_the_memory_s_end_comes_out_whole() {
        let ring = filled(10, 7);
        assert_eq!(whole(&ring, 0), [(vec![6; 3], 6)]);
        let mut ring = Ring::new(10, 8);
        for n in 0..50u8 {
            ring.push(&[n; 4], true, S(n.into()));
            assert_eq!(whole(&ring, 0), [(vec![n; 4], n.into())]);
        }
    }

    #[test]
    fn accepts_a_picture_that_fills_the_memory() {
        let mut ring = filled(10, 3);
        ring.push(&[9; 10], true, S(3));
        assert_eq!(whole(&ring, 9), [(vec![9; 10], 3)]);
    }

    #[test]
    fn rejects_one_that_is_larger_with_all_before_it() {
        let mut ring = filled(10, 3);
        ring.push(&[9; 11], true, S(3));
        assert_eq!(whole(&ring, 9), []);
        ring.push(&[4; 3], false, S(4));
        assert_eq!(whole(&ring, 9), [], "nothing it could be built on");
        ring.push(&[5; 3], true, S(5));
        assert_eq!(whole(&ring, 9), [(vec![5; 3], 5)]);
    }

    #[test]
    fn an_empty_ring_has_nothing() {
        assert_eq!(whole(&Ring::new(0, 0), 30), []);
        assert_eq!(whole(&Ring::new(10, 1), 30), []);
    }
}
