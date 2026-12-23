//! Floating windows: LAYOUT-TESTS.md, floating.

use super::*;

/// A's work area: 2560x1568 below the bar.
const WORK: Rect = Rect::new(0, BAR, 2560, 1568);

fn size(w: i32, h: i32) -> Size {
    Size { w, h }
}

fn floating(desk: &Desk, window: WindowId) -> bool {
    desk.layout.placement(window).expect("placed").floating
}

fn floats(desk: &Desk, n: usize) -> Vec<WindowId> {
    desk.layout.workspace(ws(n)).unwrap().floating().to_vec()
}

fn open_floating(desk: &mut Desk, parent: Option<WindowId>, size: Size) -> WindowId {
    let effects = desk.act(Action::OpenFloating { parent, size });
    let opened = effects.iter().find_map(|e| match e {
        Effect::Opened(w) => Some(*w),
        _ => None,
    });
    opened.expect("OpenFloating reports the new window")
}

fn configures(effects: &[Effect], window: WindowId) -> Vec<Size> {
    let of = |e: &Effect| match e {
        Effect::Configure {
            window: w, size, ..
        } if *w == window => Some(*size),
        _ => None,
    };
    effects.iter().filter_map(of).collect()
}

#[test]
fn floating_toggle_centres_and_is_configured_once() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    let effects = desk.act(Action::ToggleFloating).to_vec();
    let rect = desk.rect(b);
    // Half the screen wide as it was, 70% as high.
    assert_eq!(rect.size, size(HALF, 1097));
    assert_eq!(rect.loc.x, (2560 - HALF) / 2);
    assert_eq!(rect.loc.y, BAR + (1568 - 1097) / 2);
    assert_eq!(configures(&effects, b), [rect.size]);
    assert!(floating(&desk, b) && !floating(&desk, a));
    assert_eq!(desk.focus(), Some(b));
    // The one left is alone in the strip.
    assert_eq!(desk.width(a), WHOLE);
}

#[test]
fn floating_goes_back_next_to_where_it_came_from() {
    let mut desk = Desk::new();
    let [a, b, c] = desk.open_n();
    desk.left();
    desk.act(Action::GrowWidth);
    let wide = desk.width(b);
    desk.act(Action::ToggleFloating);
    assert_eq!(desk.strip(1), [[a], [c]]);
    desk.act(Action::ToggleFloating);
    assert_eq!(desk.strip(1), [[a], [b], [c]]);
    assert_eq!((desk.focus(), desk.width(b)), (Some(b), wide));
    assert!(floats(&desk, 1).is_empty());
}

#[test]
fn floating_goes_back_into_its_stack() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    assert_eq!(desk.strip(1), [[a, b]]);
    desk.act(Action::FocusWindow(Vertical::Up));
    desk.act(Action::ToggleFloating);
    desk.act(Action::ToggleFloating);
    assert_eq!(desk.strip(1), [[a, b]]);
    assert_eq!(desk.focus(), Some(a));
}

#[test]
fn floating_remembers_its_place() {
    let mut desk = Desk::new();
    let window = desk.open();
    let rect = Rect::new(100, 200, 640, 480);
    desk.act(Action::PlaceFloating { window, rect });
    assert_eq!(desk.rect(window), rect);
    desk.act(Action::ToggleFloating);
    assert!(!floating(&desk, window));
    desk.act(Action::ToggleFloating);
    assert_eq!(desk.rect(window), rect);
}

#[test]
fn floating_is_kept_in_reach_and_within_limits() {
    let mut desk = Desk::new();
    let window = desk.open();
    let (min, max) = (size(300, 200), size(900, 700));
    desk.act(Action::SetLimits { window, min, max });
    let rect = Rect::new(-5000, -100, 4000, 10);
    desk.act(Action::PlaceFloating { window, rect });
    assert_eq!(desk.rect(window), Rect::new(64 - 900, BAR, 900, 200));
    let rect = Rect::new(2500, 4000, 600, 400);
    desk.act(Action::PlaceFloating { window, rect });
    // Its middle is over no monitor, so it stays on this one.
    assert_eq!(desk.rect(window), Rect::new(2560 - 64, 1600 - 64, 600, 400));
}

