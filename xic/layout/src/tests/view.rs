//! Scrolling: following focus, the pointer's exception, the spring, and what
//! gets suspended.

use super::*;

const FRAME: Duration = Duration::from_millis(6);
/// The view that shows the third of four half columns at the right edge.
const ONE_ON: i32 = 1278;

fn visibility(effects: &[Effect], of: WindowId) -> Option<bool> {
    effects.iter().find_map(|e| match e {
        Effect::Visibility { window, visible } if *window == of => Some(*visible),
        _ => None,
    })
}

/// Four half columns, the first focused, the view at the start.
fn four() -> (Desk, [WindowId; 4]) {
    let mut desk = Desk::new();
    let windows = desk.open_n();
    for _ in 0..3 {
        desk.left();
    }
    assert_eq!(desk.view(1), 0);
    (desk, windows)
}

#[test]
fn view_follows_focus_right() {
    let (mut desk, [_, _, c, _]) = four();
    desk.right();
    assert_eq!(desk.view(1), 0, "already visible");
    desk.right();
    assert_eq!((desk.view(1), desk.offset(1)), (ONE_ON, ONE_ON));
    assert_eq!(desk.rect(c).right(), 2556);
}

#[test]
fn view_follows_focus_left() {
    let (mut desk, [_, b, _, _]) = four();
    (0..3).for_each(|_| desk.right());
    desk.left();
    assert_eq!(desk.view(1), 2 * ONE_ON, "already visible");
    desk.left();
    assert_eq!(desk.view(1), ONE_ON);
    assert_eq!(desk.rect(b).loc.x, 4);
}

/// `a`, `b` half and `c` two thirds, focused: `b` sticks out on the left.
fn partly_visible() -> (Desk, [WindowId; 3]) {
    let mut desk = Desk::new();
    let windows = desk.open_n();
    desk.act(Action::CyclePresetWidth);
    assert!(desk.rect(windows[1]).loc.x < 0 && desk.rect(windows[1]).right() > 0);
    (desk, windows)
}

#[test]
fn view_hover_never_scrolls() {
    let (mut desk, [_, b, _]) = partly_visible();
    let view = desk.view(1);
    desk.act_moving(Action::PointerFocus(b));
    assert_eq!(desk.focus(), Some(b));
    assert!(!desk.layout.animating());
    desk.tick(FRAME);
    assert_eq!((desk.view(1), desk.offset(1)), (view, view));
    // Something happening elsewhere doesn't scroll to it either.
    desk.act(Action::MoveWorkspaceToMonitor {
        workspace: ws(2),
        monitor: name_b(),
    });
    assert_eq!(desk.view(1), view);
}

#[test]
fn view_hover_off_screen_ignored() {
    let (mut desk, [a, _, c]) = partly_visible();
    desk.act(Action::PointerFocus(a));
    assert_eq!(desk.focus(), Some(c));
}

#[test]
fn view_hover_crosses_monitor() {
    let mut desk = Desk::new();
    desk.go(6);
    let there = desk.open();
    desk.go(1);
    desk.act(Action::PointerFocus(there));
    assert_eq!(desk.focus(), Some(there));
    assert_eq!(desk.layout.focused_monitor(), Some(&id_b()));
}

#[test]
fn view_keyboard_after_hover_scrolls() {
    let (mut desk, [_, b, _]) = partly_visible();
    desk.act(Action::PointerFocus(b));
    desk.act(Action::GrowWidth);
    assert_eq!(desk.rect(b).loc.x, 4);
}

#[test]
fn view_hover_survives_closing_hidden_neighbour() {
    let (mut desk, [a, b, _]) = partly_visible();
    desk.act(Action::PointerFocus(b));
    let at = desk.rect(b);
    desk.act(Action::CloseWindow(a));
    assert_eq!(desk.focus(), Some(b));
    // The strip got shorter on the left; the window stays put if it can.
    assert!(desk.rect(b).loc.x >= at.loc.x);
}

