//! A touchpad's touches turned into what they mean: one finger moves the
//! pointer, two scroll or pinch, more swipe (`gesture.rs`), a quick touch is
//! a click by how many fingers made it, and pressing the pad down clicks by
//! the same count. Touches that
//! began while typing, palms and touches at the side edges count for
//! nothing. Pure: frames of evdev events in, motion in millimetres out.

use std::time::Duration;

use super::codes::*;
use super::held::{Held, SLOTS};
use gesture::{Gestures, Touches};

mod gesture;
pub use gesture::Gesture;

/// Longer than this and a touch is no tap.
pub const TAP_TIME: Duration = Duration::from_millis(180);
/// Moved further than this, in millimetres, and a touch is no tap.
const TAP_MOVE: f64 = 2.0;
/// A touch that begins this close to the left or right edge, in
/// millimetres, counts only once it has come further in.
const EDGE: f64 = 5.0;
/// What a pad without a resolution is taken to be wide, in millimetres.
const ASSUMED_WIDTH: f64 = 100.0;
/// Less than this a frame, in millimetres, is a resting finger's jitter.
const JITTER: f64 = 0.05;

/// The pad's coordinates: their range, and units to the millimetre (0 if
/// the device does not say).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub min: [i32; 2],
    pub max: [i32; 2],
    pub resolution: [i32; 2],
}

/// What a frame of the pad means.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Out {
    /// Move the pointer, in millimetres.
    Motion([f64; 2]),
    /// Scroll, in millimetres the fingers moved.
    Scroll([f64; 2]),
    /// The fingers that scrolled were lifted, or do something else now.
    ScrollEnd,
    Button {
        code: u16,
        pressed: bool,
    },
    Gesture(Gesture),
}

#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    /// Its tracking id while touching.
    id: Option<i32>,
    at: [i32; 2],
    /// Where it was at the end of the last frame; `None` in its first.
    last: Option<[i32; 2]>,
    start: [i32; 2],
    palm: bool,
    /// It began while typing.
    typed: bool,
    /// It began at a side edge and has not come in yet.
    edge: bool,
}

impl Slot {
    fn counts(&self) -> bool {
        self.id.is_some() && !self.palm && !self.typed && !self.edge
    }
}

/// The touches since the pad was last left alone, as a tap in the making.
#[derive(Clone, Copy, Debug, Default)]
struct Tap {
    started: Option<Duration>,
    fingers: usize,
    /// No tap any more: too long, too far, or the pad was pressed.
    spoiled: bool,
}

#[derive(Debug)]
pub struct Touchpad {
    geometry: Geometry,
    /// Units to the millimetre, per axis.
    scale: [f64; 2],
    slots: [Slot; SLOTS],
    slot: usize,
    /// Fingers the pad says touch (`BTN_TOOL_*`), some of which it may not
    /// follow in slots.
    tools: usize,
    pressed: bool,
    /// What the press of the pad was taken as, until released.
    clicked: Option<u16>,
    tap: Tap,
    gestures: Gestures,
    /// Scrolling was told, and not yet its end.
    scrolled: bool,
}

/// The button a click or tap by this many fingers is.
fn by_fingers(fingers: usize) -> u16 {
    match fingers {
        0 | 1 => BTN_LEFT,
        2 => BTN_RIGHT,
        _ => BTN_MIDDLE,
    }
}

impl Touchpad {
    pub fn new(geometry: Geometry) -> Self {
        let width = f64::from((geometry.max[0] - geometry.min[0]).max(1));
        let assumed = width / ASSUMED_WIDTH;
        let scale = geometry
            .resolution
            .map(|r| if r > 0 { f64::from(r) } else { assumed });
        Touchpad {
            geometry,
            scale,
            slots: [Slot::default(); SLOTS],
            slot: 0,
            tools: 0,
            pressed: false,
            clicked: None,
            tap: Tap::default(),
            gestures: Gestures::default(),
            scrolled: false,
        }
    }

    /// One event of a frame; the frame ends with [`frame`](Self::frame).
    pub fn event(&mut self, raw: &Raw) {
        match (raw.kind, raw.code) {
            (EV_ABS, ABS_MT_SLOT) => self.slot = usize::try_from(raw.value).unwrap_or(SLOTS),
            (EV_ABS, code) => self.touch_event(code, raw.value),
            (EV_KEY, BTN_LEFT) => self.pressed = raw.value != 0,
            (EV_KEY, code) => self.tool(code, raw.value != 0),
            _ => {}
        }
    }

