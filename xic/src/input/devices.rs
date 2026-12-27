//! The session's input devices as one seat: each device's evdev events,
//! frame by frame, become the backend events the desktop and server already
//! take from the nested backend. One keyboard state for every keyboard, one
//! pointer for every mouse and touchpad. Pure: events and their times in,
//! events out.

use std::time::Duration;

use layout::{Point, Rect, Size};

use super::codes::*;
use super::evdev::Lights;
use super::held::Held;
use super::keyboard::{Keyboard, LOCK, MOD2, Modifiers, Mods};
use super::layouts::Caps;
use super::pointer::{Mover, Place};
use super::touchpad::{self, Geometry, Touchpad};
use crate::backend::Event;
use crate::config;
use crate::devices::input::What;
use crate::log::Level;
use crate::server::Motion;
use crate::session::Device;

/// After a key is typed the touchpad's new touches count for nothing this
/// long.
const TYPING: Duration = Duration::from_millis(300);
/// A wheel's step, in pixels scrolled.
const WHEEL_PIXELS: f64 = 15.0;

#[derive(Debug)]
struct Plugged {
    device: Device,
    touchpad: Option<Touchpad>,
    /// Relative motion and wheels of the frame so far.
    moved: [i32; 2],
    wheels: [i32; 2],
    /// Wheels with steps in 120ths; the coarse ones are then left alone.
    fine: [bool; 2],
    /// What is left of a fine wheel short of a step.
    rest: [i32; 2],
    /// Keys and buttons held down on it, each with the one it was as it went
    /// down: Caps Lock is what the user chose.
    held: Vec<(u16, u16)>,
    /// It lost events: until the next report, nothing it says counts.
    dropped: bool,
    /// It lost events and has not been asked since what it holds.
    unsure: bool,
    /// How often it has.
    losses: u32,
}

/// Every input device of the seat, and what they share.
#[derive(Debug)]
pub struct Inputs {
    keyboard: Keyboard,
    caps: Caps,
    mouse: Mover,
    pad: Mover,
    place: Place,
    plugged: Vec<Plugged>,
    /// When a key other than a modifier was last typed.
    typed: Option<Duration>,
    /// When what was told last happened, as it was told.
    told: Duration,
    /// Reused for each touchpad frame.
    meant: Vec<touchpad::Out>,
}

impl Default for Inputs {
    fn default() -> Self {
        Inputs {
            keyboard: Keyboard::default(),
            caps: Caps::default(),
            mouse: Mover::new(config::MOUSE_PROFILE),
            pad: Mover::new(config::TOUCHPAD_PROFILE),
            place: Place::default(),
            plugged: Vec::new(),
            typed: None,
            told: Duration::ZERO,
            meant: Vec::new(),
        }
    }
}

fn button_count(code: u16) -> bool {
    (BTN_LEFT..=BTN_LAST_MOUSE).contains(&code)
}

impl Inputs {
    /// What clients are told first: how keys repeat, and the modifiers.
    pub fn start(&self, out: &mut Vec<Event>) {
        out.push(Event::RepeatInfo {
            rate: config::REPEAT_RATE,
            delay: config::REPEAT_DELAY,
        });
        push_mods(self.keyboard.mods(), out);
    }

    /// A device to read, a touchpad with its geometry.
    pub fn add(&mut self, device: Device, what: What, geometry: Option<Geometry>) {
        self.plugged.retain(|p| p.device != device);
        self.plugged.push(Plugged {
            device,
            touchpad: geometry.filter(|_| what.touchpad).map(Touchpad::new),
            moved: [0; 2],
            wheels: [0; 2],
            fine: [false; 2],
            rest: [0; 2],
            held: Vec::new(),
            dropped: false,
            unsure: false,
            losses: 0,
        });
    }

    /// The device is gone or paused: what it held is let go.
    pub fn remove(&mut self, device: Device, out: &mut Vec<Event>) {
        let Some(at) = self.plugged.iter().position(|p| p.device == device) else {
            return;
        };
        self.let_go(at, out);
        self.plugged.remove(at);
    }

