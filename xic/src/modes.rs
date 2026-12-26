//! The sizes and rates a display offers, and which of them the user wants it
//! to have. Pure.

use std::cmp::Reverse;

use layout::Size;

/// More than a display offers.
pub const MOST: usize = 256;
/// Further than any display is wide or high.
pub const MOST_SIDE: i32 = 32_767;
/// How far from the rate wanted one offered may be, in mHz: 60 means 59.94
/// where there is nothing nearer.
const NEAR: u32 = 500;

/// A size and rate a display offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mode {
    /// In its own pixels.
    pub size: Size,
    /// Millihertz.
    pub refresh: u32,
    /// The display has it now.
    pub current: bool,
    /// It has it while the user chose none.
    pub usual: bool,
}

/// What the user wants a monitor to have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wish {
    /// The monitor, as the user names it.
    pub name: String,
    pub size: Size,
    /// Millihertz; the fastest there is if `None`.
    pub refresh: Option<u32>,
}

impl Wish {
    /// Which of the sizes and rates `offered` is meant; `None` if the display
    /// has nothing like it.
    pub fn among(&self, offered: impl Iterator<Item = (Size, u32)>) -> Option<usize> {
        let same = offered
            .enumerate()
            .filter(|(_, (size, _))| *size == self.size);
        let Some(wanted) = self.refresh else {
            let fastest = same.min_by_key(|&(at, (_, rate))| (Reverse(rate), at));
            return fastest.map(|(at, _)| at);
        };
        let nearest = same
            .map(|(at, (_, rate))| (rate.abs_diff(wanted), at))
            .min();
        nearest.filter(|&(far, _)| far <= NEAR).map(|(_, at)| at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wish(w: i32, h: i32, refresh: Option<u32>) -> Wish {
        Wish {
            name: "DP-1".into(),
            size: Size { w, h },
            refresh,
        }
    }

    fn found(wish: &Wish) -> Option<usize> {
        let offered = [
            (1920, 1080, 60_000),
            (1920, 1080, 59_940),
            (1920, 1080, 143_981),
            (1280, 720, 59_940),
        ];
        wish.among(
            offered
                .into_iter()
                .map(|(w, h, rate)| (Size { w, h }, rate)),
        )
    }

    #[test]
    fn accepts_the_nearest_rate_of_that_size_or_the_fastest() {
        assert_eq!(found(&wish(1920, 1080, Some(59_940))), Some(1));
        assert_eq!(found(&wish(1920, 1080, Some(144_000))), Some(2));
        assert_eq!(found(&wish(1920, 1080, None)), Some(2));
        assert_eq!(found(&wish(1280, 720, Some(60_000))), Some(3));
    }

    #[test]
    fn rejects_a_size_or_a_rate_that_is_not_offered() {
        assert_eq!(found(&wish(1920, 1200, None)), None);
        assert_eq!(found(&wish(1920, 1080, Some(120_000))), None);
        assert_eq!(found(&wish(1280, 720, Some(144_000))), None);
    }
}
