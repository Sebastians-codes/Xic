//! What a device let go of or took up while its events were lost, as the
//! kernel says afterwards.

use super::*;
use crate::input::held::{Held, Touch};
use crate::input::touchpad::{Geometry, Gesture};

const DEVICE: Device = Device {
    major: 13,
    minor: 75,
};
const KEY_A: u16 = 30;
const GEOMETRY: Geometry = Geometry {
    min: [0, 0],
    max: [4000, 2500],
    resolution: [40, 40],
};

/// A device whose reports come 10 ms apart.
struct Feed {
    inputs: Inputs,
    time: Duration,
}

impl Feed {
    fn new(touchpad: bool) -> Self {
        let mut inputs = Inputs::default();
        inputs.set_size(Size { w: 1000, h: 600 });
        let what = What {
            touchpad,
            keyboard: !touchpad,
            pointer: !touchpad,
            ..What::default()
        };
        inputs.add(DEVICE, what, touchpad.then_some(GEOMETRY));
        let time = Duration::from_secs(1);
        Feed { inputs, time }
    }

    /// One report of these events; what came of it.
    fn report(&mut self, events: &[(u16, u16, i32)]) -> Vec<Event> {
        let (mut out, time) = (Vec::new(), self.time);
        for &(kind, code, value) in events.iter().chain([&(EV_SYN, SYN_REPORT, 0)]) {
            let raw = Raw {
                time,
                kind,
                code,
                value,
            };
            self.inputs.feed(DEVICE, &raw, &mut out);
        }
        self.time += Duration::from_millis(10);
        out
    }

    /// Events are lost, after which this is what is held.
    fn lose(&mut self, held: &Held) -> Vec<Event> {
        let mut out = self.report(&[(EV_SYN, SYN_DROPPED, 0)]);
        assert!(self.inputs.unsure(DEVICE), "it is asked");
        self.inputs.recover(DEVICE, held, self.time, &mut out);
        assert!(!self.inputs.unsure(DEVICE), "it is asked once");
        out
    }
}

fn holding(codes: &[u16]) -> Held {
    let mut held = Held::default();
    for &code in codes {
        held.keys[usize::from(code / 8)] |= 1 << (code % 8);
    }
    held
}

/// Whether each press and release of a key or button among `events` was one.
fn presses(events: &[Event]) -> Vec<(u32, bool)> {
    let of = |e: &Event| match *e {
        Event::Key { code, pressed } | Event::Button { code, pressed } => Some((code, pressed)),
        _ => None,
    };
    events.iter().filter_map(of).collect()
}

/// `fingers` side by side, each `x` further right than it was put down.
fn touching(fingers: usize, x: i32) -> Vec<(u16, u16, i32)> {
    let one = |f: i32| {
        [
            (EV_ABS, ABS_MT_SLOT, f),
            (EV_ABS, ABS_MT_TRACKING_ID, 10 + f),
            (EV_ABS, ABS_MT_POSITION_X, 1000 + f * 480 + x),
            (EV_ABS, ABS_MT_POSITION_Y, 1200),
        ]
    };
    (0..fingers as i32).flat_map(one).collect()
}

/// The same of what the kernel says, `last` being the slot it spoke of last.
fn touched(fingers: usize, x: i32, last: usize) -> Held {
    let mut held = holding(&[]);
    for (f, touch) in (0..).zip(held.touches.iter_mut().take(fingers)) {
        *touch = Some(Touch {
            id: 10 + f,
            at: [1000 + f * 480 + x, 1200],
            palm: false,
        });
    }
    held.slot = last;
    held
}

/// Those already touching, `x` further right than they were put down.
fn moved(fingers: usize, x: i32) -> Vec<(u16, u16, i32)> {
    let of = |e: &(u16, u16, i32)| e.1 != ABS_MT_TRACKING_ID;
    touching(fingers, x).into_iter().filter(of).collect()
}

fn count(events: &[Event], which: fn(&Event) -> bool) -> usize {
    events.iter().filter(|e| which(e)).count()
}

const POINTER: fn(&Event) -> bool = |e| matches!(e, Event::Pointer { .. });
const SCROLL: fn(&Event) -> bool = |e| matches!(e, Event::Axis { .. });

#[test]
fn accepts_a_release_that_was_lost() {
    for code in [KEY_A, BTN_LEFT] {
        let mut feed = Feed::new(false);
        let key = u32::from(code);
        assert_eq!(presses(&feed.report(&[(EV_KEY, code, 1)])), [(key, true)]);
        assert_eq!(presses(&feed.lose(&holding(&[]))), [(key, false)]);
        // The next press is one again.
        assert_eq!(presses(&feed.report(&[(EV_KEY, code, 1)])), [(key, true)]);
    }
}

#[test]
fn accepts_a_press_that_was_lost_once() {
    let mut feed = Feed::new(false);
    assert_eq!(
        presses(&feed.lose(&holding(&[KEY_A, BTN_LEFT]))),
        [(30, true), (0x110, true)]
    );
    assert_eq!(presses(&feed.report(&[(EV_KEY, KEY_A, 1)])), []);
    assert_eq!(presses(&feed.report(&[(EV_KEY, KEY_A, 0)])), [(30, false)]);
}

