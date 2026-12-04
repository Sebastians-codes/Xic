//! How much staging memory to hold on to. Pure. Memory that a client's
//! uploads grew past the small size is given back only once many frames in a
//! row did without it, so that a client that keeps uploading never costs an
//! allocation.

/// Staging up to this many words is always kept.
pub const SMALL: usize = (1 << 20) / 4;
/// So many frames in a row without need of more, and it is given back: about
/// a second of an animating screen.
pub const IDLE: u32 = 120;

#[derive(Debug, Default)]
pub struct Keep {
    idle: u32,
}

impl Keep {
    /// The words to hold for an upload of `words`.
    pub fn size(words: usize) -> usize {
        match words <= SMALL {
            true => words.next_power_of_two(),
            false => words.next_multiple_of(SMALL),
        }
    }

    /// After a frame that needed `used` words of the `held`: whether to give
    /// them back.
    pub fn give_back(&mut self, held: usize, used: usize) -> bool {
        if held <= SMALL || used > SMALL {
            self.idle = 0;
            return false;
        }
        self.idle += 1;
        let enough = self.idle >= IDLE;
        if enough {
            self.idle = 0;
        }
        enough
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LARGE: usize = 8 * SMALL;

    #[test]
    fn accepts_giving_back_large_staging_after_enough_frames_without_need() {
        let mut keep = Keep::default();
        let given: Vec<bool> = (0..IDLE).map(|_| keep.give_back(LARGE, 0)).collect();
        assert_eq!(given.iter().position(|&g| g), Some(IDLE as usize - 1));
    }

    #[test]
    fn rejects_giving_back_while_uploads_keep_coming_or_it_is_small() {
        let mut keep = Keep::default();
        // A client that uploads much now and then, never IDLE frames apart.
        for frame in 0..10 * IDLE {
            let used = if frame % (IDLE - 1) == 0 { LARGE } else { 0 };
            assert!(!keep.give_back(LARGE, used), "{frame}");
        }
        for _ in 0..10 * IDLE {
            assert!(!keep.give_back(SMALL, 0));
        }
    }

    #[test]
    fn staging_grows_in_steps() {
        assert_eq!(Keep::size(3), 4);
        assert_eq!(Keep::size(SMALL + 1), 2 * SMALL);
        assert_eq!(Keep::size(5 * SMALL), 5 * SMALL);
    }
}
