use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

use super::*;
use crate::input::codes::{EV_KEY, EV_LED, EV_SYN, LED_CAPSL, LED_NUML};
use crate::input::keyboard::{Action, LOCK, MOD2};

const KEYBOARD: Device = Device {
    major: 13,
    minor: 66,
};

fn keyboard() -> Input {
    Input {
        node: "event2".into(),
        device: KEYBOARD,
        name: "AT Translated Set 2 keyboard".into(),
        what: What {
            keyboard: true,
            ..What::default()
        },
    }
}

/// Bytes of evdev events as the kernel writes them.
fn events(list: &[(u16, u16, i32)]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for &(kind, code, value) in list {
        bytes.extend(1_i64.to_ne_bytes());
        bytes.extend(0_i64.to_ne_bytes());
        bytes.extend(kind.to_ne_bytes());
        bytes.extend(code.to_ne_bytes());
        bytes.extend(value.to_ne_bytes());
    }
    bytes
}

fn press(code: u16, value: i32) -> Vec<u8> {
    events(&[(EV_KEY, code, value), (EV_SYN, 0, 0)])
}

/// A keyboard found, asked for and given: and the other end of it.
fn given() -> (Devices, UnixStream) {
    let mut devices = Devices::default();
    assert!(devices.found(&keyboard()));
    let (ours, theirs) = UnixStream::pair().unwrap();
    devices.taken(KEYBOARD, OwnedFd::from(ours), false);
    (devices, theirs)
}

#[test]
fn a_keyboard_found_is_asked_for_once_and_others_not_at_all() {
    let mut devices = Devices::default();
    assert!(devices.found(&keyboard()));
    assert!(!devices.found(&keyboard()), "asked already");
    let lid = Input {
        what: What {
            switch: true,
            ..What::default()
        },
        ..keyboard()
    };
    let mut other = Devices::default();
    assert!(!other.found(&lid));
}

#[test]
fn what_a_device_given_says_comes_out_as_keys() {
    let (mut devices, mut theirs) = given();
    theirs.write_all(&press(30, 1)).unwrap();
    let mut out = Vec::new();
    devices.read(&mut out, |_| true);
    let down = Event::Key {
        code: 30,
        pressed: true,
    };
    // With the device's own word on when.
    assert_eq!(out, [Event::At(Duration::from_secs(1)), down]);
    assert_eq!(devices.descriptors().count(), 1);
}

#[test]
fn a_device_paused_lets_go_of_its_keys_and_is_not_read_until_given_back() {
    let (mut devices, mut theirs) = given();
    theirs.write_all(&press(42, 1)).unwrap();
    let mut out = Vec::new();
    devices.read(&mut out, |_| true);
    out.clear();
    assert!(devices.stop(KEYBOARD, &mut out));
    assert!(
        out.contains(&Event::Key {
            code: 42,
            pressed: false
        }),
        "{out:?}"
    );
    assert_eq!(devices.descriptors().count(), 0);
    let (again, mut theirs) = UnixStream::pair().unwrap();
    devices.taken(KEYBOARD, OwnedFd::from(again), false);
    theirs.write_all(&press(30, 1)).unwrap();
    out.clear();
    devices.read(&mut out, |_| true);
    assert_eq!(
        out,
        [Event::Key {
            code: 30,
            pressed: true
        }]
    );
}

#[test]
fn a_device_given_paused_is_not_read() {
    let mut devices = Devices::default();
    devices.found(&keyboard());
    let (ours, _theirs) = UnixStream::pair().unwrap();
    devices.taken(KEYBOARD, OwnedFd::from(ours), true);
    assert_eq!(devices.descriptors().count(), 0);
}

#[test]
fn a_device_never_asked_for_is_not_taken() {
    let mut devices = Devices::default();
    let (ours, _theirs) = UnixStream::pair().unwrap();
    devices.taken(KEYBOARD, OwnedFd::from(ours), false);
    assert_eq!(devices.descriptors().count(), 0);
}

