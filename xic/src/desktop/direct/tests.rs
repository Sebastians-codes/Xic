use std::time::Duration;

use layout::Size;

use crate::backend::Event;
use crate::desktop::settings::Change;
use crate::desktop::{Desktop, OWN, Options};
use crate::input::bindings::key;

const LOGO: u32 = 0x40;
const SHIFT: u32 = 0x01;

fn send(desktop: &mut Desktop, event: Event) {
    desktop.handle(event, Duration::ZERO);
}

fn chord(desktop: &mut Desktop, mask: u32, code: u32) {
    send(desktop, Event::Modifiers(mask));
    for pressed in [true, false] {
        send(desktop, Event::Key { code, pressed });
    }
    send(desktop, Event::Modifiers(0));
}

fn fullscreen() -> Desktop {
    let mut desktop = Desktop::new(Options {
        demo: 1,
        alt_is_mod: false,
    });
    send(&mut desktop, Event::Resized(Size { w: 1000, h: 600 }));
    chord(&mut desktop, LOGO | SHIFT, key::F);
    desktop
}

#[test]
fn accepts_a_fullscreen_window_and_rejects_any_other() {
    let mut desktop = fullscreen();
    assert!(desktop.may_scan_out(OWN));
    assert!(!desktop.may_scan_out(7), "no such monitor");
    chord(&mut desktop, LOGO | SHIFT, key::F);
    assert!(!desktop.may_scan_out(OWN));
}

#[test]
fn mod_shift_d_switches_it_off_and_on_again() {
    let mut desktop = fullscreen();
    desktop.dirty = false;
    chord(&mut desktop, LOGO | SHIFT, key::D);
    assert!(desktop.dirty(), "a picture is composed at once");
    assert!(!desktop.may_scan_out(OWN));
    chord(&mut desktop, LOGO | SHIFT, key::D);
    assert!(desktop.may_scan_out(OWN));
}

#[test]
fn other_binds_and_the_clients_keys_leave_it() {
    let mut desktop = fullscreen();
    chord(&mut desktop, 0, key::VOLUME_UP);
    chord(&mut desktop, 0, key::D);
    assert!(desktop.may_scan_out(OWN));
}

#[test]
fn rejects_it_while_switched_off_or_locked() {
    let mut desktop = fullscreen();
    desktop.change(Change::DirectScanout(false));
    assert!(!desktop.may_scan_out(OWN));
    desktop.change(Change::DirectScanout(true));
    assert!(desktop.may_scan_out(OWN));
    desktop.set_locked(true);
    assert!(!desktop.may_scan_out(OWN));
}
