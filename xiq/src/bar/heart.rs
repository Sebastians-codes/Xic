//! The heart in the bar (`Part::Pulse`), as pulse has it: how fast it beats and its colour are
//! how much of the processor is in use, and how far it swells is the busiest single thread.
//! The numbers and colours are pulse's own (`pulse/src/body.rs`, `heart.rs`, `app/ink.rs`): the
//! two are seen beside each other.

use crate::bar::notch::mix;
use crate::config as N;

/// Beats a minute with nothing to do, and with every thread busy.
pub const REST: f32 = 50.0;
pub const MOST: f32 = 180.0;
/// How long a beat takes where there is time for it, and when in it the heart is largest.
const WAVE: f32 = 0.62;
const PEAK: f32 = 0.225;
/// How much larger it gets by the tallest beat, as a part of its size.
pub const SWELL: f32 = 0.25;

/// What it is drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// The beats a minute its colour is of.
    pub rate: f32,
    /// How much larger it is than at rest, 0 to `SWELL`.
    pub swell: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self { rate: REST, swell: 0.0 }
    }
}

/// The beats a minute for that share of the processor.
pub fn rate(share: f32) -> f32 {
    REST + share.clamp(0.0, 1.0) * (MOST - REST)
}

/// The colour of a rate: near the accent while it is calm, then as metal in a fire. The more an
/// accent looks like fire itself, the less there is of it: a red one is no alarm.
pub fn color(rate: f32) -> [u8; 4] {
    let accent = N::accent();
    let red = f32::from(accent[0]) - (f32::from(accent[1]) + f32::from(accent[2])) / 2.0;
    let part = 0.60 * (1.0 - ((red - 40.0) / 140.0).clamp(0.0, 0.9));
    let rgb = |r, g, b| [r, g, b, 0xFF];
    let stops = [
        (REST, mix(rgb(206, 211, 224), accent, part)),
        (70.0, mix(rgb(232, 222, 214), accent, part / 2.0)),
        (95.0, rgb(246, 190, 146)),
        (130.0, rgb(250, 132, 92)),
        (MOST, rgb(255, 72, 72)),
    ];
    let above = stops.iter().position(|stop| rate < stop.0).unwrap_or(stops.len() - 1).max(1);
    let ((low, from), (high, to)) = (stops[above - 1], stops[above]);
    mix(from, to, (rate - low) / (high - low))
}

/// How much of a beat is felt `after` seconds into it, where the next comes `gap` after it:
/// 1 as it is largest, and nothing once it is over.
pub fn felt(after: f32, gap: f32) -> f32 {
    let past = after - PEAK * (gap / WAVE).min(1.0);
    let felt = if past < 0.0 { (past / 0.045).exp() } else { (-past / 0.13).exp() };
    // (The last of it is less than one sees, and would be drawn all the same.)
    if felt < 0.05 { 0.0 } else { felt }
}

/// Seconds into a beat from which on it is felt.
pub fn begins(gap: f32) -> f32 {
    (PEAK * (gap / WAVE).min(1.0) - 0.135).max(0.0)
}

/// How far off a beat is with nothing even about it, as a part of the time to the next.
pub fn stagger(count: u32) -> f32 {
    let mixed = count.wrapping_mul(0x9E37_79B1);
    let mixed = (mixed ^ mixed >> 15).wrapping_mul(0x85EB_CA77);
    (mixed >> 16) as f32 / 65535.0 * 1.2 - 0.45
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_harder_it_works_the_faster_it_beats_and_the_redder_it_is() {
        assert_eq!([0.0, 0.5, 1.0, 7.0].map(rate), [50.0, 115.0, 180.0, 180.0]);
        let red = |rate: f32| {
            let [r, g, b, a] = color(rate).map(f32::from);
            assert_eq!(a, 255.0);
            r - (g + b) / 2.0
        };
        let rates: Vec<f32> = (0..=26).map(|step| red(REST + step as f32 * 5.0)).collect();
        assert!(rates.windows(2).all(|pair| pair[1] > pair[0] - 1.0), "{rates:?}");
        assert!(rates[0] + 60.0 < red(130.0), "calm is no alarm");
        assert_eq!((color(0.0), color(900.0)), (color(REST), color(MOST)));
    }

    #[test]
    fn a_beat_is_felt_at_its_peak_and_is_over_when_the_next_begins() {
        assert_eq!((felt(PEAK, 1.2), felt(0.0, 1.2), felt(0.8, 1.2)), (1.0, 0.0, 0.0));
        for gap in [1.2, 1.0, 0.62, 0.4, 0.333] {
            assert!(felt(begins(gap) - 0.01, gap) < 0.06 && felt(begins(gap) + 0.02, gap) > 0.0, "{gap}");
            assert!(felt(gap, gap) < 0.2, "{gap}: {}", felt(gap, gap));
        }
    }
}
