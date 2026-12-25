//! Work on many pixels, shared out among threads row by row: a picture as large
//! as a screen is too much for one of them between two refreshes.

use std::sync::{Mutex, OnceLock};

/// So many pixels are worth a thread: to start one costs as much as it does to
/// draw some twenty thousand.
const WORTH: u64 = 60_000;

/// More than these gain little: they wait for the same memory.
const MOST: usize = 6;

/// How many threads are to draw so many pixels. (The other half of the
/// processor is for those the picture is for.)
pub fn threads(pixels: u64) -> usize {
    static ROOM: OnceLock<usize> = OnceLock::new();
    let room = *ROOM.get_or_init(|| std::thread::available_parallelism().map_or(1, |n| n.get() / 2).clamp(1, MOST));
    ((pixels / WORTH) as usize).clamp(1, room)
}

/// How high the strips are that `rows` rows are cut into for so many threads:
/// some for each, as there is more to do in one than in another.
pub fn strip(rows: u32, threads: usize) -> u32 {
    if threads < 2 { rows.max(1) } else { rows.div_ceil(threads as u32 * 3).max(1) }
}

/// Does `each` of `parts` on so many threads, this one among them. Whoever is
/// done with one takes the next.
pub fn share<P: Send>(threads: usize, parts: impl Iterator<Item = P> + Send, each: impl Fn(P) + Sync) {
    if threads < 2 {
        return parts.for_each(each);
    }
    let parts = Mutex::new(parts);
    let next = || parts.lock().ok().and_then(|mut p| p.next());
    let work = || while let Some(part) = next() { each(part) };
    std::thread::scope(|all| {
        for _ in 1..threads {
            // (One that cannot be started leaves its share to the others.)
            let _ = std::thread::Builder::new().name("xiq-draws".into()).spawn_scoped(all, work);
        }
        work();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_is_done_once_by_however_many() {
        for threads in [1, 2, 4, 9] {
            let mut done = vec![0u8; 100];
            share(threads, done.chunks_mut(7).enumerate(), |(k, part)| part.iter_mut().for_each(|p| *p += k as u8 + 1));
            assert!(done.iter().enumerate().all(|(i, &d)| d == (i / 7) as u8 + 1), "{threads}: {done:?}");
        }
    }

    #[test]
    fn little_is_drawn_by_one_thread_alone() {
        assert_eq!((threads(0), threads(WORTH * 2 - 1)), (1, 1));
        assert!(threads(u64::MAX) <= MOST);
        assert_eq!((strip(900, 1), strip(0, 1), strip(900, 3), strip(4, 4)), (900, 1, 100, 1));
    }
}
