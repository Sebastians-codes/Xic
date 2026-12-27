//! Recorded evdev streams (`streams/*.stream`) through the seat, against the
//! events they gave (`*.golden`; `XIC_BLESS=1` approves new output).

use layout::Size;

use super::*;
use crate::input::stream::{Line, parse_line};
use crate::input::touchpad::{Geometry, Gesture};

/// The devices after a stream, on a 1000x600 monitor, and its events.
fn fed(stream: &str) -> (Inputs, Vec<Event>) {
    let mut inputs = Inputs::default();
    inputs.set_size(Size { w: 1000, h: 600 });
    let mut out = Vec::new();
    inputs.start(&mut out);
    for line in stream.lines() {
        match parse_line(line) {
            Some(Line::Device(device, what, geometry)) => inputs.add(device, what, geometry),
            Some(Line::Event(device, raw)) => inputs.feed(device, &raw, &mut out),
            Some(Line::NextGroup) => inputs.next_group(&mut out),
            None => {}
        }
    }
    (inputs, out)
}

/// The backend events a stream comes to, one a line.
fn run(stream: &str) -> String {
    let (_, out) = fed(stream);
    out.iter().map(|e| format!("{e:?}\n")).collect()
}

fn matches(name: &str) {
    let dir = format!("{}/src/input/devices/streams", env!("CARGO_MANIFEST_DIR"));
    let stream = std::fs::read_to_string(format!("{dir}/{name}.stream")).unwrap();
    let got = run(&stream);
    let path = format!("{dir}/{name}.golden");
    if std::env::var_os("XIC_BLESS").is_some() {
        std::fs::write(&path, &got).unwrap();
    }
    let wanted = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(got, wanted, "{name}: XIC_BLESS=1 approves");
}

#[test]
fn typing_with_shift_and_a_held_key_s_repeats() {
    matches("typing");
}

#[test]
fn a_mod_bind_and_the_emergency_exit() {
    matches("binds");
}

#[test]
fn alt_gr_is_alt_in_us_and_level_three_in_se() {
    matches("layouts");
}

#[test]
fn a_key_held_on_two_keyboards_counts_once() {
    matches("two_keyboards");
}

#[test]
fn a_mouse_moves_slow_and_fast_clicks_and_scrolls_by_steps() {
    matches("mouse");
}

#[test]
fn every_report_of_an_8_khz_mouse_is_told_raw_with_its_own_microsecond() {
    matches("high_rate");
}

#[test]
fn a_touchpad_moves_taps_scrolls_and_clicks() {
    matches("touchpad");
}

#[test]
fn a_touchpad_ignores_a_touch_begun_while_typing() {
    matches("touchpad_typing");
}

#[test]
fn what_a_device_said_after_losing_events_counts_from_its_next_report() {
    matches("dropped");
}

#[test]
fn a_device_unplugged_with_keys_down_lets_them_go() {
    let keyboard = Device {
        major: 13,
        minor: 66,
    };
    let mut inputs = Inputs::default();
    let what = What {
        keyboard: true,
        ..What::default()
    };
    inputs.add(keyboard, what, None);
    let mut out = Vec::new();
    let key = |code, value| Raw {
        time: Duration::from_secs(1),
        kind: EV_KEY,
        code,
        value,
    };
    inputs.feed(keyboard, &key(125, 1), &mut out);
    inputs.feed(keyboard, &key(30, 1), &mut out);
    out.clear();
    inputs.remove(keyboard, &mut out);
    let released: Vec<_> = out
        .iter()
        .filter(|e| matches!(e, Event::Key { pressed: false, .. }))
        .collect();
    assert_eq!(released.len(), 2, "{out:?}");
    assert!(out.contains(&Event::Modifiers(0)), "{out:?}");
}