    /// Lets go of every key and button, as when the session leaves the
    /// screen; the devices stay.
    pub fn release_all(&mut self, out: &mut Vec<Event>) {
        for at in 0..self.plugged.len() {
            self.let_go(at, out);
        }
        if self.keyboard.mods() != self.keyboard.release_all() {
            push_mods(self.keyboard.mods(), out);
        }
    }

    /// Lets go of all that is held on and touches one.
    fn let_go(&mut self, at: usize, out: &mut Vec<Event>) {
        end_touches(self.plugged[at].touchpad.as_mut(), out);
        while !self.plugged[at].held.is_empty() {
            let (_, is) = self.plugged[at].held.remove(0);
            if !self.holds(is) {
                self.key(is, false, out);
            }
        }
    }

    /// Whether some key held down on any of them is this one.
    fn holds(&self, is: u16) -> bool {
        self.plugged
            .iter()
            .any(|p| p.held.iter().any(|h| h.1 == is))
    }

    /// There is one monitor, this large; the pointer stays on it.
    pub fn set_size(&mut self, size: Size) {
        self.place.set_size(size);
    }

    /// The monitors lie here; the pointer stays on them, and its motion is
    /// told in their coordinates.
    pub fn set_areas(&mut self, areas: impl Iterator<Item = Rect>) {
        self.place.set_areas(areas);
    }

    /// Where the pointer is now, if something else moved it.
    pub fn put(&mut self, at: Point) {
        self.place.put(at);
    }

    /// What is locked, as the keyboards' lights say it.
    pub fn lights(&self) -> Lights {
        let locked = self.keyboard.mods().locked;
        Lights {
            num: locked & MOD2 != 0,
            caps: locked & LOCK != 0,
        }
    }

    /// The next keyboard layout.
    pub fn next_group(&mut self, out: &mut Vec<Event>) {
        push_mods(self.keyboard.next_group(), out);
    }

    /// The layout in use, by its place in the keymap.
    pub fn group(&self) -> u32 {
        self.keyboard.group()
    }

    /// Another keymap is in use, in its layout `group`, and Caps Lock is this
    /// from its next press on. The modifiers are told in any case: a client
    /// that takes a keymap forgets them.
    pub fn use_keys(&mut self, keys: Modifiers, group: u32, caps: Caps, out: &mut Vec<Event>) {
        self.caps = caps;
        push_mods(self.keyboard.use_keys(keys, group), out);
    }

    /// One event of a device.
    pub fn feed(&mut self, device: Device, raw: &Raw, out: &mut Vec<Event>) {
        let Some(at) = self.plugged.iter().position(|p| p.device == device) else {
            return;
        };
        let plugged = &mut self.plugged[at];
        match (raw.kind, raw.code) {
            (EV_SYN, SYN_DROPPED) => {
                (plugged.dropped, plugged.unsure) = (true, true);
                // The kernel keeps only a few milliseconds of a fast mouse.
                // Said ever more rarely: a loaded machine may lose often.
                plugged.losses = plugged.losses.saturating_add(1);
                let times = plugged.losses;
                if times.is_power_of_two() {
                    crate::log!(
                        Level::Warn,
                        "input {device}: events lost, read too late; {times} times so far"
                    );
                }
            }
            (EV_SYN, SYN_REPORT) if plugged.dropped => plugged.dropped = false,
            _ if plugged.dropped => {}
            (EV_SYN, SYN_REPORT) => self.report(at, raw.time, out),
            (EV_KEY, code) if raw.value != 2 => self.key_of(at, code, raw, out),
            (EV_REL, code) => relative(plugged, code, raw.value),
            _ => {}
        }
        let plugged = &mut self.plugged[at];
        // Which finger an unsure pad speaks of is not known.
        if let Some(pad) = &mut plugged.touchpad
            && !plugged.unsure
            && (raw.kind == EV_ABS || raw.kind == EV_KEY)
        {
            pad.event(raw);
        }
    }

    /// Whether the device lost events and has reported since: what it holds
    /// is then to be asked of it, for [`recover`](Self::recover).
    pub fn unsure(&self, device: Device) -> bool {
        let found = self.plugged.iter().find(|p| p.device == device);
        found.is_some_and(|p| p.unsure && !p.dropped)
    }