#[test]
fn a_device_that_goes_away_while_read_lets_go_of_its_keys() {
    let (mut devices, mut theirs) = given();
    theirs.write_all(&press(125, 1)).unwrap();
    let mut out = Vec::new();
    devices.read(&mut out, |_| true);
    // Not dropped: a process another test starts can hold it open a while.
    theirs.shutdown(std::net::Shutdown::Write).unwrap();
    out.clear();
    devices.read(&mut out, |_| true);
    assert!(
        out.contains(&Event::Key {
            code: 125,
            pressed: false
        }),
        "{out:?}"
    );
    assert_eq!(devices.descriptors().count(), 0);
}

#[test]
fn leaving_the_screen_lets_go_of_everything() {
    let (mut devices, mut theirs) = given();
    theirs.write_all(&press(29, 1)).unwrap();
    let mut out = Vec::new();
    devices.read(&mut out, |_| true);
    out.clear();
    devices.active(false, &mut out);
    assert!(
        out.contains(&Event::Key {
            code: 29,
            pressed: false
        }),
        "{out:?}"
    );
}

#[test]
fn stamps_count_the_reports_and_keep_the_first_and_last_time() {
    let raw = |kind, code, ms| Raw {
        time: Duration::from_millis(ms),
        kind,
        code,
        value: 0,
    };
    let mut stamps = None;
    stamp(&mut stamps, &[raw(EV_KEY, 30, 1), raw(EV_SYN, 0, 2)]);
    stamp(&mut stamps, &[raw(EV_SYN, 0, 5), raw(EV_SYN, 0, 9)]);
    let ms = Duration::from_millis;
    assert_eq!(stamps, Some((3, ms(2), ms(9))));
}

#[test]
fn stamps_take_nothing_that_is_no_report() {
    let mut stamps = None;
    let dropped = Raw {
        time: Duration::from_millis(4),
        kind: EV_SYN,
        code: 3,
        value: 0,
    };
    stamp(&mut stamps, &[dropped]);
    assert_eq!(stamps, None);
}

#[test]
fn a_device_with_nothing_to_say_is_not_read_and_one_with_something_is() {
    let (mut devices, mut theirs) = given();
    theirs.write_all(&press(30, 1)).unwrap();
    let mut out = Vec::new();
    devices.read(&mut out, |at| at != 0);
    assert_eq!(out, []);
    devices.read(&mut out, |at| at == 0);
    // The key and when it was pressed.
    assert_eq!(out.len(), 2);
}

#[test]
fn stamps_a_trace_left_are_gone_once_reports_are_read_without_one() {
    let (mut devices, mut theirs) = given();
    devices.stamps = Some((1, Duration::ZERO, Duration::ZERO));
    theirs.write_all(&press(30, 1)).unwrap();
    devices.read(&mut Vec::new(), |_| true);
    assert_eq!(devices.take_stamps(), None);
}

/// A socket holds no keys, nor can it be asked: all is let go.
#[test]
fn a_device_that_lost_events_is_asked_what_it_holds_after_its_next_report() {
    let (mut devices, mut theirs) = given();
    theirs.write_all(&press(30, 1)).unwrap();
    let mut out = Vec::new();
    devices.read(&mut out, |_| true);
    out.clear();
    theirs.write_all(&events(&[(EV_SYN, 3, 0)])).unwrap();
    devices.read(&mut out, |_| true);
    assert_eq!(out, [], "its report has not come");
    theirs.write_all(&events(&[(EV_SYN, 0, 0)])).unwrap();
    devices.read(&mut out, |_| true);
    let up = Event::Key {
        code: 30,
        pressed: false,
    };
    assert_eq!(out, [up]);
}