#[test]
fn leaving_the_screen_lets_every_key_go_and_keeps_num_lock() {
    let keyboard = Device {
        major: 13,
        minor: 66,
    };
    let mut inputs = Inputs::default();
    let what = What {
        keyboard: true,
        ..What::default()
    };
    inputs.add(keyboard, what, None);
    let mut out = Vec::new();
    for (code, value) in [(69, 1), (69, 0), (42, 1)] {
        let raw = Raw {
            time: Duration::from_secs(1),
            kind: EV_KEY,
            code,
            value,
        };
        inputs.feed(keyboard, &raw, &mut out);
    }
    out.clear();
    inputs.release_all(&mut out);
    let last = out.last().copied();
    assert_eq!(
        last,
        Some(Event::ModifierState {
            depressed: 0,
            latched: 0,
            locked: 0x10,
            group: 0
        }),
        "{out:?}"
    );
}

/// A touchpad with three fingers part way through a swipe.
fn swiping() -> (Inputs, Device) {
    let pad = Device {
        major: 13,
        minor: 70,
    };
    let mut inputs = Inputs::default();
    let what = What {
        touchpad: true,
        ..What::default()
    };
    let geometry = Geometry {
        min: [0, 0],
        max: [4000, 2500],
        resolution: [40, 40],
    };
    inputs.add(pad, what, Some(geometry));
    let mut out = Vec::new();
    let mut say = |kind, code, value| {
        let time = Duration::from_secs(1);
        let raw = Raw {
            time,
            kind,
            code,
            value,
        };
        inputs.feed(pad, &raw, &mut out);
    };
    let (slot, id, x, y) = (0x2f, 0x39, 0x35, 0x36);
    for finger in 0..3 {
        say(EV_ABS, slot, finger);
        say(EV_ABS, id, finger);
        say(EV_ABS, x, 1000 + finger * 480);
        say(EV_ABS, y, 1200);
    }
    say(EV_SYN, SYN_REPORT, 0);
    for finger in 0..3 {
        say(EV_ABS, slot, finger);
        say(EV_ABS, x, 1400 + finger * 480);
    }
    say(EV_SYN, SYN_REPORT, 0);
    let begun = |e: &Event| matches!(e, Event::Gesture(Gesture::SwipeBegin { .. }));
    assert!(out.iter().any(begun), "{out:?}");
    (inputs, pad)
}

const CANCELLED: Event = Event::Gesture(Gesture::SwipeEnd {
    velocity: [0.0; 2],
    cancelled: true,
});

#[test]
fn a_touchpad_gone_mid_swipe_ends_it_cancelled() {
    let (mut inputs, pad) = swiping();
    let mut out = Vec::new();
    inputs.remove(pad, &mut out);
    assert_eq!(out, [CANCELLED]);
}

#[test]
fn leaving_the_screen_mid_swipe_ends_it_cancelled_once() {
    let (mut inputs, pad) = swiping();
    let mut out = Vec::new();
    inputs.release_all(&mut out);
    assert_eq!(out, [CANCELLED]);
    out.clear();
    inputs.remove(pad, &mut out);
    assert_eq!(out, []);
}

#[test]
fn a_touchpad_gone_mid_scroll_ends_it() {
    let pad = Device {
        major: 13,
        minor: 75,
    };
    let stream = "device 13:75 touchpad 0 0 4000 2500 40 40\n\
        13:75 1.000000 EV_ABS 47 0\n13:75 1.000000 EV_ABS 57 1\n\
        13:75 1.000000 EV_ABS 53 1000\n13:75 1.000000 EV_ABS 54 1000\n\
        13:75 1.000000 EV_ABS 47 1\n13:75 1.000000 EV_ABS 57 2\n\
        13:75 1.000000 EV_ABS 53 1800\n13:75 1.000000 EV_ABS 54 1000\n\
        13:75 1.000000 EV_SYN 0 0\n\
        13:75 1.010000 EV_ABS 54 1200\n13:75 1.010000 EV_SYN 0 0\n";
    let (mut inputs, out) = fed(stream);
    let scrolls = |e: &Event| matches!(e, Event::Axis { finger: true, .. });
    assert!(out.iter().any(scrolls), "{out:?}");
    let mut out = Vec::new();
    inputs.remove(pad, &mut out);
    assert_eq!(out, [Event::AxisStop]);
}