#[test]
fn view_closing_on_the_left_keeps_focused_window_still() {
    let (mut desk, [a, _, c, _]) = four();
    (0..3).for_each(|_| desk.right());
    desk.left();
    let at = desk.rect(c);
    desk.act_moving(Action::CloseWindow(a));
    assert_eq!(desk.rect(c), at);
    assert!(!desk.layout.animating());
}

#[test]
fn view_no_blank_after_close() {
    let mut desk = Desk::new();
    let [a, b, c] = desk.open_n();
    assert_eq!(desk.view(1), ONE_ON);
    desk.act(Action::CloseWindow(c));
    assert_eq!((desk.view(1), desk.offset(1)), (0, 0));
    assert_eq!(desk.rect(a).loc.x, 4);
    assert_eq!(desk.rect(b).right(), 2556);
}

#[test]
fn view_no_blank_after_width_change() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::CyclePresetWidth);
    assert!(desk.view(1) > 0);
    desk.act(Action::ShrinkWidth);
    desk.act(Action::ShrinkWidth);
    assert_eq!(desk.view(1), 0);
    assert_eq!(desk.rect(a).loc.x, 4);
    assert!(desk.rect(b).right() <= 2556);
}

#[test]
fn view_center_mode_centres_what_it_can() {
    let mut desk = Desk::with(Config {
        view_mode: ViewMode::Center,
        ..config(5)
    });
    let [_, _, c, _] = desk.open_n();
    assert_eq!(desk.view(1), 2 * ONE_ON, "no blank right of the last");
    desk.left();
    assert_eq!(desk.rect(c).loc.x, (2560 - HALF) / 2);
    desk.left();
    desk.left();
    assert_eq!(desk.view(1), 0, "no blank left of the first");
}

/// Focuses the third column and returns the offsets frame by frame until the
/// view rests.
fn frames(desk: &mut Desk, to: Horizontal) -> Vec<i32> {
    desk.act_moving(Action::FocusColumn(to));
    let mut offsets = vec![desk.offset(1)];
    for _ in 0..100 {
        if !desk.layout.animating() {
            return offsets;
        }
        desk.tick(FRAME);
        offsets.push(desk.offset(1));
    }
    panic!("not settled after 100 frames: {offsets:?}");
}

#[test]
fn view_spring_settles() {
    let (mut desk, _) = four();
    desk.right();
    let offsets = frames(&mut desk, Horizontal::Right);
    assert_eq!(offsets.first(), Some(&0), "starts where it was");
    assert_eq!(offsets.last(), Some(&ONE_ON));
    assert!(offsets.len() > 10, "{offsets:?}");
}

#[test]
fn view_spring_no_overshoot() {
    let (mut desk, _) = four();
    desk.right();
    let out = frames(&mut desk, Horizontal::Right);
    assert!(out.windows(2).all(|w| w[0] <= w[1]), "{out:?}");
    assert!(out.iter().all(|&o| o <= ONE_ON));
    desk.left();
    let back = frames(&mut desk, Horizontal::Left);
    assert!(back.windows(2).all(|w| w[0] >= w[1]), "{back:?}");
    assert!(back.iter().all(|&o| o >= 0));
}

#[test]
fn view_spring_retargets_mid_flight() {
    let (mut desk, _) = four();
    desk.right();
    desk.act_moving(Action::FocusColumn(Horizontal::Right));
    desk.tick(FRAME * 5);
    let mid = desk.offset(1);
    assert!(0 < mid && mid < ONE_ON);
    desk.act_moving(Action::FocusColumn(Horizontal::Right));
    assert_eq!(desk.offset(1), mid, "no jump");
    desk.tick(Duration::from_secs(1));
    assert_eq!(desk.offset(1), 2 * ONE_ON);
}

