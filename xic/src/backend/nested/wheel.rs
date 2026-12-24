//! What the host says of scrolling besides how far: a wheel's turns, ahead of
//! the scroll they are, and that fingers do it. Pure.

use wire::proto::wl_pointer::{Event as Host, axis, axis_source};

use crate::backend::Event;

/// A wheel's step, in the 120ths scrolling is told in.
const STEP: i32 = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Said {
    /// So many clicks of a wheel, of the scroll that follows.
    Clicked { horizontal: bool, clicks: i32 },
    /// What scrolls in this frame, and whether that is fingers.
    By { finger: bool },
    /// The frame is over.
    Over,
}

/// What an event of the host's pointer says of that.
pub(super) fn said(event: &Host) -> Option<Said> {
    Some(match *event {
        Host::AxisDiscrete {
            axis: along,
            discrete,
        } => Said::Clicked {
            horizontal: along == axis::HORIZONTAL_SCROLL,
            clicks: discrete,
        },
        Host::AxisSource { axis_source: by } => Said::By {
            finger: by == axis_source::FINGER,
        },
        Host::Frame => Said::Over,
        _ => return None,
    })
}

#[derive(Debug, Default)]
pub(super) struct Wheel {
    /// The turns heard of each axis and not yet scrolled: vertical,
    /// horizontal.
    turned: [i32; 2],
    finger: bool,
}

impl Wheel {
    pub fn heard(&mut self, said: Said) {
        match said {
            Said::Clicked { horizontal, clicks } => {
                let turned = &mut self.turned[usize::from(horizontal)];
                *turned = turned.saturating_add(clicks.saturating_mul(STEP));
            }
            Said::By { finger } => self.finger = finger,
            Said::Over => self.finger = false,
        }
    }

    /// `event`, a scroll of a wheel with what was heard of its turns, one of
    /// fingers as that.
    pub fn told(&mut self, event: Event) -> Event {
        match event {
            Event::Axis {
                horizontal, value, ..
            } => Event::Axis {
                horizontal,
                value,
                v120: std::mem::take(&mut self.turned[usize::from(horizontal)]),
                finger: self.finger,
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
            finger: false,
        }
    }

    fn clicked(horizontal: bool, clicks: i32) -> Said {
        Said::Clicked { horizontal, clicks }
    }

    #[test]
    fn accepts_a_wheels_clicks_with_the_scroll_of_their_axis_once() {
        let mut wheel = Wheel::default();
        wheel.heard(clicked(false, -2));
        assert_eq!(wheel.told(scroll(true, 0)), scroll(true, 0));
        assert_eq!(wheel.told(scroll(false, 0)), scroll(false, -240));
        // A scroll after it has no clicks.
        assert_eq!(wheel.told(scroll(false, 0)), scroll(false, 0));
    }

    #[test]
    fn rejects_clicks_beyond_counting() {
        let mut wheel = Wheel::default();
        wheel.heard(clicked(true, i32::MAX));
        assert_eq!(wheel.told(scroll(true, 0)), scroll(true, i32::MAX));
    }

    #[test]
    fn accepts_fingers_for_the_frame_the_host_names_them_in_and_no_other() {
        let mut wheel = Wheel::default();
        let by = |source| {
            said(&Host::AxisSource {
                axis_source: source,
            })
        };
        let fingers = |event| matches!(event, Event::Axis { finger: true, .. });
        for (source, finger) in [
            (axis_source::FINGER, true),
            (axis_source::WHEEL, false),
            (axis_source::CONTINUOUS, false),
        ] {
            wheel.heard(by(source).unwrap());
            assert_eq!(fingers(wheel.told(scroll(false, 0))), finger);
            assert_eq!(fingers(wheel.told(scroll(true, 0))), finger, "both ways");
            wheel.heard(said(&Host::Frame).unwrap());
            assert!(!fingers(wheel.told(scroll(false, 0))));
        }
    }
}