#[test]
fn floating_dropped_on_another_monitor_goes_there() {
    let mut desk = Desk::new();
    let window = desk.open();
    let rect = Rect::new(3000, 100, 640, 480);
    desk.act(Action::PlaceFloating { window, rect });
    assert_eq!(floats(&desk, 6), [window]);
    assert_eq!(desk.rect(window), rect);
    assert_eq!(desk.focus(), Some(window));
    assert_eq!(desk.layout.current_workspace(), ws(6));
}

#[test]
fn floating_dialog_is_centred_on_its_parent() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    let over = desk.rect(b);
    let dialog = open_floating(&mut desk, Some(b), size(400, 300));
    let rect = desk.rect(dialog);
    assert_eq!(rect.size, size(400, 300));
    assert_eq!(rect.loc.x, over.loc.x + (over.size.w - 400) / 2);
    assert_eq!(rect.loc.y, over.loc.y + (over.size.h - 300) / 2);
    assert_eq!(desk.focus(), Some(dialog));
    // It takes no place in the strip.
    assert_eq!(desk.width(b), HALF);
    desk.act(Action::CloseWindow(dialog));
    assert_eq!(desk.focus(), Some(b));
}

#[test]
fn floating_dialog_closed_returns_to_its_parent_not_the_last_column() {
    let mut desk = Desk::new();
    let [a, _] = desk.open_n();
    desk.left();
    let dialog = open_floating(&mut desk, Some(a), size(400, 300));
    desk.right();
    desk.act(Action::ToggleFloatingFocus);
    desk.act(Action::Activate(dialog));
    desk.act(Action::CloseWindow(dialog));
    assert_eq!(desk.focus(), Some(a));
}

#[test]
fn floating_dialog_of_a_hidden_parent_opens_there() {
    let mut desk = Desk::new();
    let a = desk.open();
    desk.go(2);
    let b = desk.open();
    let dialog = open_floating(&mut desk, Some(a), size(400, 300));
    assert_eq!(floats(&desk, 1), [dialog]);
    assert_eq!(desk.focus(), Some(b));
}

#[test]
fn floating_only_windows_keep_the_focus() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::ToggleFloating);
    desk.act(Action::ToggleFloatingFocus);
    assert_eq!(desk.focus(), Some(a));
    desk.act(Action::ToggleFloating);
    assert!(desk.strip(1).is_empty());
    assert_eq!(desk.focus(), Some(a));
    // Nothing to go to.
    desk.act(Action::ToggleFloatingFocus);
    assert_eq!(desk.focus(), Some(a));
    desk.act(Action::CloseWindow(a));
    assert_eq!(desk.focus(), Some(b));
    desk.act(Action::CloseWindow(b));
    assert_eq!(desk.focus(), None);
}

#[test]
fn floating_focus_goes_by_direction_and_raises() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    let left = Rect::new(100, 300, 600, 400);
    let right = Rect::new(1500, 300, 600, 400);
    desk.act(Action::PlaceFloating {
        window: a,
        rect: left,
    });
    desk.act(Action::PlaceFloating {
        window: b,
        rect: right,
    });
    desk.act(Action::Activate(a));
    assert_eq!(floats(&desk, 1), [b, a]);
    desk.right();
    assert_eq!((desk.focus(), floats(&desk, 1)), (Some(b), vec![a, b]));
    desk.left();
    assert_eq!(desk.focus(), Some(a));
    desk.act(Action::Raise(b));
    assert_eq!((desk.focus(), floats(&desk, 1)), (Some(a), vec![a, b]));
}

#[test]
fn floating_pointer_focus_raises_without_scrolling() {
    let mut desk = Desk::new();
    let [a, b, c, d] = desk.open_n();
    let rect = Rect::new(100, 300, 600, 400);
    desk.act(Action::PlaceFloating { window: a, rect });
    let view = desk.view(1);
    desk.act(Action::PointerFocus(a));
    assert_eq!((desk.focus(), desk.view(1)), (Some(a), view));
    desk.act(Action::PointerFocus(d));
    assert_eq!(desk.focus(), Some(d));
    assert_eq!(desk.strip(1), [[b], [c], [d]]);
}

