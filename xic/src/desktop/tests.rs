use layout::{Size, WorkspaceId};

use super::*;
use crate::input::bindings::key;
use crate::render::scene::Scene;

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
    desktop.compose(&mut scene, |_, _, _, _| {});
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
    desktop.compose(&mut scene, |_, _, _, _| {});
    desktop.handle(Event::Modifiers(LOGO), start);
    for _ in 0..4 {
        let press = Event::Key {
            code: key::H,
            pressed: true,
        };
        desktop.handle(press, start);
    }
    assert!(desktop.animating());
    desktop.compose(&mut scene, |_, _, _, _| {});
    let mut moved = 0;
    for ms in (16..2000).step_by(16) {
        if !desktop.animating() {
            break;
        }
        desktop.handle(Event::Frame, start + Duration::from_millis(ms));
        assert!(desktop.dirty());
        let mut next = Scene::default();
        desktop.compose(&mut next, |_, _, _, _| {});
        moved += usize::from(next != scene);
        scene = next;
    }
    assert!(!desktop.animating() && moved > 3, "{moved}");
    // A frame after that changes nothing.
    desktop.handle(Event::Frame, start + Duration::from_secs(3));
    assert!(!desktop.dirty());
}

fn at(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

/// A desktop at rest, its keys repeating 25 times a second after 600 ms.
fn repeating(demo: u32) -> Desktop {
    let mut desktop = desktop(demo);
    desktop.handle(Event::Frame, at(1000));
    let info = Event::RepeatInfo {
        rate: 25,
        delay: at(600),
    };
    desktop.handle(info, at(1000));
    desktop.handle(Event::Modifiers(LOGO), at(1000));
    desktop
}

fn down(desktop: &mut Desktop, code: u32, ms: u64) {
    desktop.handle(
        Event::Key {
            code,
            pressed: true,
        },
        at(ms),
    );
}

/// The loop's part: the time arrives and what is due is done.
fn reach(desktop: &mut Desktop, ms: u64) {
    desktop.set_time(at(ms));
    desktop.timeout();
}

/// Which column of the current workspace has focus.
fn focused(desktop: &Desktop) -> usize {
    let layout = desktop.layout();
    let ws = layout.workspace(layout.current_workspace()).unwrap();
    let focus = layout.focus().unwrap();
    let holds = |c: &layout::Column| c.windows().contains(&focus);
    ws.columns().iter().position(holds).unwrap()
}

#[test]
fn a_held_focus_key_repeats_until_it_is_released() {
    let mut desktop = repeating(6);
    assert_eq!(desktop.deadline(), None);
    down(&mut desktop, key::H, 1000);
    assert_eq!((focused(&desktop), desktop.deadline()), (4, Some(at(1600))));
    reach(&mut desktop, 1599);
    assert_eq!(focused(&desktop), 4);
    reach(&mut desktop, 1600);
    reach(&mut desktop, 1640);
    assert_eq!(focused(&desktop), 2);
    let release = Event::Key {
        code: key::H,
        pressed: false,
    };
    desktop.handle(release, at(1650));
    assert_eq!(desktop.deadline(), None);
    reach(&mut desktop, 5000);
    assert_eq!(focused(&desktop), 2);
}

#[test]
fn j_and_k_go_through_workspaces_at_every_press_and_while_held() {
    let mut desktop = repeating(1);
    let current = |d: &Desktop| d.layout().current_workspace();
    // Closer together than the wheel's steps may be.
    down(&mut desktop, key::J, 1000);
    down(&mut desktop, key::J, 1010);
    assert_eq!(current(&desktop), WorkspaceId(2));
    reach(&mut desktop, 1610);
    reach(&mut desktop, 1650);
    assert_eq!(current(&desktop), WorkspaceId(4), "held");
    down(&mut desktop, key::K, 1660);
    assert_eq!(current(&desktop), WorkspaceId(3));
}

#[test]
fn a_window_taken_on_with_shift_comes_back_at_the_opposite_key() {
    let mut desktop = repeating(2);
    let window = desktop.layout().focus();
    let place = |d: &Desktop| (d.layout().current_workspace(), d.layout().focus());
    desktop.handle(Event::Modifiers(LOGO | 1), at(1000));
    down(&mut desktop, key::J, 1000);
    assert_eq!(place(&desktop), (WorkspaceId(1), window));
    down(&mut desktop, key::K, 1010);
    assert_eq!(place(&desktop), (WorkspaceId(0), window));
    assert_eq!(focused(&desktop), 1, "where it was");
}

#[test]
fn losing_the_keyboard_releases_the_key_and_the_modifiers() {
    let mut desktop = repeating(3);
    down(&mut desktop, key::H, 1000);
    desktop.handle(Event::FocusLost, at(1100));
    assert_eq!(desktop.deadline(), None);
    // No modifier sticks: the bare key does nothing now.
    down(&mut desktop, key::H, 1200);
    assert_eq!((focused(&desktop), desktop.deadline()), (1, None));
}

#[test]
fn letting_go_of_mod_ends_the_repeat() {
    let mut desktop = repeating(3);
    down(&mut desktop, key::H, 1000);
    desktop.handle(Event::Modifiers(0), at(1100));
    reach(&mut desktop, 1600);
    assert_eq!((focused(&desktop), desktop.deadline()), (1, None));
}

#[test]
fn another_key_takes_the_repeat_over_and_unrepeatable_ones_end_it() {
    let mut desktop = repeating(3);
    down(&mut desktop, key::H, 1000);
    down(&mut desktop, key::L, 1100);
    assert_eq!(desktop.deadline(), Some(at(1700)));
    down(&mut desktop, key::ENTER, 1200);
    assert_eq!(desktop.deadline(), None);
}

/// A point inside the window in the given column.
fn over(desktop: &Desktop, column: usize) -> Event {
    let layout = desktop.layout();
    let ws = layout.workspace(layout.current_workspace()).unwrap();
    let window = ws.columns()[column].windows()[0];
    let rect = layout.placement(window).unwrap().rect;
    Event::Pointer {
        x: rect.loc.x.max(0) + 1,
        y: rect.loc.y + 1,
    }
}

fn rects(desktop: &mut Desktop) -> Vec<layout::Rect> {
    let mut scene = Scene::default();
    desktop.compose(&mut scene, |_, _, _, _| {});
    let fills = scene.elements.iter();
    let fills = fills.filter(|e| e.content == crate::render::scene::Content::Fill);
    fills.map(|e| e.rect).collect()
}

#[test]
fn the_pointer_focuses_the_window_it_moves_into() {
    let mut desktop = repeating(2);
    assert_eq!(focused(&desktop), 1);
    let event = over(&desktop, 0);
    send(&mut desktop, event);
    assert_eq!(focused(&desktop), 0);
}

#[test]
fn the_pointer_never_scrolls_even_onto_a_window_partly_out_of_view() {
    let mut desktop = repeating(3);
    // Two thirds wide, so the one left of it only partly shows.
    down(&mut desktop, key::R, 1000);
    desktop.handle(Event::Frame, at(5000));
    let before = rects(&mut desktop);
    let event = over(&desktop, 1);
    desktop.handle(event, at(5000));
    assert_eq!(focused(&desktop), 1);
    assert!(!desktop.animating());
    assert_eq!(rects(&mut desktop), before);
    assert!(before.iter().any(|r| r.loc.x < 0), "{before:?}");
}

#[test]
fn the_pointer_on_a_fullscreen_window_partly_in_view_scrolls_to_it_and_keeps_it_focused() {
    let rect = pointed_into_view(Action::ToggleFullscreen);
    assert_eq!(rect, layout::Rect::new(0, 0, 1000, 600));
}

#[test]
fn the_pointer_on_a_window_of_full_width_partly_in_view_scrolls_to_it_and_keeps_it_focused() {
    let rect = pointed_into_view(Action::TogglePinFull);
    assert_eq!(rect, layout::Rect::new(4, 4, 992, 592));
}

/// Moves the pointer onto a window that `full` made as wide as the monitor
/// and that sticks out of it, then back: where that window ends up.
fn pointed_into_view(full: Action) -> layout::Rect {
    let mut desktop = repeating(2);
    desktop.apply(full);
    desktop.apply(Action::FocusColumn(layout::Horizontal::Left));
    desktop.handle(Event::Frame, at(5000));
    assert_eq!(focused(&desktop), 0);
    let edge = |x| Event::Pointer { x, y: 300 };
    desktop.handle(edge(990), at(5000));
    assert_eq!(focused(&desktop), 1);
    assert!(desktop.animating());
    // Back over the window still sliding out: it is only passing.
    desktop.handle(edge(10), at(5010));
    assert_eq!(focused(&desktop), 1);
    desktop.handle(Event::Frame, at(9000));
    assert!(!desktop.animating());
    let full = desktop.layout().focus().unwrap();
    desktop.layout().placement(full).unwrap().rect
}

#[test]
fn a_pointer_over_nothing_or_resting_leaves_focus_alone() {
    let mut desktop = repeating(2);
    send(&mut desktop, Event::Pointer { x: 0, y: 0 });
    assert_eq!(focused(&desktop), 1);
    let first = over(&desktop, 0);
    send(&mut desktop, first);
    // The focus moves on by no key, so the pointer stays where it is; moving
    // within the same window changes nothing.
    desktop.apply(Action::FocusColumn(layout::Horizontal::Right));
    send(&mut desktop, first);
    assert_eq!(focused(&desktop), 1);
    // Leaving and coming back is entering it again.
    send(&mut desktop, Event::PointerLeft);
    send(&mut desktop, first);
    assert_eq!(focused(&desktop), 0);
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

#[test]
fn mod_space_and_ctrl_alt_f2_ask_the_session_and_reach_no_client() {
    let mut desktop = desktop(1);
    chord(&mut desktop, LOGO, key::SPACE);
    chord(&mut desktop, 0x0c, key::F2);
    let mut asks = Vec::new();
    desktop.take_session_asks(&mut asks);
    use crate::input::bindings::Session;
    assert_eq!(asks, [Session::NextLayout, Session::SwitchVt(2)]);
    let mut orders = Vec::new();
    desktop.take_orders(&mut orders);
    assert!(
        !orders
            .iter()
            .any(|o| matches!(o, Order::Key { pressed: true, .. })),
        "{orders:?}"
    );
}
