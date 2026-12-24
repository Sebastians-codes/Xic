//! A turn as one who listens has it: when it is, and what is handed to us in
//! shared memory.

use std::time::Duration;

use crate::event::{Buffer, Held};
use crate::words::Words;

/// Where things are in the driver's record, from its clock on.
const TIME: usize = 72;
const RATE: usize = 80;
const DURATION: usize = 96;
const DELAY: usize = 104;
const CYCLE: usize = 148;

const NEED_DATA: u32 = 1 << 0;
const HAVE_DATA: u32 = 1 << 1;
/// The size of a plane's chunk.
const CHUNK: usize = 16;
/// Longer than any turn: a clock that says so is none.
const LONGEST: u64 = 1 << 16;

/// The driver's clock at a turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    /// When what is handed over now is heard.
    pub at: Duration,
    pub rate: u32,
    pub frames: usize,
    odd: bool,
}

impl Clock {
    /// `None` while the driver has not said a time and a pace of samples.
    pub fn read(driver: Words<'_>) -> Option<Self> {
        let (over, rate) = (driver.get(RATE), driver.get(RATE + 4));
        let (time, frames) = (driver.get_long(TIME), driver.get_long(DURATION));
        let fits = over == 1 && (8000..=384_000).contains(&rate);
        if !fits || time == 0 || !(1..=LONGEST).contains(&frames) {
            return None;
        }
        // What the device still has to play; nonsense counts for nothing.
        let delay = driver.get_long(DELAY);
        let delay = if delay <= u64::from(rate) { delay } else { 0 };
        let later = Duration::from_nanos(delay * 1_000_000_000 / u64::from(rate));
        Some(Clock {
            at: Duration::from_nanos(time) + later,
            rate,
            frames: frames as usize,
            odd: driver.get(CYCLE) & 1 == 1,
        })
    }
}

/// The number of the buffer handed over at `place` this turn, taken with
/// this: whoever fills it may do so again. `double` as in
/// [`crate::pool::Exchange`], whose other side this is.
pub fn take(place: Words<'_>, double: bool, clock: &Clock) -> Option<usize> {
    let at = if double && clock.odd { 8 } else { 0 };
    let index = place.get(at + 4);
    let taken = place.exchange(at, HAVE_DATA, NEED_DATA);
    taken.then_some(index as usize)
}

/// Where in a buffer's own area its first plane's chunk is.
pub fn chunk(buffer: &Buffer) -> usize {
    let sizes = buffer.metas.iter();
    sizes.map(|m| (m.1 as usize).next_multiple_of(8)).sum()
}

/// Where in the plane the samples are, and how many bytes: none where the
/// chunk, which is the other side's word, leaves the plane.
pub fn filled(chunk: Words<'_>, plane: &Held) -> Option<(usize, usize)> {
    let (offset, size) = (chunk.get(0) as usize, chunk.get(4) as usize);
    let fits = offset.checked_add(size)? <= plane.size as usize;
    let whole = offset.is_multiple_of(4) && size.is_multiple_of(4);
    (chunk.bytes() == CHUNK && fits && whole).then_some((offset, size))
}

/// Adds the samples in `words`, taken `gain` times as loud, to `onto`.
pub fn add(words: Words<'_>, gain: f32, onto: &mut [f32]) {
    let count = onto.len().min(words.bytes() / 4);
    for (index, sum) in onto[..count].iter_mut().enumerate() {
        let sample = f32::from_bits(words.get(index * 4));
        if sample.is_finite() {
            *sum += sample * gain;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU32;

    use super::*;

    fn memory(bytes: usize) -> Vec<AtomicU32> {
        (0..bytes / 4).map(|_| AtomicU32::new(0)).collect()
    }

    fn driver(cycle: u32) -> Vec<AtomicU32> {
        let memory = memory(200);
        let words = Words::new(&memory);
        words.set_long(TIME, 5_000_000_000);
        words.set(RATE, 1);
        words.set(RATE + 4, 48_000);
        words.set_long(DURATION, 1024);
        words.set_long(DELAY, 480);
        words.set(CYCLE, cycle);
        memory
    }

    #[test]
    fn a_turn_is_heard_once_the_device_has_played_what_it_has() {
        let clock = Clock::read(Words::new(&driver(1))).unwrap();
        assert_eq!(clock.at, Duration::from_millis(5010));
        assert_eq!((clock.rate, clock.frames), (48_000, 1024));
    }

    #[test]
    fn rejects_a_clock_that_counts_no_samples_or_too_many() {
        for (byte, value) in [(RATE, 0), (RATE + 4, 0), (DURATION, 0), (DURATION + 4, 1)] {
            let memory = driver(1);
            Words::new(&memory).set(byte, value);
            assert_eq!(Clock::read(Words::new(&memory)), None, "{byte}");
        }
        assert_eq!(Clock::read(Words::new(&[])), None);
    }

    #[test]
    fn a_buffer_is_taken_once_from_the_place_of_the_turn() {
        for (cycle, at) in [(0, 0), (1, 8)] {
            let clock = Clock::read(Words::new(&driver(cycle))).unwrap();
            let place = memory(16);
            let words = Words::new(&place);
            words.set(at, HAVE_DATA);
            words.set(at + 4, 3);
            assert_eq!(take(words, true, &clock), Some(3));
            assert_eq!(words.get(at), NEED_DATA);
            assert_eq!(take(words, true, &clock), None);
        }
    }

    #[test]
    fn what_the_other_puts_is_what_we_take_a_turn_later() {
        let place = memory(16);
        let words = Words::new(&place);
        let their = crate::pool::Exchange::new(words, true);
        for cycle in 4..8 {
            their.put(cycle as usize, cycle & 1 == 1);
            let next = Clock::read(Words::new(&driver(cycle + 1))).unwrap();
            assert_eq!(take(words, true, &next), Some(cycle as usize));
        }
    }

    #[test]
    fn accepts_a_chunk_within_its_plane_and_rejects_one_beyond() {
        let plane = Held {
            kind: 1,
            at: 0,
            offset: 0,
            size: 64,
        };
        let memory = memory(16);
        let said = |offset, size| {
            let words = Words::new(&memory);
            words.set(0, offset);
            words.set(4, size);
            filled(words, &plane)
        };
        assert_eq!(said(16, 48), Some((16, 48)));
        assert_eq!(said(20, 48), None);
        assert_eq!(said(u32::MAX - 3, 48), None);
        assert_eq!(said(2, 4), None);
        assert_eq!(filled(Words::new(&[]), &plane), None);
    }

    #[test]
    fn sounds_add_up_and_what_is_no_number_is_left_out() {
        let memory = memory(12);
        let words = Words::new(&memory);
        for (at, value) in [(0, 0.5f32), (4, f32::NAN), (8, 1.0)] {
            words.set(at, value.to_bits());
        }
        let mut onto = [0.25, 0.25];
        add(words, 0.5, &mut onto);
        assert_eq!(onto, [0.5, 0.25]);
    }
}