#[test]
fn floating_moves_by_keys_and_crosses_at_the_edge() {
    let mut desk = Desk::new();
    let window = desk.open();
    let rect = Rect::new(2560 - 620, 300, 600, 400);
    desk.act(Action::PlaceFloating { window, rect });
    let step = Action::MoveColumn {
        to: Horizontal::Right,
        cross: true,
    };
    desk.act(step.clone());
    assert_eq!(desk.rect(window).loc.x, 2560 - 600);
    desk.act(step);
    assert_eq!(floats(&desk, 6), [window]);
    assert_eq!(desk.rect(window), Rect::new(2560, 300, 600, 400));
    assert_eq!(desk.focus(), Some(window));
}

#[test]
fn floating_width_keys_resize_around_the_middle() {
    let mut desk = Desk::new();
    let window = desk.open();
    let rect = Rect::new(1000, 300, 600, 400);
    desk.act(Action::PlaceFloating { window, rect });
    desk.act(Action::GrowWidth);
    let wide = desk.rect(window);
    assert!(wide.size.w > 600 && wide.size.h == 400);
    assert!((wide.loc.x + wide.size.w / 2 - 1300).abs() <= 1);
    desk.act(Action::TogglePinFull);
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    assert_eq!(desk.rect(window), wide);
}

#[test]
fn floating_moves_with_its_workspace_and_monitor() {
    let mut desk = Desk::new();
    let window = desk.open();
    let rect = Rect::new(2000, 1300, 500, 250);
    desk.act(Action::PlaceFloating { window, rect });
    desk.act(Action::MoveColumnToWorkspace(ws(6)));
    assert_eq!(floats(&desk, 6), [window]);
    // B is 1920 x 1048: the float is brought wholly inside.
    assert_eq!(
        desk.rect(window),
        Rect::new(2560 + 1420, BAR + 798, 500, 250)
    );
    desk.go(6);
    desk.act(Action::DisconnectMonitor(name_b()));
    // And back where it was on a screen of the size it was put on.
    assert_eq!(desk.rect(window), rect);
    desk.act(Action::DisconnectMonitor(name_a()));
    assert_eq!(desk.layout.placement(window), None);
    desk.act(Action::ConnectMonitor(monitor_a()));
    assert_eq!(desk.rect(window), rect);
}

#[test]
fn floating_fullscreen_and_back() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    let rect = Rect::new(100, 200, 640, 480);
    desk.act(Action::PlaceFloating { window: b, rect });
    desk.act(Action::ToggleFullscreen);
    assert_eq!(desk.rect(b), Rect::new(0, 0, 2560, 1600));
    assert!(!floating(&desk, b));
    assert_eq!(desk.strip(1), [[a], [b]]);
    desk.act(Action::ToggleFullscreen);
    assert_eq!((desk.rect(b), desk.focus()), (rect, Some(b)));
    assert!(floating(&desk, b));
}

#[test]
fn floating_beneath_a_fullscreen_window_is_hidden_but_its_dialog_is_not() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::ToggleFloating);
    desk.act(Action::PointerFocus(a));
    assert!(!desk.layout.float_hidden(ws(1), b));
    desk.act(Action::ToggleFullscreen);
    assert!(desk.layout.float_hidden(ws(1), b));
    let dialog = open_floating(&mut desk, Some(a), size(400, 300));
    desk.act(Action::PointerFocus(a));
    assert!(!desk.layout.float_hidden(ws(1), dialog));
    assert!(desk.layout.float_hidden(ws(1), b));
}

#[test]
fn floating_client_resizing_itself_is_not_told_so() {
    let mut desk = Desk::new();
    let window = desk.open();
    let rect = Rect::new(100, 200, 640, 480);
    desk.act(Action::PlaceFloating { window, rect });
    let grown = size(700, 500);
    let effects = desk.act(Action::ClientResized {
        window,
        size: grown,
        answer: false,
    });
    assert!(configures(effects, window).is_empty());
    assert_eq!(desk.rect(window), Rect::new(100, 200, 700, 500));
}