    /// `held` is what a device that lost events has down and touching it, now
    /// that all it said has been fed: what came or went unheard does so here.
    pub fn recover(&mut self, device: Device, held: &Held, time: Duration, out: &mut Vec<Event>) {
        let Some(at) = self.plugged.iter().position(|p| p.device == device) else {
            return;
        };
        let plugged = &mut self.plugged[at];
        plugged.unsure = false;
        if let Some(pad) = &mut plugged.touchpad {
            pad.recover(held);
        }
        let key = |code, value| Raw {
            time,
            kind: EV_KEY,
            code,
            value,
        };
        // Let go from the last pressed, each going from the list as it is.
        for i in (0..plugged.held.len()).rev() {
            let (code, _) = self.plugged[at].held[i];
            if !held.has(code) {
                self.key_of(at, code, &key(code, 0), out);
            }
        }
        for code in held.codes() {
            self.key_of(at, code, &key(code, 1), out);
        }
        // A finger lifted unheard says nothing more: the pad is seen to now.
        self.report(at, time, out);
    }

    fn key_of(&mut self, at: usize, code: u16, raw: &Raw, out: &mut Vec<Event>) {
        let plugged = &mut self.plugged[at];
        // A touchpad's buttons are its own to make sense of.
        if !is_key(code) && (plugged.touchpad.is_some() || !button_count(code)) {
            return;
        }
        let pressed = raw.value != 0;
        let held = plugged.held.iter().position(|h| h.0 == code);
        if held.is_some() == pressed {
            return;
        }
        let is = match held {
            Some(i) => plugged.held.remove(i).1,
            None => self.caps.stands_for(code),
        };
        // Held by another key or on another device too: only the first press
        // and the last release count.
        let held = self.holds(is);
        if pressed {
            self.plugged[at].held.push((code, is));
        }
        if held {
            return;
        }
        if pressed && is_key(is) && !self.keyboard.is_modifier(u32::from(is)) {
            self.typed = Some(raw.time);
        }
        self.at(raw.time, out);
        self.key(is, pressed, out);
    }

    /// What is told next happened at `time`.
    fn at(&mut self, time: Duration, out: &mut Vec<Event>) {
        if std::mem::replace(&mut self.told, time) != time {
            out.push(Event::At(time));
        }
    }

    /// A key or button that changes, on whatever device: what clients and
    /// binds hear.
    fn key(&mut self, code: u16, pressed: bool, out: &mut Vec<Event>) {
        let code = u32::from(code);
        if !is_key(code as u16) {
            out.push(Event::Button { code, pressed });
            return;
        }
        out.push(Event::Key { code, pressed });
        if let Some(mods) = self.keyboard.key(code, pressed) {
            push_mods(mods, out);
        }
    }

    /// A frame of the device is complete.
    fn report(&mut self, at: usize, time: Duration, out: &mut Vec<Event>) {
        let typing = self.typed.is_some_and(|t| time.saturating_sub(t) < TYPING);
        let plugged = &mut self.plugged[at];
        let moved = std::mem::take(&mut plugged.moved);
        let wheels = std::mem::take(&mut plugged.wheels);
        if moved != [0; 2] {
            let by = moved.map(f64::from);
            let fast = self.mouse.motion(by, time);
            let told = self.mouse.fixed(fast);
            self.motion(by, (fast, told), time, out);
        }
        if wheels != [0; 2] {
            self.at(time, out);
            wheel(&mut self.plugged[at], wheels, out);
        }
        let unsure = self.plugged[at].unsure;
        let Some(pad) = self.plugged[at].touchpad.as_mut().filter(|_| !unsure) else {
            return;
        };
        let mut meant = std::mem::take(&mut self.meant);
        pad.frame(time, typing, &mut meant);
        for out_of_pad in meant.drain(..) {
            self.touched(out_of_pad, time, out);
        }
        self.meant = meant;
    }

