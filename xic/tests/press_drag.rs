//! `xic_press_drag_v1`: a second client, standing for a program run inside the
//! first one's window, drags with the button held there.

mod client;

use client::{Scenario, Seen};
use wire::proto::{wl_data_source, xic_press_drag_v1};
use xic::backend::Event;
use xic::event_loop::Input;

const LEFT_BUTTON: u32 = 0x110;
/// Over the window.
const ON: (i32, i32) = (5, 5);
/// Over the background.
const OFF: (i32, i32) = (2000, 900);

fn pointer(s: Scenario, (x, y): (i32, i32)) -> Scenario {
    s.input(Input::Backend(Event::Pointer { x, y }))
}

fn button(s: Scenario, pressed: bool) -> Scenario {
    let code = LEFT_BUTTON;
    s.input(Input::Backend(Event::Button { code, pressed }))
}

struct Helper {
    drags: u32,
    source: u32,
}

/// A window with a pointer and a data device, and a program beside it that has
/// a source and no window. The two are one process here, so xic is told it is
/// another.
fn desktop() -> (Scenario, Helper) {
    let size = layout::Size { w: 2560, h: 1600 };
    let screen = Input::Backend(Event::Resized(size));
    let mut s = Scenario::new().input(screen).client("terminal");
    s.server.be_process(1);
    s.make(|server, c| {
        let shell = c.shell();
        c.roundtrip(server);
        c.clipboard(shell);
        c.pointer(shell);
        c.open_window(server, shell);
    });
    let mut s = s.client("helper");
    let helper = s.make(|server, c| {
        let (name, version) = c.global("wl_data_device_manager").unwrap();
        let manager = c.bind(name, "wl_data_device_manager", version);
        let source = c.drag_source(manager, "text/uri-list");
        let (name, version) = c.global("xic_press_drag_v1").unwrap();
        let drags = c.bind(name, "xic_press_drag_v1", version);
        c.roundtrip(server);
        Helper { drags, source }
    });
    (s, helper)
}

/// Presses on the window.
fn pressed() -> (Scenario, Helper) {
    let (s, helper) = desktop();
    (button(pointer(s.client("terminal"), ON), true), helper)
}

fn ask(s: Scenario, h: &Helper) -> Scenario {
    let (drags, source) = (h.drags, h.source);
    s.client("helper")
        .run(|c| c.send(|out| xic_press_drag_v1::req::start_drag(out, drags, source, None)))
}

fn answered(mut s: Scenario) -> Vec<bool> {
    let mut all = Vec::new();
    s.make(|_, c| {
        all = c
            .seen
            .iter()
            .filter_map(|e| match e {
                Seen::PressDragAnswered(started) => Some(*started),
                _ => None,
            })
            .collect();
    });
    all
}

fn dragging(s: &Scenario) -> bool {
    s.server.server().dragging()
}

#[test]
fn accepts_a_drag_with_the_press_held_on_the_window_the_asker_runs_inside() {
    let (s, helper) = pressed();
    let mut s = pointer(s, OFF).client("terminal");
    s.make(|_, c| c.seen.clear());
    let s = ask(s, &helper);
    assert!(dragging(&s));
    let s = s.client("terminal").run(|_| {}).check(|c| {
        let up = |e: &Seen| matches!(e, Seen::Button { pressed: false, .. });
        let up = c.seen.iter().position(up);
        let left = |e: &Seen| matches!(e, Seen::Unpointed(_));
        let left = c.seen.iter().position(left);
        assert!(up.is_some() && up < left, "{:?}", c.seen);
    });
    // Back over the window it is offered the drag, and takes the drop there.
    let s = pointer(s, ON).check(|c| {
        let entered = |e: &Seen| matches!(e, Seen::DragEnter { .. });
        assert!(c.seen.iter().any(entered), "{:?}", c.seen);
    });
    let s = button(s, false).client("helper");
    assert!(!dragging(&s));
    assert_eq!(answered(s), [true]);
}

#[test]
fn rejects_a_window_that_connected_from_xic_itself() {
    let (mut s, helper) = desktop();
    s.server.be_process(std::process::id());
    let s = button(pointer(s.client("terminal"), ON), true);
    let s = ask(s, &helper);
    assert!(!dragging(&s));
    assert_eq!(answered(s), [false]);
}

#[test]
fn rejects_a_button_already_let_go() {
    let (s, helper) = pressed();
    let s = ask(button(s, false), &helper);
    assert!(!dragging(&s));
    assert_eq!(answered(s), [false]);
}

#[test]
fn rejects_a_button_pressed_elsewhere_and_held_over_the_window() {
    let (s, helper) = pressed();
    let s = pointer(button(s, false), OFF);
    let s = pointer(button(s, true), ON);
    let s = ask(s, &helper);
    assert!(!dragging(&s));
    assert_eq!(answered(s), [false]);
}

#[test]
fn rejects_a_second_request_while_the_first_waits_and_while_it_drags() {
    let (s, helper) = pressed();
    let (drags, source) = (helper.drags, helper.source);
    let s = s.client("helper").run(|c| {
        for _ in 0..2 {
            c.send(|out| xic_press_drag_v1::req::start_drag(out, drags, source, None));
        }
    });
    let s = ask(s, &helper);
    assert!(dragging(&s));
    // The one refused at once is heard first.
    assert_eq!(answered(s), [false, true, false]);
}

#[test]
fn rejects_a_source_destroyed_before_the_answer_and_leaves_the_window_its_press() {
    let (s, helper) = pressed();
    let mut s = s.client("terminal");
    s.make(|_, c| c.seen.clear());
    let (drags, source) = (helper.drags, helper.source);
    let s = s.client("helper").run(|c| {
        c.send(|out| xic_press_drag_v1::req::start_drag(out, drags, source, None));
        c.send(|out| wl_data_source::req::destroy(out, source));
    });
    assert!(!dragging(&s));
    let s = s.client("terminal").run(|_| {}).check(|c| {
        let told = |e: &Seen| matches!(e, Seen::Button { .. } | Seen::Unpointed(_));
        assert!(!c.seen.iter().any(told), "{:?}", c.seen);
    });
    assert_eq!(answered(s.client("helper")), [false]);
}

#[test]
fn rejects_what_is_not_a_data_source_as_the_clients_error() {
    let (s, helper) = pressed();
    let drags = helper.drags;
    let mut s = s
        .client("helper")
        .run(|c| c.send(|out| xic_press_drag_v1::req::start_drag(out, drags, drags, None)));
    s.make(|_, c| assert!(c.error().is_some(), "{:?}", c.seen));
    assert!(!dragging(&s));
}