#[test]
fn view_settled_means_no_frames() {
    let (mut desk, _) = four();
    let a = desk.layout.monitor_key(&id_a()).unwrap();
    desk.right();
    desk.act_moving(Action::FocusColumn(Horizontal::Right));
    assert!(desk.effects.contains(&Effect::Animate(a)));
    assert!(desk.tick(FRAME).contains(&Effect::Animate(a)));
    desk.tick(Duration::from_secs(1));
    assert!(!desk.effects.contains(&Effect::Animate(a)));
    assert_eq!(desk.tick(FRAME), []);
}

#[test]
fn view_switching_workspace_is_instant() {
    let (mut desk, _) = four();
    desk.right();
    desk.act_moving(Action::FocusColumn(Horizontal::Right));
    desk.act_moving(Action::FocusWorkspace(ws(2)));
    assert!(!desk.layout.animating());
    desk.act_moving(Action::FocusWorkspace(ws(1)));
    assert_eq!(desk.offset(1), ONE_ON);
}

#[test]
fn view_offscreen_windows_are_suspended() {
    let (mut desk, [a, _, c, d]) = four();
    desk.right();
    let moving = desk.act_moving(Action::FocusColumn(Horizontal::Right));
    // Needed at the destination before the view gets there.
    assert_eq!(visibility(moving, c), Some(true));
    assert_eq!(visibility(moving, a), None, "still on its way out");
    let rested = desk.tick(Duration::from_secs(1));
    assert_eq!(visibility(rested, a), Some(false));
    assert_eq!(visibility(rested, d), None);
}

#[test]
fn view_coming_into_view_resumes_at_once() {
    let (mut desk, [_, _, c, _]) = four();
    assert!(!desk.layout.placement(c).unwrap().on_screen);
    desk.right();
    let moving = desk.act_moving(Action::FocusColumn(Horizontal::Right));
    assert_eq!(visibility(moving, c), Some(true));
}

#[test]
fn view_hidden_workspace_is_suspended() {
    let mut desk = Desk::new();
    let window = desk.open();
    assert_eq!(visibility(&desk.effects, window), Some(true));
    desk.go(2);
    assert_eq!(visibility(&desk.effects, window), Some(false));
    desk.go(1);
    desk.act(Action::DisconnectMonitor(name_b()));
    desk.act(Action::DisconnectMonitor(name_a()));
    assert_eq!(visibility(&desk.effects, window), Some(false));
}

/// Five third-width columns, centred on the third: its neighbours show whole.
#[test]
fn view_hover_never_scrolls_when_centred() {
    let mut desk = Desk::with(Config {
        view_mode: ViewMode::Center,
        default_width: 1.0 / 3.0,
        ..config(5)
    });
    let [_, _, _, d, _] = desk.open_n();
    desk.left();
    desk.left();
    let view = desk.view(1);
    assert!(desk.rect(d).loc.x >= 0 && desk.rect(d).right() <= 2560);
    desk.act(Action::PointerFocus(d));
    assert_eq!(desk.focus(), Some(d));
    assert_eq!(desk.view(1), view);
    desk.tick(FRAME);
    assert_eq!((desk.view(1), desk.offset(1)), (view, view));
}

/// A column starting right at the view's edge, inside the gap it would
/// normally be given.
#[test]
fn view_hover_does_not_nudge_a_flush_column() {
    let (mut desk, [_, b, _, _]) = four();
    desk.right();
    desk.right();
    let strip = &mut desk.layout.workspaces[0].view;
    (strip.target, strip.offset) = (ONE_ON + 4, ONE_ON + 4);
    desk.act(Action::PointerFocus(b));
    assert_eq!(desk.focus(), Some(b));
    assert_eq!(desk.view(1), ONE_ON + 4);
}

#[test]
fn view_hover_ends_when_the_screen_changes() {
    let (mut desk, [_, b, _]) = partly_visible();
    desk.act(Action::PointerFocus(b));
    let mut narrower = monitor_a();
    narrower.rect.size.w = 2000;
    narrower.work.size.w = 2000;
    desk.act(Action::ConnectMonitor(narrower));
    assert_eq!(desk.rect(b).loc.x, 4);
}
