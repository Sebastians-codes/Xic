//! The ring's and shadows' colours moving to new ones: what they are a
//! moment into it. Pure.

use std::time::Duration;

use super::eased;
use crate::render::scene::Look;

/// The colours that fade: the ring's two ends and the shadows'.
fn colours(look: &Look) -> [u32; 3] {
    [look.focus_ring, look.focus_ring_end, look.shadow.colour]
}

/// `0xRRGGBB` this far (0 to 1) from one to the other.
fn mixed(from: u32, to: u32, along: f32) -> u32 {
    let channel = |shift: u32| {
        let [a, b] = [from, to].map(|c| ((c >> shift) & 0xff) as f32);
        ((a + (b - a) * along).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Tint {
    from: [u32; 3],
    pub(super) started: Duration,
}

impl Tint {
    /// One from what `shown` draws towards what `to` asks, or none where they
    /// are alike.
    pub(super) fn between(shown: &Look, to: &Look, now: Duration) -> Option<Tint> {
        let from = colours(shown);
        (from != colours(to)).then_some(Tint { from, started: now })
    }

    /// `look` with the colours as far as they have got.
    pub(super) fn on(&self, mut look: Look, duration: Duration, now: Duration) -> Look {
        let along = eased(self.started, duration, now);
        let to = colours(&look);
        let [ring, end, shadow] = std::array::from_fn(|i| mixed(self.from[i], to[i], along));
        (look.focus_ring, look.focus_ring_end) = (ring, end);
        look.shadow.colour = shadow;
        look
    }
}