    /// What touches the pad after events of it were lost. A finger that is
    /// still the same went its way unseen: the pointer does not jump after
    /// it. Nothing begun before is a tap any more.
    pub fn recover(&mut self, held: &Held) {
        self.slot = held.slot;
        self.pressed = held.has(BTN_LEFT);
        let tools = [
            (4, BTN_TOOL_QUADTAP),
            (3, BTN_TOOL_TRIPLETAP),
            (2, BTN_TOOL_DOUBLETAP),
            (1, BTN_TOOL_FINGER),
        ];
        let tools = tools.into_iter().find(|t| held.has(t.1));
        self.tools = tools.map_or(0, |t| t.0);
        self.tap.spoiled = true;
        for (slot, touch) in self.slots.iter_mut().zip(held.touches) {
            let Some(touch) = touch else {
                slot.id = None;
                continue;
            };
            if slot.id == Some(touch.id) {
                slot.last = slot.last.map(|_| touch.at);
            } else {
                *slot = Slot::default();
                slot.id = Some(touch.id);
            }
            (slot.at, slot.palm) = (touch.at, touch.palm);
        }
    }

    fn touch_event(&mut self, code: u16, value: i32) {
        let Some(slot) = self.slots.get_mut(self.slot) else {
            return;
        };
        match code {
            ABS_MT_TRACKING_ID if value < 0 => slot.id = None,
            ABS_MT_TRACKING_ID => {
                *slot = Slot {
                    id: Some(value),
                    at: slot.at,
                    ..Slot::default()
                };
            }
            ABS_MT_POSITION_X => slot.at[0] = value,
            ABS_MT_POSITION_Y => slot.at[1] = value,
            ABS_MT_TOOL_TYPE => slot.palm = value == MT_TOOL_PALM,
            _ => {}
        }
    }

    fn tool(&mut self, code: u16, on: bool) {
        let fingers = match code {
            BTN_TOOL_FINGER => 1,
            BTN_TOOL_DOUBLETAP => 2,
            BTN_TOOL_TRIPLETAP => 3,
            BTN_TOOL_QUADTAP => 4,
            _ => return,
        };
        match on {
            true => self.tools = fingers,
            false if self.tools == fingers => self.tools = 0,
            false => {}
        }
    }

    /// The frame is complete: what it means goes to `out`. `typing`: keys
    /// were typed just now, so new touches count for nothing.
    pub fn frame(&mut self, time: Duration, typing: bool, out: &mut Vec<Out>) {
        self.begin_touches(typing);
        let fingers = self.fingers();
        // Before the click that ends it.
        if (fingers != 2 || self.pressed) && self.scroll_ends() {
            out.push(Out::ScrollEnd);
        }
        self.follow_tap(time, fingers, out);
        self.follow_click(fingers, out);
        let touches = self.touches();
        let taken = self
            .gestures
            .frame(time, &touches, &mut |g| out.push(Out::Gesture(g)));
        if taken && self.scroll_ends() {
            out.push(Out::ScrollEnd);
        }
        // A pressed pad points, whatever its fingers did before.
        if !taken || self.clicked.is_some() {
            self.follow_motion(out);
        }
        for slot in &mut self.slots {
            slot.last = slot.id.map(|_| slot.at);
        }
    }

    /// Marks touches new in this frame, and lets edge touches in.
    fn begin_touches(&mut self, typing: bool) {
        let (geometry, scale) = (self.geometry, self.scale);
        let at_edge = |x: i32| {
            let from_left = f64::from(x - geometry.min[0]) / scale[0];
            let from_right = f64::from(geometry.max[0] - x) / scale[0];
            from_left.min(from_right) < EDGE
        };
        for slot in &mut self.slots {
            if slot.id.is_none() {
                continue;
            }
            if slot.last.is_none() {
                slot.start = slot.at;
                slot.typed = typing;
                slot.edge = at_edge(slot.at[0]);
            } else if slot.edge && !at_edge(slot.at[0]) {
                // In from here on, without the way it came.
                slot.edge = false;
                slot.last = None;
            }
        }
    }

    /// The counting touches of this frame, as gestures see them.
    fn touches(&self) -> Touches {
        let scale = self.scale;
        let mm = |at: [i32; 2]| [0, 1].map(|a| f64::from(at[a]) / scale[a]);
        let touching = self.slots.iter().filter(|s| s.id.is_some()).count();
        let (mut counted, mut moved) = (0, 0);
        let (mut way, mut pair) = ([0.0; 2], [[0.0; 2]; 2]);
        for slot in self.slots.iter().filter(|s| s.counts()) {
            if let Some(at) = pair.get_mut(counted) {
                *at = mm(slot.at);
            }
            counted += 1;
            if let Some(last) = slot.last {
                let (at, last) = (mm(slot.at), mm(last));
                way = [way[0] + at[0] - last[0], way[1] + at[1] - last[1]];
                moved += 1;
            }
        }
        // Those the pad says touch beyond what it follows; a palm or an edge
        // touch it follows is not one.
        let unfollowed = self.tools.saturating_sub(touching);
        Touches {
            fingers: if counted == 0 {
                0
            } else {
                counted + unfollowed
            },
            delta: way.map(|w| w / f64::from(moved.max(1))),
            pair: (counted >= 2).then_some(pair),
            pressed: self.pressed,
            lifted: touching == 0,
        }
    }

