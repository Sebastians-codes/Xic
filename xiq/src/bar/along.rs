//! Where what a classic bar shows is along it: the middle in the middle of the
//! screen, the song just left of it, or in its place where nothing is in it, and
//! the sides at the ends, with the room that is left. From left to right, and
//! from the top down in a bar at the screen's side.
//!
//! Pure lengths: `bar::full` and `bar::upright` draw it.

use crate::app::STYLE_COMPACT;
use crate::bar::full::{self, PAD};
use crate::bar::parts::{Parts, Side};
use crate::bar::status::{Fitting, Show};

/// From where, and how long.
pub(super) type Stretch = (u32, u32);

pub(super) struct Along<S> {
    pub bar: Stretch,
    /// The parts in the middle.
    pub parts: Fitting,
    /// Those, with what is told of a recording at their end.
    pub middle: Stretch,
    /// The song, as much of it as there is room for.
    pub song: Option<(S, Stretch)>,
    /// Where the left side may reach to, and from where the right one may be.
    pub inner: [u32; 2],
}

/// On a bar that is `bar` of a surface `long`. `told` is how long what is told
/// of a recording is, and `song` says what there is of the song in that much
/// room, and how long that is.
pub(super) fn stretches<S>(v: &Show, parts: &Parts, bar: Stretch, long: u32, told: u32, song: impl Fn(u32) -> Option<(S, u32)>) -> Along<S> {
    let apart = full::apart(v.style);
    let gap = |w: u32| if w > 0 { w + apart } else { 0 };
    let sung = |s: &Option<(S, u32)>| s.as_ref().map_or(0, |s| s.1);
    let [left, right] = [Side::Left, Side::Right].map(|side| v.whole(parts, side));
    // A title in the middle gets what the others leave. The rest is there as
    // long as the bar is long enough, and the sides make way.
    let all = bar.1.saturating_sub(2 * PAD);
    let beside = (gap(left) + gap(sung(&song(u32::MAX)))).max(gap(right));
    let wanted = v.whole(parts, Side::Middle) + told;
    let room = all.saturating_sub(2 * beside).max(wanted).min(all);
    let middle = v.fit(parts, Side::Middle, room.saturating_sub(told));
    let mid = middle.whole + told;

    let (mut bar, screen) = (bar, long / 2);
    let clear = bar.0 + PAD + left + apart;
    // (From where the middle is, or what comes after the song.)
    let (from, song) = if v.style == STYLE_COMPACT {
        // As long as what is in it, which is in the middle of the screen.
        let half = (bar.1.saturating_sub(mid) / 2).saturating_sub(PAD + apart);
        let song = song(half.saturating_sub(left + apart));
        let left = v.fit(parts, Side::Left, half.saturating_sub(gap(sung(&song)))).whole;
        let all = [left, sung(&song), mid, v.fit(parts, Side::Right, half).whole];
        let gaps = all.iter().filter(|w| **w > 0).count().saturating_sub(1) as u32 * apart;
        let whole = (2 * PAD + all.iter().sum::<u32>() + gaps).min(long);
        bar = ((long - whole) / 2, whole);
        (bar.0 + PAD + gap(left) + gap(sung(&song)), song)
    } else if mid > 0 {
        let from = screen.saturating_sub(mid / 2);
        (from, song(from.saturating_sub(apart + clear)))
    } else {
        let end = (bar.0 + bar.1).saturating_sub(PAD + right + apart);
        let song = song(2 * screen.saturating_sub(clear).min(end.saturating_sub(screen)));
        let half = sung(&song).div_ceil(2);
        (screen + if half > 0 { half + apart } else { apart / 2 }, song)
    };
    let before = from.saturating_sub(apart);
    let song = song.map(|(s, long)| (s, (before.saturating_sub(long), long)));
    Along {
        bar,
        parts: middle,
        middle: (from, mid),
        inner: [song.as_ref().map_or(before, |s| s.1.0.saturating_sub(apart)), from + gap(mid)],
        song,
    }
}