#[test]
fn a_key_held_as_the_keymap_changes_is_told_of_and_let_go_as_it_was_pressed() {
    use crate::input::keyboard::{Action, CONTROL, MOD4};
    use crate::input::layouts::Caps;
    let (mut devices, mut theirs) = given();
    let mut out = Vec::new();
    theirs.write_all(&press(125, 1)).unwrap();
    devices.read(&mut out, |_| true);
    out.clear();
    // Now Caps Lock is Control, and the key that is down nothing.
    let mut keys = Modifiers::new(3);
    keys.add(29, vec![vec![Action::Set(CONTROL)]]);
    devices.use_keys(keys, 2, Caps::Control, &mut out);
    let state = |depressed| Event::ModifierState {
        depressed,
        latched: 0,
        locked: 0,
        group: 2,
    };
    assert_eq!(out, [Event::Modifiers(MOD4), state(MOD4)]);
    assert_eq!(devices.group(), 2);
    out.clear();
    theirs.write_all(&press(58, 1)).unwrap();
    theirs.write_all(&press(125, 0)).unwrap();
    devices.read(&mut out, |_| true);
    assert!(out.contains(&state(MOD4 | CONTROL)), "{out:?}");
    assert_eq!(out.last(), Some(&state(CONTROL)));
}

/// What a keyboard was told of its lights since last asked: Num Lock's and
/// Caps Lock's, each time.
fn lit(theirs: &mut UnixStream) -> Vec<[i32; 2]> {
    theirs.set_nonblocking(true).unwrap();
    let mut told = Vec::new();
    // It ends in "nothing more for now".
    let _ = theirs.read_to_end(&mut told);
    let lights = |report: &[u8]| {
        let one = |at: usize, wanted: u16| {
            let event = &report[at * 24..][..24];
            let half = |at: usize| u16::from_ne_bytes([event[at], event[at + 1]]);
            assert_eq!((half(16), half(18)), (EV_LED, wanted));
            i32::from_ne_bytes(event[20..].try_into().unwrap())
        };
        assert_eq!(report[64..], [0; 8], "a report ends it");
        [one(0, LED_NUML), one(1, LED_CAPSL)]
    };
    told.chunks(72).map(lights).collect()
}

const CAPSLOCK: u16 = 58;
const NUMLOCK: u16 = 69;

/// A keymap with both of them in it.
fn locks() -> Modifiers {
    let mut keys = Modifiers::new(1);
    for (code, locks) in [(CAPSLOCK, LOCK), (NUMLOCK, MOD2)] {
        keys.add(u32::from(code), vec![vec![Action::Lock(locks)]]);
    }
    keys
}

/// Presses a key and lets go of it.
fn tap(devices: &mut Devices, theirs: &mut UnixStream, code: u16) {
    for value in [1, 0] {
        theirs.write_all(&press(code, value)).unwrap();
        devices.read(&mut Vec::new(), |_| true);
    }
}

#[test]
fn a_keyboards_lights_say_what_is_locked() {
    let (mut devices, mut theirs) = given();
    assert_eq!(lit(&mut theirs), [[0, 0]], "whatever the console had on");
    devices.use_keys(locks(), 0, Caps::Layout, &mut Vec::new());
    tap(&mut devices, &mut theirs, CAPSLOCK);
    assert_eq!(lit(&mut theirs), [[0, 1]]);
    tap(&mut devices, &mut theirs, NUMLOCK);
    assert_eq!(lit(&mut theirs), [[1, 1]]);
    // One plugged in meanwhile, or given back, has them too.
    let (again, mut other) = UnixStream::pair().unwrap();
    devices.taken(KEYBOARD, OwnedFd::from(again), false);
    assert_eq!(lit(&mut other), [[1, 1]]);
    tap(&mut devices, &mut other, CAPSLOCK);
    assert_eq!(lit(&mut other), [[1, 0]]);
}

#[test]
fn a_keyboard_is_told_nothing_while_nothing_is_locked_anew() {
    let (mut devices, mut theirs) = given();
    lit(&mut theirs);
    devices.use_keys(locks(), 0, Caps::Escape, &mut Vec::new());
    for code in [30, CAPSLOCK, 42] {
        tap(&mut devices, &mut theirs, code);
    }
    assert_eq!(lit(&mut theirs), [] as [[i32; 2]; 0], "it is Esc");
}

#[test]
fn only_keyboards_have_lights() {
    let mut devices = Devices::default();
    let mouse = Input {
        what: What {
            pointer: true,
            ..What::default()
        },
        ..keyboard()
    };
    assert!(devices.found(&mouse));
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    devices.taken(KEYBOARD, OwnedFd::from(ours), false);
    assert_eq!(lit(&mut theirs), [] as [[i32; 2]; 0]);
}