    /// How many fingers count: those followed, or more if the pad says so.
    fn fingers(&self) -> usize {
        let counted = self.slots.iter().filter(|s| s.counts()).count();
        match counted {
            0 => 0,
            n => n.max(self.tools),
        }
    }

    fn follow_tap(&mut self, time: Duration, fingers: usize, out: &mut Vec<Out>) {
        let tap = &mut self.tap;
        if fingers > 0 {
            let started = *tap.started.get_or_insert(time);
            tap.fingers = tap.fingers.max(fingers);
            let scale = self.scale;
            let far = self.slots.iter().filter(|s| s.counts()).any(|s| {
                let d = [0, 1].map(|a| f64::from(s.at[a] - s.start[a]) / scale[a]);
                d[0].hypot(d[1]) > TAP_MOVE
            });
            if far || time.saturating_sub(started) >= TAP_TIME || self.pressed {
                tap.spoiled = true;
            }
            return;
        }
        let ended = std::mem::take(tap);
        let lifted = self.slots.iter().all(|s| s.id.is_none());
        let quick = ended
            .started
            .is_some_and(|started| time.saturating_sub(started) < TAP_TIME);
        if quick && !ended.spoiled && !self.pressed && lifted {
            let code = by_fingers(ended.fingers);
            out.push(Out::Button {
                code,
                pressed: true,
            });
            out.push(Out::Button {
                code,
                pressed: false,
            });
        } else if !lifted && ended.started.is_some() {
            // Fingers that count for nothing still touch: no new tap yet.
            self.tap = Tap {
                spoiled: true,
                ..ended
            };
        }
    }

    fn follow_click(&mut self, fingers: usize, out: &mut Vec<Out>) {
        match (self.pressed, self.clicked) {
            (true, None) => {
                let code = by_fingers(fingers);
                self.clicked = Some(code);
                self.tap.spoiled = true;
                out.push(Out::Button {
                    code,
                    pressed: true,
                });
            }
            (false, Some(code)) => {
                self.clicked = None;
                out.push(Out::Button {
                    code,
                    pressed: false,
                });
            }
            _ => {}
        }
    }

    /// Nothing scrolls any more: whether something did.
    pub fn scroll_ends(&mut self) -> bool {
        std::mem::take(&mut self.scrolled)
    }

    /// The pad is gone or unheard: its gesture, if any, ended as cancelled.
    pub fn cancel(&mut self) -> Option<Gesture> {
        self.gestures.cancel()
    }

    /// One finger moving moves the pointer, two scroll. While the pad is
    /// pressed down, the finger that moves most moves the pointer.
    fn follow_motion(&mut self, out: &mut Vec<Out>) {
        let scale = self.scale;
        let moving = self.slots.iter().filter(|s| s.counts());
        let deltas = moving.filter_map(|s| {
            let last = s.last?;
            Some([0, 1].map(|a| f64::from(s.at[a] - last[a]) / scale[a]))
        });
        let mut found = [[0.0; 2]; SLOTS];
        let mut count = 0;
        for delta in deltas {
            found[count] = delta;
            count += 1;
        }
        let found = &found[..count];
        let size = |d: &[f64; 2]| d[0].hypot(d[1]);
        let still = |d: &[f64; 2]| size(d) == 0.0;
        if self.clicked.is_some() {
            let most = found
                .iter()
                .copied()
                .max_by(|a, b| size(a).total_cmp(&size(b)));
            out.extend(most.filter(|d| !still(d)).map(Out::Motion));
            return;
        }
        match found {
            [one] if !still(one) => out.push(Out::Motion(*one)),
            // Fingers moving against each other are no scroll, but one under
            // way stays one, and a resting finger's jitter is no movement.
            [a, b]
                if !self.gestures.scrolling()
                    && size(a).min(size(b)) > JITTER
                    && a[0] * b[0] + a[1] * b[1] < 0.0 => {}
            [a, b] if !still(a) || !still(b) => {
                self.scrolled = true;
                out.push(Out::Scroll([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
