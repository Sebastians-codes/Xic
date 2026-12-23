//! Swipes of three or more fingers and pinches of two, told apart from
//! scrolling. Pure: the counting touches of each frame in, gestures out.

use std::time::Duration;

/// Three fingers further than this, in millimetres, are swiping: more than
/// a tap may wobble.
const SWIPE_START: f64 = 3.0;
/// Two fingers this much further apart or closer, in millimetres, may pinch.
const PINCH_START: f64 = 4.0;
/// A pinch changes the fingers' distance by this many times what it moves
/// their middle: one resting finger and one moving still pinches.
const PINCH_SHARE: f64 = 1.5;
/// Two fingers that moved together this far scroll until one is lifted.
const SCROLL_START: f64 = 4.0;
/// The speed fingers let go with is what they did this long before.
const WINDOW: Duration = Duration::from_millis(100);
/// Fingers that moved nothing for this long were resting when they lifted.
const RESTED: Duration = Duration::from_millis(50);
/// Frames of motion kept: more than a window holds at any pad's rate.
const KEPT: usize = 32;

/// What fingers did that is neither pointing nor scrolling. Distances in
/// millimetres on the pad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture {
    /// `toward` is how far they came to be seen as swiping.
    SwipeBegin {
        fingers: u32,
        toward: [f64; 2],
    },
    SwipeUpdate([f64; 2]),
    /// Millimetres a second when the first finger lifted.
    SwipeEnd {
        velocity: [f64; 2],
        cancelled: bool,
    },
    PinchBegin,
    /// `scale` against the fingers' distance when it began, `rotation` in
    /// degrees clockwise since the last update.
    PinchUpdate {
        delta: [f64; 2],
        scale: f64,
        rotation: f64,
    },
    PinchEnd {
        cancelled: bool,
    },
}

/// The counting touches of one frame.
pub(super) struct Touches {
    /// How many fingers there are, followed or not.
    pub fingers: usize,
    /// Their mean way since the last frame.
    pub delta: [f64; 2],
    /// Where the first two followed ones are.
    pub pair: Option<[[f64; 2]; 2]>,
    /// The pad is pressed down.
    pub pressed: bool,
    /// Nothing touches the pad at all.
    pub lifted: bool,
}

/// Two fingers' middle, distance apart and angle.
#[derive(Clone, Copy, Debug)]
struct Pair {
    middle: [f64; 2],
    apart: f64,
    angle: f64,
}