    fn touched(&mut self, meant: touchpad::Out, time: Duration, out: &mut Vec<Event>) {
        // Motion says when it was itself.
        if !matches!(meant, touchpad::Out::Motion(_)) {
            self.at(time, out);
        }
        match meant {
            touchpad::Out::Motion(mm) => {
                let by = mm.map(|v| v * config::TOUCHPAD_PIXELS_PER_MM);
                let fast = self.pad.motion(by, time);
                let told = self.pad.fixed(fast);
                self.motion(by, (fast, told), time, out);
            }
            touchpad::Out::Scroll(mm) => {
                let sign = if config::NATURAL_SCROLL { -1.0 } else { 1.0 };
                for (axis, horizontal) in [(1, false), (0, true)] {
                    let pixels = mm[axis] * config::SCROLL_PIXELS_PER_MM * sign;
                    let value = (pixels * 256.0).round() as i32;
                    if value != 0 {
                        out.push(Event::Axis {
                            horizontal,
                            value,
                            v120: 0,
                            finger: true,
                        });
                    }
                }
            }
            touchpad::Out::ScrollEnd => out.push(Event::AxisStop),
            touchpad::Out::Gesture(gesture) => out.push(Event::Gesture(gesture)),
            touchpad::Out::Button { code, pressed } => {
                out.push(Event::Button {
                    code: u32::from(code),
                    pressed,
                });
            }
        }
    }

    /// The pointer moved `raw` counts, which move it `fast` pixels, `told`
    /// of in 24.8.
    fn motion(
        &mut self,
        raw: [f64; 2],
        (fast, told): ([f64; 2], [i32; 2]),
        time: Duration,
        out: &mut Vec<Event>,
    ) {
        self.told = time;
        out.push(Event::Relative(Motion {
            time: u64::try_from(time.as_micros()).unwrap_or(u64::MAX),
            by: told,
            raw: raw.map(|c| (c * 256.0).round() as i32),
        }));
        if let Some(at) = self.place.move_by(fast) {
            out.push(Event::Pointer { x: at.x, y: at.y });
        }
    }
}

fn relative(plugged: &mut Plugged, code: u16, value: i32) {
    match code {
        REL_X => plugged.moved[0] += value,
        REL_Y => plugged.moved[1] += value,
        REL_WHEEL_HI_RES => {
            plugged.fine[1] = true;
            plugged.wheels[1] += value;
        }
        REL_HWHEEL_HI_RES => {
            plugged.fine[0] = true;
            plugged.wheels[0] += value;
        }
        REL_WHEEL if !plugged.fine[1] => plugged.wheels[1] += value * WHEEL_STEP,
        REL_HWHEEL if !plugged.fine[0] => plugged.wheels[0] += value * WHEEL_STEP,
        _ => {}
    }
}

/// Wheel turns of a frame, in 120ths of a step: scrolling, and for the
/// vertical wheel a step for the binds at each whole one.
fn wheel(plugged: &mut Plugged, wheels: [i32; 2], out: &mut Vec<Event>) {
    for (axis, horizontal) in [(1, false), (0, true)] {
        let turned = wheels[axis];
        if turned == 0 {
            continue;
        }
        // Up is positive on the wheel and negative in scrolling; right is
        // positive in both.
        let sign = if horizontal { 1.0 } else { -1.0 };
        let pixels = sign * f64::from(turned) / f64::from(WHEEL_STEP) * WHEEL_PIXELS;
        let scroll = Event::Axis {
            horizontal,
            value: (pixels * 256.0).round() as i32,
            v120: if horizontal { turned } else { -turned },
            finger: false,
        };
        plugged.rest[axis] += turned;
        let steps = plugged.rest[axis] / WHEEL_STEP;
        plugged.rest[axis] -= steps * WHEEL_STEP;
        if !horizontal && steps != 0 {
            out.push(Event::Wheel { down: steps < 0 });
        }
        out.push(scroll);
    }
}

/// Ends the scroll or gesture a pad that goes or is unheard was in the
/// middle of.
fn end_touches(pad: Option<&mut Touchpad>, out: &mut Vec<Event>) {
    let Some(pad) = pad else { return };
    if pad.scroll_ends() {
        out.push(Event::AxisStop);
    }
    out.extend(pad.cancel().map(Event::Gesture));
}

fn push_mods(mods: Mods, out: &mut Vec<Event>) {
    out.push(Event::Modifiers(mods.effective()));
    out.push(Event::ModifierState {
        depressed: mods.depressed,
        latched: mods.latched,
        locked: mods.locked,
        group: mods.group,
    });
}

#[cfg(test)]
mod lost;
#[cfg(test)]
mod tests;
