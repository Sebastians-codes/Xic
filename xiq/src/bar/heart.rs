//! The heart in the bar (`Part::Pulse`): how hard the machine works, in a colour.
//!
//! It goes by steps and not by the share itself, which is another one at every
//! look: the bar is drawn again only when there is something to tell.

use crate::bar::notch::mix;
use crate::config as N;

/// The share of the processor's time from which on each step is.
const FROM: [f32; 4] = [0.35, 0.55, 0.75, 0.9];
/// It goes back a step only this far below where that began: a load that is
/// about there would else have it change all the time.
const BACK: f32 = 0.08;

/// The step for that load, after that one.
pub fn step(load: f32, was: u8) -> u8 {
    let reached = |from: f32| FROM.iter().filter(|f| load >= **f - from).count() as u8;
    was.clamp(reached(0.0), reached(BACK))
}

/// How warm it is on a step, 0 to 1.
pub fn warmth(step: u8) -> f32 {
    f32::from(step) / FROM.len() as f32
}

/// The accent at rest, and from there over amber to red.
pub fn color(warmth: f32) -> [u8; 4] {
    mix(mix(N::accent(), N::NIGHT_TINT, warmth * 2.0), N::ERROR, warmth * 2.0 - 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_harder_it_works_the_warmer_it_is() {
        assert_eq!([0.0, 0.3, 0.4, 0.6, 0.8, 1.0].map(|load| step(load, 0)), [0, 0, 1, 2, 3, 4]);
        assert_eq!([1.0, 0.7, 0.3, 0.0].map(|load| step(load, 4)), [4, 3, 1, 0]);
        assert_eq!((color(0.0), color(0.5), color(1.0)), (N::accent(), N::NIGHT_TINT, N::ERROR));
    }

    #[test]
    fn a_load_about_a_step_leaves_it_as_it_is() {
        let mut now = step(0.56, 0);
        for load in [0.54, 0.56, 0.5, 0.57, 0.49] {
            now = step(load, now);
            assert_eq!(now, 2, "{load}");
        }
        assert_eq!(step(0.46, now), 1);
    }
}
