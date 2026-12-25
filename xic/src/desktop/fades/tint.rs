//! The ring's and shadows' colours moving to new ones: what they are a
//! moment into it. Pure.

use std::time::Duration;

use crate::render::scene::Look;

/// The colours that fade: the ring's two ends and the shadows'.
fn colours(look: &Look) -> [u32; 3] {
    [look.focus_ring, look.focus_ring_end, look.shadow.colour]
}

/// `0xRRGGBB` this far (0 to 1) from one to the other.
pub(super) fn mixed(from: u32, to: u32, along: f32) -> u32 {
    let channel = |shift: u32| {
        let [a, b] = [from, to].map(|c| ((c >> shift) & 0xff) as f32);
        ((a + (b - a) * along).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// How far a change of colours is, 0 to 1: slow at both ends. The shell's own
/// colours turn along the same curve, so that its borders and the windows' are
/// alike all the way.
pub(super) fn along(started: Duration, over: Duration, now: Duration) -> f32 {
    let t = now.saturating_sub(started).as_secs_f32() / over.as_secs_f32();
    0.5 - (t.min(1.0) * std::f32::consts::PI).cos() / 2.0
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Tint {
    from: [u32; 3],
    started: Duration,
    /// How long all of it takes, more than nothing.
    over: Duration,
}

impl Tint {
    /// One from what `shown` draws towards what `to` asks, or none where they
    /// are alike.
    pub(super) fn between(
        shown: &Look,
        to: &Look,
        (started, over): (Duration, Duration),
    ) -> Option<Tint> {
        let from = colours(shown);
        (from != colours(to) && !over.is_zero()).then_some(Tint {
            from,
            started,
            over,
        })
    }

    pub(super) fn is_done(&self, now: Duration) -> bool {
        now.saturating_sub(self.started) >= self.over
    }

    /// `look` with the colours as far as they have got.
    pub(super) fn on(&self, mut look: Look, now: Duration) -> Look {
        let along = along(self.started, self.over, now);
        let to = colours(&look);
        let [ring, end, shadow] = std::array::from_fn(|i| mixed(self.from[i], to[i], along));
        (look.focus_ring, look.focus_ring_end) = (ring, end);
        look.shadow.colour = shadow;
        look
    }
}