#[test]
fn floating_glides_when_toggled_and_jumps_when_placed() {
    let mut desk = Desk::with(Config {
        animate_windows: true,
        ..config(5)
    });
    let window = desk.open();
    let tiled = desk.layout.drawn(window).unwrap();
    desk.act_moving(Action::ToggleFloating);
    let drawn = desk.layout.drawn(window).unwrap();
    assert_eq!(drawn.loc, tiled.loc);
    assert!(desk.layout.animating());
    let rect = Rect::new(100, 200, 640, 480);
    desk.act_moving(Action::PlaceFloating { window, rect });
    assert_eq!(desk.layout.drawn(window), Some(rect));
    assert!(!desk.layout.animating());
}

#[test]
fn floating_stale_handles_do_nothing() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::CloseWindow(b));
    let dump = desk.layout.dump();
    let rect = Rect::new(1, 2, 3, 4);
    for action in [
        Action::SetFloating {
            window: b,
            on: true,
        },
        Action::PlaceFloating { window: b, rect },
        Action::Raise(b),
        Action::ClientResized {
            window: b,
            size: rect.size,
            answer: false,
        },
    ] {
        desk.act(action);
    }
    assert_eq!(desk.layout.dump(), dump);
    let dialog = open_floating(&mut desk, Some(b), size(WORK.size.w * 2, 300));
    assert_eq!(desk.rect(dialog).size.w, WORK.size.w);
    assert!(desk.layout.contains(a));
}

#[test]
fn floating_hidden_by_fullscreen_is_out_of_sight() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::ToggleFloating);
    desk.act(Action::PointerFocus(a));
    let effects = desk.act(Action::ToggleFullscreen).to_vec();
    let hidden = Effect::Visibility {
        window: b,
        visible: false,
    };
    assert!(effects.contains(&hidden));
    assert!(!desk.layout.placement(b).unwrap().on_screen);
}

#[test]
fn floating_is_not_returned_to_after_its_fullscreen_ended_by_a_width() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    desk.act(Action::ToggleFloating);
    desk.act(Action::ToggleFullscreen);
    desk.act(Action::CyclePresetWidth);
    desk.act(Action::ToggleFullscreen);
    desk.act(Action::ToggleFullscreen);
    assert!(!floating(&desk, b));
}

#[test]
fn floating_on_one_spot_are_all_reached_by_keys() {
    let mut desk = Desk::new();
    let [a] = desk.open_n();
    // Dialogs of one parent: one centre, give or take the rounding of odd sizes.
    let pile = [size(600, 400), size(501, 301), size(400, 200)]
        .map(|s| open_floating(&mut desk, Some(a), s));
    desk.act(Action::Activate(pile[0]));
    for next in [pile[1], pile[2]] {
        desk.right();
        assert_eq!(desk.focus(), Some(next));
        assert_eq!(floats(&desk, 1).last(), Some(&next), "raised");
    }
    for next in [pile[1], pile[0]] {
        desk.left();
        assert_eq!(desk.focus(), Some(next));
    }
    desk.act(Action::FocusWindow(Vertical::Down));
    assert_eq!(desk.focus(), Some(pile[1]));
    desk.act(Action::FocusWindow(Vertical::Up));
    assert_eq!(desk.focus(), Some(pile[0]));
}

#[test]
fn floating_on_one_spot_are_entered_at_their_near_end() {
    let mut desk = Desk::new();
    let [a, b, c] = desk.open_n();
    let rect = Rect::new(1500, 300, 600, 400);
    for window in [a, b] {
        desk.act(Action::PlaceFloating { window, rect });
    }
    desk.act(Action::PlaceFloating {
        window: c,
        rect: Rect::new(100, 300, 600, 400),
    });
    // Whatever was raised last.
    desk.act(Action::Activate(a));
    desk.act(Action::Activate(c));
    desk.right();
    assert_eq!(desk.focus(), Some(a));
    desk.right();
    assert_eq!(desk.focus(), Some(b));
    desk.left();
    desk.left();
    assert_eq!(desk.focus(), Some(c));
}
