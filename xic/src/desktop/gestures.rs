//! What swipes and pinches do: three fingers move the focused strip sideways
//! and the workspaces up and down, four up are the overview's, and the rest
//! is the client's under the pointer. What is held moves once a picture: the
//! fingers' way since is applied when the next one is wanted.

use std::time::Duration;

use layout::{Action, Swipe};

use super::Desktop;
use crate::config;
use crate::input::touchpad::Gesture;
use crate::server::Order;

/// Whose the gesture under way is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Doing {
    #[default]
    Nobody,
    Layout(Swipe),
    /// A client's, a pinch if so.
    Client {
        pinch: bool,
    },
}

#[derive(Debug)]
pub(super) struct Swipes {
    /// Pixels the strip or the workspaces move for a millimetre of finger.
    pub speed: f64,
    /// How far a flick carries: this long at its speed.
    pub throw: Duration,
    doing: Doing,
    /// Pixels the fingers went that the layout has not heard of.
    pending: f64,
}

impl Default for Swipes {
    fn default() -> Self {
        Swipes {
            speed: config::SWIPE_PIXELS_PER_MM,
            throw: config::SWIPE_THROW,
            doing: Doing::Nobody,
            pending: 0.0,
        }
    }
}

/// The part of a pad's way or speed that moves what is held.
fn along(what: Swipe, [x, y]: [f64; 2]) -> f64 {
    match what {
        Swipe::Strip => x,
        Swipe::Workspaces => y,
    }
}

/// Millimetres on the pad as pixels of a client's surface.
fn pixels(way: [f64; 2]) -> [f64; 2] {
    way.map(|v| v * config::TOUCHPAD_PIXELS_PER_MM)
}

impl Desktop {
    pub(super) fn gesture(&mut self, gesture: Gesture) {
        match gesture {
            Gesture::SwipeBegin { fingers, toward } => self.swipe_begins(fingers, toward),
            Gesture::SwipeUpdate(way) => match self.swipes.doing {
                Doing::Layout(what) => {
                    self.swipes.pending += along(what, way) * self.swipes.speed;
                    // With a picture still to be made, this waits for the
                    // one after.
                    if !self.dirty {
                        self.move_held();
                    }
                }
                Doing::Client { .. } => {
                    self.order(Order::Gesture(Gesture::SwipeUpdate(pixels(way))));
                }
                Doing::Nobody => {}
            },
            Gesture::SwipeEnd {
                velocity,
                cancelled,
            } => match self.swipes.doing {
                Doing::Layout(what) => {
                    self.move_held();
                    let velocity = along(what, velocity) * self.swipes.speed;
                    let throw = self.swipes.throw;
                    self.swipes.doing = Doing::Nobody;
                    self.apply(Action::LetGo { velocity, throw });
                }
                Doing::Client { .. } => {
                    self.swipes.doing = Doing::Nobody;
                    let velocity = [0.0; 2];
                    self.order(Order::Gesture(Gesture::SwipeEnd {
                        velocity,
                        cancelled,
                    }));
                }
                Doing::Nobody => {}
            },
            Gesture::PinchBegin => {
                self.swipes.doing = Doing::Client { pinch: true };
                self.order(Order::Gesture(gesture));
            }
            Gesture::PinchUpdate {
                delta,
                scale,
                rotation,
            } => self.order(Order::Gesture(Gesture::PinchUpdate {
                delta: pixels(delta),
                scale,
                rotation,
            })),
            Gesture::PinchEnd { .. } => {
                self.swipes.doing = Doing::Nobody;
                self.order(Order::Gesture(gesture));
            }
        }
    }

    fn swipe_begins(&mut self, fingers: u32, toward: [f64; 2]) {
        let vertical = toward[1].abs() > toward[0].abs();
        self.swipes.pending = 0.0;
        self.swipes.doing = Doing::Nobody;
        match fingers {
            // Nothing moves under a locked screen.
            3 if !self.locked => {
                let what = match vertical {
                    true => Swipe::Workspaces,
                    false => Swipe::Strip,
                };
                self.swipes.doing = Doing::Layout(what);
                self.apply(Action::Grab(what));
            }
            3 => {}
            4 if vertical && toward[1] < 0.0 => {
                if !self.locked {
                    self.apply(Action::Overview);
                }
            }
            _ => {
                self.swipes.doing = Doing::Client { pinch: false };
                self.order(Order::Gesture(Gesture::SwipeBegin { fingers, toward }));
            }
        }
    }

    /// Takes what is held as far as the fingers are by now.
    pub(super) fn move_held(&mut self) {
        let by = std::mem::take(&mut self.swipes.pending);
        if by != 0.0 && matches!(self.swipes.doing, Doing::Layout(_)) {
            self.apply(Action::Drag(by));
        }
    }

    /// The fingers are no longer ours to follow: whatever they held settles
    /// where it is nearest.
    pub(super) fn end_gesture(&mut self) {
        let cancelled = true;
        let velocity = [0.0; 2];
        let end = match self.swipes.doing {
            Doing::Nobody => return,
            Doing::Client { pinch: true } => Gesture::PinchEnd { cancelled },
            _ => Gesture::SwipeEnd {
                velocity,
                cancelled,
            },
        };
        self.gesture(end);
    }
}
