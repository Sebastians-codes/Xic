use std::time::Duration;

use layout::{Action, Size, WindowId, WorkspaceId};

use crate::backend::Event;
use crate::desktop::{Desktop, Options};
use crate::input::bindings::key;
use crate::input::touchpad::Gesture;
use crate::server::{About, ClientId, Order, WindowRef, Wish};
use crate::shell::XdgId;

const ALT: u32 = 0x08;

fn desktop(demo: u32) -> Desktop {
    let mut desktop = Desktop::new(Options {
        demo,
        alt_is_mod: false,
    });
    let size = Size { w: 1000, h: 600 };
    desktop.handle(Event::Resized(size), Duration::ZERO);
    desktop
}

fn hold(desktop: &mut Desktop, mask: u32) {
    desktop.handle(Event::Modifiers(mask), Duration::ZERO);
    let state = Event::ModifierState {
        depressed: mask,
        latched: 0,
        locked: 0,
        group: 0,
    };
    desktop.handle(state, Duration::ZERO);
}

fn tap(desktop: &mut Desktop, code: u32) {
    for pressed in [true, false] {
        desktop.handle(Event::Key { code, pressed }, Duration::ZERO);
    }
}

/// Alt held over these keys.
fn alt(desktop: &mut Desktop, codes: &[u32]) {
    hold(desktop, ALT);
    for &code in codes {
        tap(desktop, code);
    }
    hold(desktop, 0);
}

fn focus(desktop: &Desktop) -> Option<WindowId> {
    desktop.layout().focus()
}

/// A client's window of this app.
fn map(desktop: &mut Desktop, n: u32, app: u64) -> WindowId {
    let window = WindowRef {
        client: ClientId::made(n),
        xdg: XdgId::made(n),
    };
    let about = About {
        app,
        ..About::default()
    };
    let wish = Wish::Mapped {
        window,
        fullscreen: false,
        settle: false,
        about,
    };
    desktop.wish(wish, Duration::ZERO);
    focus(desktop).unwrap()
}

#[test]
fn alt_tab_goes_to_another_workspace_s_window() {
    let mut desktop = desktop(1);
    let first = focus(&desktop);
    desktop.apply(Action::FocusWorkspace(WorkspaceId(2)));
    assert_eq!(focus(&desktop), None);
    alt(&mut desktop, &[key::TAB]);
    assert_eq!(focus(&desktop), first);
    assert_eq!(desktop.layout().current_workspace(), WorkspaceId(0));
}

#[test]
fn nothing_moves_before_alt_is_let_go() {
    let mut desktop = desktop(3);
    let before = focus(&desktop);
    hold(&mut desktop, ALT);
    tap(&mut desktop, key::TAB);
    assert_eq!(focus(&desktop), before);
    hold(&mut desktop, 0);
    assert_ne!(focus(&desktop), before);
}

#[test]
fn alt_grave_goes_through_the_focused_app_s_windows_only() {
    let mut desktop = desktop(0);
    let first = map(&mut desktop, 1, 7);
    map(&mut desktop, 2, 8);
    let third = map(&mut desktop, 3, 7);
    alt(&mut desktop, &[key::GRAVE]);
    assert_eq!(focus(&desktop), Some(first));
    alt(&mut desktop, &[key::GRAVE]);
    assert_eq!(focus(&desktop), Some(third));
}

#[test]
fn a_float_chosen_comes_to_the_top() {
    let mut desktop = desktop(3);
    desktop.apply(Action::ToggleFloating);
    let low = focus(&desktop).unwrap();
    desktop.apply(Action::ToggleFloatingFocus);
    desktop.apply(Action::ToggleFloating);
    let high = focus(&desktop).unwrap();
    alt(&mut desktop, &[key::TAB]);
    assert_eq!(focus(&desktop), Some(low));
    let ws = desktop.layout().current_workspace();
    let floats = desktop.layout().workspace(ws).unwrap().floating();
    assert_eq!(floats, [high, low]);
}

#[test]
fn alt_q_closes_the_chosen_window_and_the_choice_passes_on() {
    let mut desktop = desktop(3);
    let last = focus(&desktop);
    hold(&mut desktop, ALT);
    tap(&mut desktop, key::TAB);
    let chosen = desktop.switcher.chosen().unwrap();
    tap(&mut desktop, key::Q);
    assert!(desktop.layout().placement(chosen).is_none());
    assert_ne!(desktop.switcher.chosen(), Some(chosen));
    tap(&mut desktop, key::ESC);
    hold(&mut desktop, 0);
    assert_eq!(focus(&desktop), last);
}

