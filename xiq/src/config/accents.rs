//! The colours a monitor is drawn in: its three accents, and each says one
//! thing wherever it is. The first ([`super::accent`]) is what is chosen or on,
//! the second ([`level`]) how much there is of something, and the third
//! ([`mark`]) what stands out. Where things of a kind stand together, as what is
//! received and what is sent, they have one each and say no more than that.
//!
//! How many of them are in use is the user's choice (Settings → Theme), and it is
//! one unless they say so. The first stands in for what is not.

use std::sync::atomic::{AtomicU32, AtomicU8, Ordering::Relaxed};

use super::Rgba;
use crate::services::wallpaper;

/// A monitor's: its wallpaper's, or the theme's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colours {
    pub accent: Rgba,
    pub others: [Rgba; 2],
    /// What is not filled ([`super::track`]).
    pub track: Rgba,
}

impl Colours {
    /// With two that go with an accent no wallpaper gave.
    pub fn with(accent: Rgba, track: Rgba) -> Self {
        let solid = |[r, g, b, _]: Rgba| [r, g, b];
        let others = wallpaper::beside(solid(accent), solid(super::bg()), &[0.0; 36]);
        Colours { accent, others: others.map(|[r, g, b]| [r, g, b, 255]), track }
    }

    /// The theme's own. (Nothing else may be in force: outside drawing.)
    pub fn of_theme() -> Self {
        Self::with(super::accent_solid(), super::track())
    }

    /// The three there are to draw with: the first again for what is not in use.
    pub fn in_use(self) -> [Rgba; 3] {
        let [second, third] = self.others;
        in_use(count(), [self.accent, second, third])
    }

    /// On the way to others, 0 to 1.
    pub fn towards(self, to: Self, part: f32) -> Self {
        let mix = |a: Rgba, b: Rgba| std::array::from_fn(|k| (f32::from(a[k]) + (f32::from(b[k]) - f32::from(a[k])) * part).round() as u8);
        Colours {
            accent: mix(self.accent, to.accent),
            others: [0, 1].map(|k| mix(self.others[k], to.others[k])),
            track: mix(self.track, to.track),
        }
    }
}

/// How many accents are in use, 1 to 3.
static COUNT: AtomicU8 = AtomicU8::new(1);

pub fn count() -> u8 {
    COUNT.load(Relaxed)
}

pub fn set_count(count: u8) {
    COUNT.store(count.clamp(1, 3), Relaxed);
}

/// Things can be told apart by them.
pub fn several() -> bool {
    count() > 1
}

/// What a monitor's three are where so many are in use.
pub fn in_use<C: Copy>(count: u8, [first, second, third]: [C; 3]) -> [C; 3] {
    match count {
        0 | 1 => [first; 3],
        2 => [first, second, first],
        _ => [first, second, third],
    }
}

/// The other two of the monitor being drawn (0: none are in force).
static OTHERS: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

pub(super) fn put_others(others: Option<[Rgba; 2]>) {
    let others = others.map_or([0; 2], |both| both.map(u32::from_be_bytes));
    for (to, other) in OTHERS.iter().zip(others) {
        to.store(other, Relaxed);
    }
}

/// How much there is of something: what is pulled, how far a song is, how loud
/// it was.
pub fn level() -> Rgba {
    accents()[1]
}

/// What stands out from what is around it: a star, a mark in a clip, what is
/// new, and what the shell has to say.
pub fn mark() -> Rgba {
    accents()[2]
}

/// Text on [`level`].
pub fn on_level() -> Rgba {
    super::on_fill(level())
}

/// Text on [`mark`].
pub fn on_mark() -> Rgba {
    super::on_fill(mark())
}

/// All three as they are drawn, the one for what is chosen first: for things
/// that stand together and are to be told apart.
pub fn accents() -> [Rgba; 3] {
    let [_, second, third] = all();
    let drawn = |c| if super::frosts_accents() { super::frosted(c) } else { c };
    in_use(count(), [super::accent(), drawn(second), drawn(third)])
}

/// One as programs are told it: as it is drawn here, but not seen through.
pub fn told(accent: Rgba) -> Rgba {
    let [r, g, b, _] = if super::frosts_accents() { super::frosted(accent) } else { accent };
    [r, g, b, 255]
}

/// Those in use before any frost.
pub fn solid() -> [Rgba; 3] {
    in_use(count(), all())
}

/// What the three are on the monitor being drawn, in use or not.
fn all() -> [Rgba; 3] {
    let first = super::accent_solid();
    let [second, third] = match [0, 1].map(|k| OTHERS[k].load(Relaxed)) {
        [0, _] | [_, 0] => Colours::with(first, super::track()).others,
        both => both.map(u32::to_be_bytes),
    };
    [first, second, third]
}

/// What is received or read, and what is sent or written.
pub fn into_and_out() -> [Rgba; 2] {
    let [_, into, out] = accents();
    [into, out]
}

/// Previews are drawn as on a monitor with the wallpaper `XIQ_WALL`, if it is
/// set, with `XIQ_ACCENTS` accents and the border `XIQ_LINE` (a style of
/// [`super::border::STYLES`]).
#[cfg(test)]
pub fn of_preview() {
    let number = |name| std::env::var(name).ok().and_then(|n| n.parse::<u8>().ok());
    set_count(number("XIQ_ACCENTS").unwrap_or(1));
    if let Some(style) = number("XIQ_LINE") {
        super::border::set_style(style);
        super::border::set_width(3);
    }
    if let Some(wall) = std::env::var_os("XIQ_WALL") {
        let palette = wallpaper::small(std::path::Path::new(&wall)).and_then(|px| wallpaper::palette(&px)).expect("a wallpaper with colours");
        super::set_wall_colours(palette.taken(None, super::bg(), super::track()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: Colours = Colours { accent: [0, 0, 0, 255], others: [[10; 4], [20; 4]], track: [0, 0, 0, 100] };
    const TWO: Colours = Colours { accent: [200, 100, 0, 255], others: [[110; 4], [20; 4]], track: [0, 0, 100, 100] };

    #[test]
    fn all_of_them_turn_together() {
        let half = Colours { accent: [100, 50, 0, 255], others: [[60; 4], [20; 4]], track: [0, 0, 50, 100] };
        assert_eq!([0.0, 0.5, 1.0].map(|part| ONE.towards(TWO, part)), [ONE, half, TWO]);
    }

    #[test]
    fn the_first_stands_in_for_those_that_are_not_in_use() {
        let all = ['a', 'b', 'c'];
        assert_eq!([1, 2, 3].map(|count| in_use(count, all)), [['a'; 3], ['a', 'b', 'a'], all]);
        // (What a file says that someone wrote.)
        assert_eq!([in_use(0, all), in_use(9, all)], [['a'; 3], all]);
    }

    #[test]
    fn one_is_in_use_unless_more_are_chosen() {
        assert_eq!((count(), several()), (1, false));
        assert_eq!([level(), mark()], [crate::config::accent(); 2]);
    }

    #[test]
    fn an_accent_no_wallpaper_gave_has_two_more_that_differ() {
        let of = Colours::with([0xd8, 0x64, 0x7e, 255], [0; 4]);
        assert_ne!(of.others[0], of.others[1]);
        assert!(of.others.iter().all(|c| *c != of.accent && c[3] == 255), "{of:?}");
    }
}
