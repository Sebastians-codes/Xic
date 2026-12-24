//! Where a picture stands among those it is made from, and what the encoder
//! is told of its size. Pure.

use layout::Size;

/// Pictures from one that needs no other to the next.
pub const GROUP: u32 = 60;
/// Sides are whole blocks of this many pixels.
const BLOCK: u32 = 16;
/// Blocks a second H.264's level 5.1 allows, and 5.2.
const LEVEL_5_1: u32 = 983_040;
const LEVEL_5_2: u32 = 2_073_600;

/// The next picture's place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// The encoder knows nothing of the pictures before.
    pub fresh: bool,
    /// Among its group; the first needs no other.
    pub number: u32,
    /// Which of the two kept pictures it becomes; the other is the last.
    pub slot: usize,
    /// Two groups in a row have different ones.
    pub group: u16,
}

impl Default for Place {
    fn default() -> Self {
        Place {
            fresh: true,
            number: 0,
            slot: 0,
            group: 0,
        }
    }
}

impl Place {
    /// It needs no other picture.
    pub fn alone(self) -> bool {
        self.number == 0
    }

    pub fn next(self) -> Self {
        let number = (self.number + 1) % GROUP;
        Place {
            fresh: false,
            number,
            slot: 1 - self.slot,
            group: (self.group + u16::from(number == 0)) % 2,
        }
    }

    /// Where the next begins if it is to build on none before.
    pub fn restarted(self) -> Self {
        Place {
            group: (self.group + 1) % 2,
            ..Self::default()
        }
    }
}

/// A picture's size as it is shown and as it is encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Even, as its colours have half the sides.
    pub shown: (u32, u32),
    pub coded: (u32, u32),
    pub level_5_2: bool,
}

impl Frame {
    /// `None` for a size no clip can have at `rate` pictures a second.
    pub fn of(size: Size, rate: u32) -> Option<Self> {
        let side = |s: i32| u32::try_from(s).ok().map(|s| s & !1).filter(|&s| s > 0);
        let shown = (side(size.w)?, side(size.h)?);
        let coded = (
            shown.0.next_multiple_of(BLOCK),
            shown.1.next_multiple_of(BLOCK),
        );
        let blocks = (coded.0 / BLOCK).checked_mul(coded.1 / BLOCK)?;
        let blocks = blocks.checked_mul(rate).filter(|&b| b <= LEVEL_5_2)?;
        Some(Frame {
            shown,
            coded,
            level_5_2: blocks > LEVEL_5_1,
        })
    }

    /// What is encoded but not shown, right and below, in pixels.
    pub fn cut(self) -> (u32, u32) {
        (self.coded.0 - self.shown.0, self.coded.1 - self.shown.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_begins_with_a_picture_of_its_own_and_builds_on_the_last() {
        let mut place = Place::default();
        assert!(place.fresh && place.alone());
        for n in 1..=GROUP * 2 {
            let last = place;
            place = place.next();
            assert_eq!(place.alone(), n % GROUP == 0, "{n}");
            assert!(!place.fresh && place.slot != last.slot);
            assert_eq!(place.alone(), place.group != last.group);
        }
    }

    #[test]
    fn a_restart_builds_on_nothing_and_is_another_group() {
        let last = Place::default().next().next();
        let place = last.restarted();
        assert!(place.fresh && place.alone() && place.group != last.group);
    }

    #[test]
    fn accepts_any_monitor_s_size_and_cuts_what_blocks_add() {
        let of = |w, h| Frame::of(Size { w, h }, 60).unwrap();
        assert_eq!(of(2560, 1600).cut(), (0, 0));
        assert!(!of(2560, 1600).level_5_2);
        assert_eq!(of(1920, 1080).coded, (1920, 1088));
        assert_eq!(of(1920, 1080).cut(), (0, 8));
        assert_eq!(of(1367, 769).shown, (1366, 768));
        assert!(of(3840, 2160).level_5_2);
    }

    #[test]
    fn rejects_nothing_at_all_and_more_than_h264_has_a_level_for() {
        for (w, h) in [
            (0, 100),
            (100, 1),
            (-2, 100),
            (7680, 4320),
            (i32::MAX, i32::MAX),
        ] {
            assert_eq!(Frame::of(Size { w, h }, 60), None, "{w}x{h}");
        }
    }
}
