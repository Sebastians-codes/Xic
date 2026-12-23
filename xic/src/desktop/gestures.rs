//! What swipes and pinches do: three fingers move the focused strip sideways
//! and the workspaces up and down, four up are the overview's, and the rest
//! is the client's under the pointer. What is held moves once a picture: with
//! one made, the fingers' way since waits until its frame. A pointer drag goes
//! before the fingers: it ends the gesture under way, and one begun during it
//! does nothing.

use std::time::Duration;

use layout::{Action, Swipe};

use super::{Desktop, OWN};
use crate::config;
use crate::input::touchpad::Gesture;
use crate::server::Order;

/// Whose the gesture under way is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Doing {
    #[default]
    Nobody,
    Layout(Swipe),
    /// The overview, so far open, 0 to 1 (and past it, for a way back).
    Overview(f64),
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
    /// The monitor whose strip or workspaces are held.
    on: u32,
    /// A picture of it was made, and its frame has not come.
    pub(super) drawn: bool,
}

impl Default for Swipes {
    fn default() -> Self {
        Swipes {
            speed: config::SWIPE_PIXELS_PER_MM,
            throw: config::SWIPE_THROW,
            doing: Doing::Nobody,
            pending: 0.0,
            on: OWN,
            drawn: false,
        }
    }
}

impl Swipes {
    /// The overview was opened or closed some other way: the fingers that
    /// held it have no more say.
    pub(super) fn drop_overview(&mut self) {
        if matches!(self.doing, Doing::Overview(_)) {
            (self.doing, self.pending) = (Doing::Nobody, 0.0);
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
                    // With a picture still to be made or shown, this
                    // waits for the one after.
                    if !self.dirty && !self.swipes.drawn {
                        self.move_held();
                    }
                }
                Doing::Overview(_) => {
                    self.swipes.pending -= way[1] / config::OVERVIEW_SWIPE_MM;
                    if !self.dirty && !self.swipes.drawn {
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
                Doing::Overview(_) => {
                    self.move_held();
                    let Doing::Overview(gone) = std::mem::take(&mut self.swipes.doing) else {
                        return;
                    };
                    // Where a flick would carry it.
                    let flick = -velocity[1] / config::OVERVIEW_SWIPE_MM;
                    let thrown = gone + flick * self.swipes.throw.as_secs_f64();
                    self.apply(Action::Overview(thrown > 0.5));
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
            // The clients do not have a pointer that drags.
            Gesture::PinchBegin if self.grab.window().is_some() => {}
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
        // Nothing moves under a window the pointer drags.
        if self.grab.window().is_some() {
            return;
        }
        match fingers {
            // Nothing moves under a locked screen.
            3 if !self.locked => {
                let what = match vertical {
                    true => Swipe::Workspaces,
                    false => Swipe::Strip,
                };
                self.swipes.doing = Doing::Layout(what);
                self.hold_for_fingers();
                self.apply(Action::Grab(what));
            }
            3 => {}
            // Four fingers up are the overview's: no client is told of them.
            4 if vertical && toward[1] < 0.0 => {
                if !self.locked && !self.layout.overview_open() {
                    // One on its way shut is turned round where it is.
                    let on_way = self.monitors();
                    let from = on_way
                        .filter_map(|m| self.layout.overview_progress(m.name()))
                        .next();
                    self.swipes.doing = Doing::Overview(from.unwrap_or(0.0));
                    self.hold_for_fingers();
                    if let Some(from) = from {
                        self.apply(Action::OverviewAt(from));
                    }
                }
            }
            _ => {
                self.swipes.doing = Doing::Client { pinch: false };
                self.order(Order::Gesture(Gesture::SwipeBegin { fingers, toward }));
            }
        }
    }

    /// What is to be done as fingers take hold of what xic moves.
    fn hold_for_fingers(&mut self) {
        // The overview may be on another monitor than the focus.
        let overviewed = match self.swipes.doing {
            Doing::Overview(_) => self
                .monitors()
                .find(|m| self.layout.overview_progress(m.name()).is_some()),
            _ => None,
        };
        let on = overviewed
            .or_else(|| self.focused_monitor())
            .map(|m| m.number());
        (self.swipes.on, self.swipes.drawn) = (on.unwrap_or(OWN), false);
        // Alt let go after this is not to go back.
        self.switcher.stay();
    }

    /// Whether fingers hold the strip, workspaces or overview: each picture made is to
    /// be followed by word of its frame, which lets them move again.
    pub fn holds_fingers(&self) -> bool {
        matches!(self.swipes.doing, Doing::Layout(_) | Doing::Overview(_))
    }

    /// A picture of monitor `number` was made.
    pub(super) fn held_drawn(&mut self, number: u32) {
        self.swipes.drawn |= self.holds_fingers() && number == self.swipes.on;
    }

    /// Monitor `number`'s frame is due: what is held may move again.
    pub(super) fn held_frame(&mut self, number: u32) {
        self.swipes.drawn &= number != self.swipes.on;
        if !self.swipes.drawn {
            self.move_held();
        }
    }

    /// Takes what is held as far as the fingers are by now.
    pub(super) fn move_held(&mut self) {
        let by = std::mem::take(&mut self.swipes.pending);
        if by == 0.0 {
            return;
        }
        match &mut self.swipes.doing {
            Doing::Layout(_) => self.apply(Action::Drag(by)),
            Doing::Overview(gone) => {
                *gone += by;
                let progress = gone.clamp(0.0, 1.0);
                self.apply(Action::OverviewAt(progress));
            }
            _ => {}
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
