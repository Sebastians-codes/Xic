//! What the host says of a wheel's turns ahead of the scrolling they are.
//! Pure.

use crate::backend::Event;

/// A wheel's step, in the 120ths scrolling is told in.
const STEP: i32 = 120;

/// The turns heard of each axis and not yet scrolled: vertical, horizontal.
#[derive(Debug, Default)]
pub(super) struct Wheel([i32; 2]);

impl Wheel {
    /// So many clicks of a wheel, of the scroll that follows.
    pub fn clicked(&mut self, horizontal: bool, clicks: i32) {
        let turned = &mut self.0[usize::from(horizontal)];
        *turned = turned.saturating_add(clicks.saturating_mul(STEP));
    }

    /// `event`, a scroll of a wheel with what was heard of its turns.
    pub fn told(&mut self, event: Event) -> Event {
        match event {
            Event::Axis {
                horizontal, value, ..
            } => Event::Axis {
                horizontal,
                value,
                v120: std::mem::take(&mut self.0[usize::from(horizontal)]),
            },
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scroll(horizontal: bool, v120: i32) -> Event {
        Event::Axis {
            horizontal,
            value: 2560,
            v120,
        }
    }

    #[test]
    fn accepts_a_wheels_clicks_with_the_scroll_of_their_axis_once() {
        let mut wheel = Wheel::default();
        wheel.clicked(false, -2);
        assert_eq!(wheel.told(scroll(true, 0)), scroll(true, 0));
        assert_eq!(wheel.told(scroll(false, 0)), scroll(false, -240));
        // A finger's scroll after it has no clicks.
        assert_eq!(wheel.told(scroll(false, 0)), scroll(false, 0));
    }

    #[test]
    fn rejects_clicks_beyond_counting() {
        let mut wheel = Wheel::default();
        wheel.clicked(true, i32::MAX);
        assert_eq!(wheel.told(scroll(true, 0)), scroll(true, i32::MAX));
    }
}