#[test]
fn rejects_changes_where_the_same_is_held_as_before() {
    let mut feed = Feed::new(false);
    feed.report(&[(EV_KEY, KEY_A, 1)]);
    assert_eq!(feed.lose(&holding(&[KEY_A])), []);
    // Nor is one asked that lost nothing, or whose report is not done.
    let mut feed = Feed::new(false);
    assert!(!feed.inputs.unsure(DEVICE));
    let raw = Raw {
        time: feed.time,
        kind: EV_SYN,
        code: SYN_DROPPED,
        value: 0,
    };
    feed.inputs.feed(DEVICE, &raw, &mut Vec::new());
    assert!(!feed.inputs.unsure(DEVICE));
}

#[test]
fn a_finger_lifted_unheard_no_longer_scrolls_with_the_one_left() {
    let mut feed = Feed::new(true);
    feed.report(&touching(2, 0));
    let scrolled = feed.report(&moved(2, 200));
    assert!(count(&scrolled, SCROLL) > 0, "{scrolled:?}");
    feed.lose(&touched(1, 200, 0));
    let mut out = Vec::new();
    for step in 1..10 {
        out.extend(feed.report(&moved(1, 200 + step * 20)));
    }
    assert_eq!((count(&out, SCROLL), count(&out, POINTER)), (0, 9));
}

#[test]
fn a_finger_moved_unheard_does_not_make_the_pointer_jump() {
    let mut feed = Feed::new(true);
    feed.report(&touching(1, 0));
    assert_eq!(count(&feed.lose(&touched(1, 1600, 0)), POINTER), 0);
    assert_eq!(count(&feed.report(&moved(1, 1600)), POINTER), 0);
    assert_eq!(count(&feed.report(&moved(1, 1620)), POINTER), 1);
}

/// Which finger an event is about is said only when that changes: before the
/// kernel is asked, no event may be taken for another finger's.
#[test]
fn what_a_touchpad_says_before_it_is_asked_moves_no_finger() {
    let mut feed = Feed::new(true);
    feed.report(&touching(2, 0));
    let mut out = feed.report(&[(EV_SYN, SYN_DROPPED, 0)]);
    // Of the first finger, though the last one heard of is the second.
    out.extend(feed.report(&[(EV_ABS, ABS_MT_POSITION_X, 1400)]));
    let time = feed.time;
    feed.inputs
        .recover(DEVICE, &touched(2, 400, 0), time, &mut out);
    assert_eq!(out, []);
    // The slot it is about from here on is known again.
    let moved = feed.report(&[(EV_ABS, ABS_MT_POSITION_X, 1440)]);
    let across = |e: &Event| match *e {
        Event::Axis {
            horizontal, value, ..
        } => Some((horizontal, value)),
        _ => None,
    };
    let across: Vec<_> = moved.iter().filter_map(across).collect();
    // One of the two moved a millimetre, so both by half of one.
    let half = (0.5 * config::SCROLL_PIXELS_PER_MM * 256.0).round() as i32;
    assert_eq!(across.len(), 1, "{moved:?}");
    assert_eq!((across[0].0, across[0].1.abs()), (true, half));
}

#[test]
fn a_swipe_whose_fingers_lifted_unheard_ends() {
    let mut feed = Feed::new(true);
    feed.report(&touching(3, 0));
    let begun = feed.report(&moved(3, 400));
    let begins = |e: &Event| matches!(e, Event::Gesture(Gesture::SwipeBegin { .. }));
    assert!(begun.iter().any(begins), "{begun:?}");
    let ended = feed.lose(&Held::default());
    let ends = |e: &Event| matches!(e, Event::Gesture(Gesture::SwipeEnd { .. }));
    assert!(ended.iter().any(ends), "{ended:?}");
}

#[test]
fn a_pad_let_up_unheard_lets_its_button_go_and_makes_no_tap() {
    let mut feed = Feed::new(true);
    feed.report(&touching(1, 0));
    let pressed = feed.report(&[(EV_KEY, BTN_LEFT, 1)]);
    assert_eq!(presses(&pressed), [(0x110, true)]);
    assert_eq!(presses(&feed.lose(&Held::default())), [(0x110, false)]);
    // A finger put down and lost sight of may have gone anywhere since.
    feed.report(&touching(1, 0));
    assert_eq!(presses(&feed.lose(&Held::default())), []);
}

#[test]
fn fingers_the_pad_counts_but_does_not_follow_are_known_again() {
    let mut feed = Feed::new(true);
    feed.report(&touching(1, 0));
    let mut held = touched(1, 0, 0);
    held.keys = holding(&[BTN_LEFT, BTN_TOOL_TRIPLETAP]).keys;
    let middle = u32::from(BTN_MIDDLE);
    assert_eq!(presses(&feed.lose(&held)), [(middle, true)]);
}
