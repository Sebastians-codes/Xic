//! A stream's buffers: which may be drawn into, and handing over the newest
//! picture. Each viewer says itself which buffers it still holds, by a counter
//! in each; any it does not hold is free, in whatever order they come back.

use crate::words::Words;

/// The metadata that counts who holds a buffer, and its size.
pub const BUSY: (u32, u32) = (7, 8);
/// The counter, in that metadata.
const COUNT: usize = 4;

const NEED_DATA: u32 = 1 << 0;
const HAVE_DATA: u32 = 1 << 1;
const NOTHING: u32 = u32::MAX;

/// How many hold a buffer whose metadata [`BUSY`] is `words`.
pub fn count(words: Words<'_>) -> u32 {
    words.get(COUNT)
}

/// Where a viewer takes a picture: a status and a buffer's number.
#[derive(Clone, Copy, Debug)]
pub struct Exchange<'a> {
    words: Words<'a>,
    /// It has two places, used in turn.
    double: bool,
}

impl<'a> Exchange<'a> {
    pub fn new(words: Words<'a>, double: bool) -> Self {
        Exchange { words, double }
    }

    fn place(&self, odd: bool) -> usize {
        match self.double && !odd {
            true => 8,
            false => 0,
        }
    }

    /// Hands over buffer `index`.
    pub fn put(&self, index: usize, odd: bool) {
        let place = self.place(odd);
        self.words.set(place + 4, index as u32);
        self.words.set(place, HAVE_DATA);
    }

    /// Says there is nothing new.
    pub fn empty(&self, odd: bool) {
        let place = self.place(odd);
        self.words.set(place + 4, NOTHING);
        self.words.set(place, NEED_DATA);
    }

    /// Whether buffer `index` lies there untaken.
    fn has(&self, index: usize) -> bool {
        let untaken = |place| {
            let ready = self.words.get(place) == HAVE_DATA;
            ready && self.words.get(place + 4) == index as u32
        };
        untaken(0) || self.double && untaken(8)
    }
}

/// What we know of each buffer; the viewer's part is in shared memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Idle,
    /// Being drawn into.
    Filling,
    /// Drawn, and not handed over yet.
    Ready,
}

#[derive(Clone, Debug)]
pub struct Pool {
    /// Each buffer's state and when it was handed over last.
    buffers: Vec<(State, u64)>,
    handed: u64,
}

impl Pool {
    pub fn new(buffers: usize) -> Self {
        Pool {
            buffers: vec![(State::Idle, 0); buffers],
            handed: 0,
        }
    }

    /// A free buffer, now being drawn into: of those every viewer is through
    /// with, the one handed over longest ago. `exchanges` are the viewers';
    /// `held` says how many hold a buffer (see [`count`]), `None` where
    /// nobody says.
    pub fn take(
        &mut self,
        exchanges: &[Exchange<'_>],
        held: impl Fn(usize) -> Option<u32>,
    ) -> Option<usize> {
        let last = self.handed;
        let free = |&index: &usize| {
            let (state, when) = self.buffers[index];
            // First whether it was taken: a viewer counts before it says so.
            let untaken = exchanges.iter().any(|e| e.has(index));
            let held = match held(index) {
                Some(count) => count != 0,
                None => when != 0 && when == last,
            };
            state == State::Idle && !untaken && !held
        };
        let all = (0..self.buffers.len()).filter(free);
        let found = all.min_by_key(|&index| self.buffers[index].1)?;
        self.buffers[found].0 = State::Filling;
        Some(found)
    }

    /// `index` has been drawn; a picture still waiting is given up for it.
    pub fn filled(&mut self, index: usize) {
        for (state, _) in &mut self.buffers {
            if *state == State::Ready {
                *state = State::Idle;
            }
        }
        self.set(index, State::Filling, State::Ready);
    }

    /// Nothing came of `index`.
    pub fn failed(&mut self, index: usize) {
        self.set(index, State::Filling, State::Idle);
    }

    fn set(&mut self, index: usize, from: State, to: State) {
        if let Some((state, _)) = self.buffers.get_mut(index)
            && *state == from
        {
            *state = to;
        }
    }

    /// The picture that waits to be handed over.
    pub fn newest(&self) -> Option<usize> {
        self.buffers.iter().position(|b| b.0 == State::Ready)
    }

    /// The newest picture, handed over with this.
    pub fn hand_over(&mut self) -> Option<usize> {
        let index = self.newest()?;
        self.handed += 1;
        self.buffers[index] = (State::Idle, self.handed);
        Some(index)
    }

    /// Whether a picture waits to be handed over.
    pub fn is_ready(&self) -> bool {
        self.newest().is_some()
    }
}

#[cfg(test)]
mod tests;