/// Two keyboards, and the presses and releases that come of what is done to
/// them.
struct Two {
    inputs: Inputs,
    out: Vec<Event>,
}

const FIRST: Device = Device {
    major: 13,
    minor: 64,
};
const SECOND: Device = Device {
    major: 13,
    minor: 65,
};

impl Two {
    fn new() -> Self {
        let mut inputs = Inputs::default();
        for device in [FIRST, SECOND] {
            inputs.add(device, What::default(), None);
        }
        let out = Vec::new();
        Two { inputs, out }
    }

    fn choose(&mut self, caps: Caps) {
        let keys = Modifiers::default();
        self.inputs.use_keys(keys, 0, caps, &mut self.out);
    }

    fn key(&mut self, device: Device, code: u16, down: bool) -> Vec<(u32, bool)> {
        let raw = Raw {
            time: Duration::ZERO,
            kind: EV_KEY,
            code,
            value: i32::from(down),
        };
        self.inputs.feed(device, &raw, &mut self.out);
        self.told()
    }

    fn told(&mut self) -> Vec<(u32, bool)> {
        let of = |e: Event| match e {
            Event::Key { code, pressed } => Some((code, pressed)),
            _ => None,
        };
        self.out.drain(..).filter_map(of).collect()
    }
}

const ESCAPE: u32 = KEY_ESC as u32;

#[test]
fn caps_lock_is_told_of_as_the_key_it_was_chosen_to_be() {
    let mut two = Two::new();
    assert_eq!(two.key(FIRST, KEY_CAPSLOCK, true), [(ESCAPE, true)]);
    assert_eq!(two.key(FIRST, KEY_CAPSLOCK, false), [(ESCAPE, false)]);
    two.choose(Caps::Layout);
    let caps = u32::from(KEY_CAPSLOCK);
    assert_eq!(two.key(FIRST, KEY_CAPSLOCK, true), [(caps, true)]);
    assert_eq!(two.key(FIRST, KEY_CAPSLOCK, false), [(caps, false)]);
}

#[test]
fn escape_and_a_caps_lock_that_is_one_are_one_key_that_goes_up_with_the_last() {
    for other in [FIRST, SECOND] {
        let mut two = Two::new();
        assert_eq!(two.key(FIRST, KEY_CAPSLOCK, true), [(ESCAPE, true)]);
        assert_eq!(two.key(other, KEY_ESC, true), []);
        assert_eq!(two.key(FIRST, KEY_CAPSLOCK, false), []);
        assert_eq!(two.key(other, KEY_ESC, false), [(ESCAPE, false)]);
    }
}

#[test]
fn a_caps_lock_held_as_it_is_chosen_anew_goes_up_as_what_it_was() {
    let mut two = Two::new();
    two.key(FIRST, KEY_CAPSLOCK, true);
    two.choose(Caps::Backspace);
    assert_eq!(two.key(FIRST, KEY_CAPSLOCK, false), [(ESCAPE, false)]);
    let backspace = u32::from(KEY_BACKSPACE);
    assert_eq!(two.key(FIRST, KEY_CAPSLOCK, true), [(backspace, true)]);
}

#[test]
fn a_keyboard_gone_with_both_held_lets_go_of_one_escape() {
    for leave in [false, true] {
        let mut two = Two::new();
        two.key(FIRST, KEY_CAPSLOCK, true);
        two.key(FIRST, KEY_ESC, true);
        match leave {
            true => two.inputs.release_all(&mut two.out),
            false => two.inputs.remove(FIRST, &mut two.out),
        }
        assert_eq!(two.told(), [(ESCAPE, false)]);
    }
}
