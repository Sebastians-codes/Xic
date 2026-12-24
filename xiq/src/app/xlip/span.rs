//! Which part of the clip the strip and the lanes show: all of it, or less,
//! to pick a place more exactly. Pure.

use super::*;
use crate::services::xlip::Pixels;

/// The least shown, in seconds: a picture is then as wide as a thumb.
const LEAST: f64 = 0.25;
/// How much closer one step of the wheel is.
const CLOSER: f64 = 1.25;

/// From and to, in seconds of the clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span(pub f64, pub f64);

impl Span {
    pub fn all(of: &Source) -> Self {
        Span(0.0, of.length)
    }

    pub fn length(&self) -> f64 {
        (self.1 - self.0).max(1e-3)
    }

    pub fn holds(&self, t: f64) -> bool {
        (self.0..=self.1).contains(&t)
    }

    /// How far along it `t` is, 0 to 1 within it.
    pub fn along(&self, t: f64) -> f64 {
        (t - self.0) / self.length()
    }

    /// The second at `x` on `track`, which shows it.
    pub fn second(&self, track: Rect, x: f64) -> f64 {
        let along = ((x - track.x as f64) / track.w.max(1) as f64).clamp(0.0, 1.0);
        self.0 + along * self.length()
    }

    /// `steps` closer, or further away, with `at` staying where it is.
    pub fn zoomed(&self, at: f64, steps: i32, length: f64) -> Self {
        let wide = (self.length() * CLOSER.powi(-steps)).clamp(LEAST.min(length), length);
        let from = at - self.along(at).clamp(0.0, 1.0) * wide;
        Span(from, from + wide).within(length)
    }

    /// Moved by that much of itself.
    pub fn moved(&self, share: f64, length: f64) -> Self {
        let by = share * self.length();
        Span(self.0 + by, self.1 + by).within(length)
    }

    /// Moved no further than needed to show `t`, or a page on if `t` ran out
    /// of it.
    pub fn showing(&self, t: f64, length: f64) -> Self {
        match self.holds(t) {
            true => *self,
            false => Span(t, t + self.length()).within(length),
        }
    }

    fn within(&self, length: f64) -> Self {
        let wide = self.length().min(length);
        let from = self.0.clamp(0.0, length - wide);
        Span(from, from + wide)
    }
}

/// The strip `px`, which shows `was`, stretched to show `now` until one made
/// for that has come.
pub fn stretched(px: &Pixels, was: Span, now: Span) -> Pixels {
    let (w, h) = ((STRIP * STRIP_STILL.0) as usize, STRIP_STILL.1 as usize);
    if was == now || px.len() != w * h {
        return px.clone();
    }
    let from: Vec<Option<usize>> = (0..w)
        .map(|x| was.along(now.0 + (x as f64 + 0.5) / w as f64 * now.length()))
        .map(|along| (0.0..1.0).contains(&along).then_some((along * w as f64) as usize))
        .collect();
    let mut out = Vec::with_capacity(px.len());
    for row in px.chunks_exact(w) {
        out.extend(from.iter().map(|x| x.map_or(0xFF00_0000, |x| row[x.min(w - 1)])));
    }
    std::sync::Arc::new(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACK: Rect = Rect { x: 100, y: 0, w: 1000, h: 10 };

    #[test]
    fn what_is_under_the_pointer_stays_there() {
        let all = Span(0.0, 30.0);
        let at = all.second(TRACK, 350.0);
        let close = all.zoomed(at, 5, 30.0);
        assert!(close.length() < 10.0 && (close.second(TRACK, 350.0) - at).abs() < 1e-9, "{close:?}");
        assert_eq!(close.zoomed(at, -9, 30.0), all);
    }

    #[test]
    fn it_never_leaves_the_clip_nor_gets_closer_than_can_be_seen() {
        let close = Span(0.0, 30.0).zoomed(29.9, 99, 30.0);
        assert!((close.length() - LEAST).abs() < 1e-9 && close.1 <= 30.0);
        assert!((close.moved(9.0, 30.0).1 - 30.0).abs() < 1e-9);
        assert_eq!(close.moved(-1e4, 30.0).0, 0.0);
        // A clip shorter than that is shown whole.
        assert_eq!(Span(0.0, 0.1).zoomed(0.0, 3, 0.1), Span(0.0, 0.1));
    }

    #[test]
    fn it_turns_the_page_for_what_plays_out_of_it() {
        let span = Span(5.0, 10.0);
        assert_eq!(span.showing(7.0, 30.0), span);
        assert_eq!(span.showing(10.1, 30.0), Span(10.1, 15.1));
        assert_eq!(span.showing(29.0, 30.0), Span(25.0, 30.0));
    }

    #[test]
    fn a_strip_is_stretched_to_the_part_wanted() {
        let w = STRIP * STRIP_STILL.0;
        let px: Pixels = std::sync::Arc::new((0..w * STRIP_STILL.1).map(|i| i % w).collect());
        let half = stretched(&px, Span(0.0, 10.0), Span(5.0, 10.0));
        assert_eq!((half[0], half[w as usize - 1]), (w / 2, w - 1));
        assert_eq!(stretched(&px, Span(5.0, 10.0), Span(0.0, 10.0))[0], 0xFF00_0000);
    }
}
