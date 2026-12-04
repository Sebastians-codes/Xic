use layout::{Size, WorkspaceId};

use super::*;
use crate::input::bindings::key;

const LOGO: u32 = 0x40;

fn desktop(demo: u32) -> Desktop {
    let mut desktop = Desktop::new(Options {
        demo,
        alt_is_mod: false,
    });
    send(&mut desktop, Event::Resized(Size { w: 1000, h: 600 }));
    desktop
}

fn send(desktop: &mut Desktop, event: Event) {
    desktop.handle(event, Duration::ZERO);
}

fn chord(desktop: &mut Desktop, mask: u32, code: u32) {
    send(desktop, Event::Modifiers(mask));
    send(
        desktop,
        Event::Key {
            code,
            pressed: true,
        },
    );
    send(
        desktop,
        Event::Key {
            code,
            pressed: false,
        },
    );
}

fn columns(desktop: &Desktop) -> usize {
    let layout = desktop.layout();
    let current = layout.workspace(layout.current_workspace()).unwrap();
    current.columns().len()
}

#[test]
fn the_first_size_connects_the_monitor_and_opens_the_demo_windows() {
    let mut desktop = desktop(5);
    assert_eq!(columns(&desktop), 5);
    send(&mut desktop, Event::Resized(Size { w: 800, h: 600 }));
    assert_eq!(columns(&desktop), 5);
}

#[test]
fn mod_return_opens_and_mod_q_closes_a_demo_window() {
    let mut desktop = desktop(1);
    chord(&mut desktop, LOGO, key::ENTER);
    assert_eq!(columns(&desktop), 2);
    chord(&mut desktop, LOGO, key::Q);
    chord(&mut desktop, LOGO, key::Q);
    assert_eq!(columns(&desktop), 0);
    assert!(desktop.numbers.is_empty());
}

#[test]
fn keys_without_mod_and_releases_change_nothing() {
    let mut desktop = desktop(2);
    let mut scene = Scene::default();
    desktop.compose(&mut scene);
    chord(&mut desktop, 0, key::ENTER);
    send(&mut desktop, Event::Modifiers(LOGO));
    send(
        &mut desktop,
        Event::Key {
            code: key::ENTER,
            pressed: false,
        },
    );
    assert!(!desktop.dirty());
    assert_eq!(columns(&desktop), 2);
}

#[test]
fn losing_focus_forgets_the_modifiers() {
    let mut desktop = desktop(1);
    send(&mut desktop, Event::Modifiers(LOGO));
    send(&mut desktop, Event::FocusLost);
    send(
        &mut desktop,
        Event::Key {
            code: key::ENTER,
            pressed: true,
        },
    );
    assert_eq!(columns(&desktop), 1);
}

#[test]
fn a_scroll_is_animated_by_frames_until_it_settles() {
    let mut desktop = desktop(5);
    // Let the strip come to rest at its right end first.
    let start = Duration::from_secs(1);
    desktop.handle(Event::Frame, start);
    assert!(!desktop.animating());
    let mut scene = Scene::default();
    desktop.compose(&mut scene);
    desktop.handle(Event::Modifiers(LOGO), start);
    for _ in 0..4 {
        let press = Event::Key {
            code: key::H,
            pressed: true,
        };
        desktop.handle(press, start);
    }
    assert!(desktop.animating());
    desktop.compose(&mut scene);
    let mut moved = 0;
    for ms in (16..2000).step_by(16) {
        if !desktop.animating() {
            break;
        }
        desktop.handle(Event::Frame, start + Duration::from_millis(ms));
        assert!(desktop.dirty());
        let mut next = Scene::default();
        desktop.compose(&mut next);
        moved += usize::from(next != scene);
        scene = next;
    }
    assert!(!desktop.animating() && moved > 3, "{moved}");
    // A frame after that changes nothing.
    desktop.handle(Event::Frame, start + Duration::from_secs(3));
    assert!(!desktop.dirty());
}

#[test]
fn the_wheel_with_mod_steps_workspaces() {
    let mut desktop = desktop(0);
    send(&mut desktop, Event::Wheel { down: true });
    assert_eq!(desktop.layout().current_workspace(), WorkspaceId(0));
    send(&mut desktop, Event::Modifiers(LOGO));
    send(&mut desktop, Event::Wheel { down: true });
    assert_eq!(desktop.layout().current_workspace(), WorkspaceId(1));
}

#[test]
fn closing_the_window_or_the_emergency_exit_quits() {
    let mut first = desktop(0);
    assert!(!first.wants_to_quit());
    send(&mut first, Event::Closed);
    assert!(first.wants_to_quit());
    let mut second = desktop(0);
    chord(&mut second, 0x04 | 0x08, key::BACKSPACE);
    assert!(second.wants_to_quit());
}