#[test]
fn a_held_tab_steps_on() {
    let mut desktop = desktop(3);
    let repeat = Event::RepeatInfo {
        rate: 10,
        delay: Duration::from_millis(100),
    };
    desktop.handle(repeat, Duration::ZERO);
    hold(&mut desktop, ALT);
    let code = key::TAB;
    let pressed = Event::Key {
        code,
        pressed: true,
    };
    desktop.handle(pressed, Duration::ZERO);
    let first = desktop.switcher.chosen();
    desktop.set_time(desktop.deadline().unwrap());
    desktop.timeout();
    assert_ne!(desktop.switcher.chosen(), first);
}

#[test]
fn a_locked_screen_takes_no_alt_tab() {
    let mut desktop = desktop(2);
    let before = focus(&desktop);
    desktop.set_locked(true);
    alt(&mut desktop, &[key::TAB]);
    assert_eq!(focus(&desktop), before);
    assert!(!desktop.switcher.active());
}

#[test]
fn locking_while_choosing_gives_the_keyboard_back_and_goes_nowhere() {
    let mut desktop = desktop(0);
    map(&mut desktop, 1, 0);
    let second = map(&mut desktop, 2, 0);
    hold(&mut desktop, ALT);
    tap(&mut desktop, key::TAB);
    let mut orders = Vec::new();
    desktop.take_orders(&mut orders);
    orders.clear();
    desktop.set_locked(true);
    desktop.take_orders(&mut orders);
    let back = |o: &Order| matches!(o, Order::Focus(Some(w)) if w.client == ClientId::made(2));
    assert!(orders.iter().any(back), "{orders:?}");
    assert_eq!(focus(&desktop), Some(second));
}

fn pointer(desktop: &mut Desktop, x: i32) {
    desktop.handle(Event::Pointer { x, y: 300 }, Duration::ZERO);
}

#[test]
fn a_pointer_moved_while_choosing_takes_no_focus_then_or_by_resting() {
    let mut desktop = desktop(2);
    pointer(&mut desktop, 800);
    pointer(&mut desktop, 200);
    let left = focus(&desktop);
    hold(&mut desktop, ALT);
    tap(&mut desktop, key::TAB);
    pointer(&mut desktop, 800);
    assert_eq!(focus(&desktop), left);
    tap(&mut desktop, key::ESC);
    hold(&mut desktop, 0);
    pointer(&mut desktop, 801);
    assert_eq!(focus(&desktop), left);
}

#[test]
fn a_keyboard_lost_while_choosing_goes_nowhere_and_is_given_back() {
    let mut desktop = desktop(0);
    map(&mut desktop, 1, 0);
    let second = map(&mut desktop, 2, 0);
    hold(&mut desktop, ALT);
    tap(&mut desktop, key::TAB);
    let mut orders = Vec::new();
    desktop.take_orders(&mut orders);
    orders.clear();
    desktop.handle(Event::FocusLost, Duration::ZERO);
    desktop.take_orders(&mut orders);
    let back = |o: &Order| matches!(o, Order::Focus(Some(w)) if w.client == ClientId::made(2));
    assert!(orders.iter().any(back), "{orders:?}");
    assert!(!desktop.switcher.active());
    assert_eq!(focus(&desktop), Some(second));
}

#[test]
fn an_app_named_while_its_window_settles_is_known_when_it_arrives() {
    let mut desktop = desktop(0);
    let first = map(&mut desktop, 1, 7);
    let window = WindowRef {
        client: ClientId::made(2),
        xdg: XdgId::made(2),
    };
    let mapped = Wish::Mapped {
        window,
        fullscreen: false,
        settle: true,
        about: About::default(),
    };
    desktop.wish(mapped, Duration::ZERO);
    desktop.wish(Wish::App { window, app: 7 }, Duration::ZERO);
    desktop.set_time(Duration::from_secs(5));
    desktop.timeout();
    assert_ne!(focus(&desktop), Some(first));
    alt(&mut desktop, &[key::GRAVE]);
    assert_eq!(focus(&desktop), Some(first));
}

/// As after the wheel: going elsewhere with the fingers while choosing is
/// where one then is, not the window the switcher had marked.
#[test]
fn a_swipe_to_another_workspace_while_choosing_stays_there() {
    let mut desktop = desktop(2);
    hold(&mut desktop, ALT);
    tap(&mut desktop, key::TAB);
    let toward = [0.0, -200.0];
    let velocity = [0.0; 2];
    for gesture in [
        Gesture::SwipeBegin { fingers: 3, toward },
        Gesture::SwipeUpdate(toward),
        Gesture::SwipeEnd {
            velocity,
            cancelled: false,
        },
    ] {
        desktop.handle(Event::Gesture(gesture), Duration::ZERO);
    }
    let there = desktop.layout().current_workspace();
    assert_ne!(there, WorkspaceId(0), "the swipe moved");
    hold(&mut desktop, 0);
    assert_eq!(desktop.layout().current_workspace(), there);
}