impl Pair {
    fn of([a, b]: [[f64; 2]; 2]) -> Self {
        let line = [b[0] - a[0], b[1] - a[1]];
        Pair {
            middle: [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0],
            apart: line[0].hypot(line[1]),
            angle: line[1].atan2(line[0]).to_degrees(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
enum State {
    #[default]
    Idle,
    /// Several fingers, not yet known for what.
    Watching {
        fingers: usize,
        travel: [f64; 2],
        first: Option<Pair>,
    },
    Scrolling,
    Swiping {
        fingers: usize,
    },
    Pinching {
        began: Pair,
        last: Pair,
    },
    /// A gesture ended: nothing counts until all fingers are up.
    Spent,
}

/// The last frames' motion, for the speed at the end.
#[derive(Clone, Copy, Debug)]
struct Speed {
    frames: [(Duration, [f64; 2]); KEPT],
    count: usize,
    since: Duration,
    moved: Duration,
}

impl Speed {
    fn new(now: Duration) -> Self {
        Speed {
            frames: [(Duration::ZERO, [0.0; 2]); KEPT],
            count: 0,
            since: now,
            moved: now,
        }
    }

    fn add(&mut self, now: Duration, delta: [f64; 2]) {
        if delta != [0.0; 2] {
            self.frames[self.count % KEPT] = (now, delta);
            self.count += 1;
            self.moved = now;
        }
    }

    fn at(&self, now: Duration) -> [f64; 2] {
        let start = self.moved.saturating_sub(WINDOW).max(self.since);
        let time = (self.moved - start).as_secs_f64();
        if now.saturating_sub(self.moved) > RESTED || time == 0.0 {
            return [0.0; 2];
        }
        let kept = &self.frames[..self.count.min(KEPT)];
        let mut way = [0.0; 2];
        for (_, delta) in kept.iter().filter(|f| f.0 > start) {
            way = [way[0] + delta[0], way[1] + delta[1]];
        }
        way.map(|w| w / time)
    }
}

#[derive(Debug)]
pub(super) struct Gestures {
    state: State,
    speed: Speed,
}

impl Default for Gestures {
    fn default() -> Self {
        Gestures {
            state: State::Idle,
            speed: Speed::new(Duration::ZERO),
        }
    }
}

impl Gestures {
    /// Takes a frame's touches; a gesture it made goes to `out`. True when
    /// the frame's motion is no pointing or scrolling.
    pub fn frame(
        &mut self,
        now: Duration,
        touches: &Touches,
        out: &mut impl FnMut(Gesture),
    ) -> bool {
        let taken = self.step(now, touches, out);
        if touches.lifted {
            self.state = State::Idle;
        }
        taken
    }

    /// Whether two fingers are scrolling.
    pub fn scrolling(&self) -> bool {
        matches!(self.state, State::Scrolling)
    }

    /// The pad is gone or unheard: the gesture under way, ended as cancelled.
    /// Fingers it still knows of count for nothing until all are up.
    pub fn cancel(&mut self) -> Option<Gesture> {
        let cancelled = true;
        let end = match self.state {
            State::Swiping { .. } => Gesture::SwipeEnd {
                velocity: [0.0; 2],
                cancelled,
            },
            State::Pinching { .. } => Gesture::PinchEnd { cancelled },
            _ => return None,
        };
        self.state = State::Spent;
        Some(end)
    }

    fn step(&mut self, now: Duration, touches: &Touches, out: &mut impl FnMut(Gesture)) -> bool {
        match self.state {
            State::Swiping { fingers } => {
                self.swipe(now, fingers, touches, out);
                true
            }
            State::Pinching { began, last } => {
                self.pinch(began, last, touches, out);
                true
            }
            State::Spent => true,
            _ if touches.pressed || touches.fingers < 2 => {
                self.state = State::Idle;
                false
            }
            State::Scrolling if touches.fingers == 2 => false,
            _ => self.watch(now, touches, out),
        }
    }

    fn swipe(
        &mut self,
        now: Duration,
        fingers: usize,
        touches: &Touches,
        out: &mut impl FnMut(Gesture),
    ) {
        let cancelled = touches.pressed;
        if cancelled || touches.fingers < fingers {
            let velocity = match cancelled {
                true => [0.0; 2],
                false => self.speed.at(now),
            };
            out(Gesture::SwipeEnd {
                velocity,
                cancelled,
            });
            self.state = State::Spent;
            return;
        }
        self.speed.add(now, touches.delta);
        if touches.delta != [0.0; 2] {
            out(Gesture::SwipeUpdate(touches.delta));
        }
    }

    fn pinch(&mut self, began: Pair, last: Pair, touches: &Touches, out: &mut impl FnMut(Gesture)) {
        let pair = touches.pair.map(Pair::of);
        let Some(pair) = pair.filter(|_| touches.fingers == 2 && !touches.pressed) else {
            let cancelled = touches.pressed;
            out(Gesture::PinchEnd { cancelled });
            self.state = State::Spent;
            return;
        };
        let delta = [0, 1].map(|a| pair.middle[a] - last.middle[a]);
        // The short way round.
        let rotation = (pair.angle - last.angle + 540.0) % 360.0 - 180.0;
        let rotation = if pair.angle == last.angle {
            0.0
        } else {
            rotation
        };
        if delta != [0.0; 2] || rotation != 0.0 || pair.apart != last.apart {
            let scale = pair.apart / began.apart;
            out(Gesture::PinchUpdate {
                delta,
                scale,
                rotation,
            });
        }
        self.state = State::Pinching { began, last: pair };
    }

    /// Fingers that may become a swipe or a pinch.
    fn watch(&mut self, now: Duration, touches: &Touches, out: &mut impl FnMut(Gesture)) -> bool {
        let fingers = touches.fingers;
        let pair = touches.pair.map(Pair::of);
        let (travel, first) = match self.state {
            State::Watching {
                fingers: before,
                travel,
                first,
            } if before == fingers => {
                self.speed.add(now, touches.delta);
                let travel = [travel[0] + touches.delta[0], travel[1] + touches.delta[1]];
                (travel, first.or(pair))
            }
            // The count changed: the way is measured from here.
            _ => {
                self.speed = Speed::new(now);
                ([0.0; 2], pair)
            }
        };
        self.state = State::Watching {
            fingers,
            travel,
            first,
        };
        let moved = travel[0].hypot(travel[1]);
        if fingers > 2 {
            if moved > SWIPE_START {
                self.state = State::Swiping { fingers };
                out(Gesture::SwipeBegin {
                    fingers: fingers as u32,
                    toward: travel,
                });
            }
            return true;
        }
        let (Some(first), Some(pair)) = (first, pair) else {
            return false;
        };
        let spread = (pair.apart - first.apart).abs();
        let way = [0, 1].map(|a| pair.middle[a] - first.middle[a]);
        let way = way[0].hypot(way[1]);
        if spread > PINCH_START && spread > PINCH_SHARE * way && first.apart > 0.0 {
            self.state = State::Pinching {
                began: pair,
                last: pair,
            };
            out(Gesture::PinchBegin);
            return true;
        }
        if way > SCROLL_START && spread < way {
            self.state = State::Scrolling;
        }
        false
    }
}
