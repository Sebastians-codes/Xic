//! The overview: rows of workspaces, how they are drawn and what shows.

use super::*;

fn open(desk: &mut Desk) {
    desk.act(Action::Overview(true));
}

/// What the last action said of a window being seen.
fn told_visible(effects: &[Effect], window: WindowId) -> Option<bool> {
    effects.iter().find_map(|e| match *e {
        Effect::Visibility { window: w, visible } if w == window => Some(visible),
        _ => None,
    })
}

fn drawn(desk: &Desk, n: usize) -> Rect {
    let zoom = desk.layout.zoom(ws(n)).unwrap();
    zoom.rect(monitor_a().rect)
}

#[test]
fn closed_nothing_is_zoomed() {
    let desk = Desk::new();
    assert_eq!(desk.layout.zoom(ws(1)), None);
    assert_eq!(desk.layout.overview_progress(&name_a()), None);
    assert_eq!(desk.layout.overview_rows(&name_a()).count(), 0);
}

#[test]
fn open_stacks_the_monitors_workspaces_around_the_focused_one() {
    let mut desk = Desk::new();
    desk.act(Action::FocusWorkspace(ws(2)));
    open(&mut desk);
    let rows: Vec<_> = desk.layout.overview_rows(&name_a()).collect();
    assert_eq!(rows, [ws(1), ws(2), ws(3), ws(4), ws(5)]);
    assert_eq!(drawn(&desk, 2), Rect::new(960, 600, 640, 400));
    assert!(drawn(&desk, 1).bottom() < 600 && drawn(&desk, 3).loc.y > 1000);
    // The other monitor is as it was.
    assert_eq!(desk.layout.zoom(ws(6)), None);
    assert_eq!(desk.layout.overview_progress(&name_b()), None);
}

#[test]
fn held_part_open_it_is_part_way_there() {
    let mut desk = Desk::new();
    desk.act(Action::OverviewAt(0.5));
    assert_eq!(desk.layout.overview_progress(&name_a()), Some(0.5));
    assert_eq!(drawn(&desk, 1), Rect::new(480, 300, 1600, 1000));
    desk.act(Action::OverviewAt(0.0));
    assert_eq!(desk.layout.zoom(ws(1)), None);
}

#[test]
fn a_progress_that_is_no_number_closes() {
    let mut desk = Desk::new();
    open(&mut desk);
    desk.act(Action::OverviewAt(f64::NAN));
    assert_eq!(desk.layout.zoom(ws(1)), None);
}

#[test]
fn a_point_leads_back_to_its_workspace() {
    let mut desk = Desk::new();
    open(&mut desk);
    let zoom = desk.layout.zoom(ws(2)).unwrap();
    let inside = Point { x: 400, y: 600 };
    let at = zoom.rect(Rect::new(inside.x, inside.y, 4, 4)).loc;
    assert_eq!(desk.layout.overview_hit(at), Some((ws(2), inside)));
    // Between two rows there is nothing.
    let between = Point {
        x: 1280,
        y: drawn(&desk, 1).bottom() + 2,
    };
    assert_eq!(desk.layout.overview_hit(between), None);
}

#[test]
fn other_workspaces_windows_are_seen_only_while_it_shows_them() {
    let mut desk = Desk::new();
    let a = desk.open();
    desk.act(Action::FocusWorkspace(ws(2)));
    let effects = desk.act(Action::Overview(true));
    assert_eq!(told_visible(effects, a), Some(true));
    let effects = desk.act(Action::Overview(false));
    assert_eq!(told_visible(effects, a), Some(false));
}

#[test]
fn it_turns_round_half_way() {
    let mut desk = Desk::new();
    desk.act(Action::Tune(Tune::AnimateWindows(true)));
    desk.act_moving(Action::Overview(true));
    desk.tick(Duration::from_millis(30));
    let half = desk.layout.overview_progress(&name_a()).unwrap();
    assert!(half > 0.0 && half < 1.0, "{half}");
    assert!(desk.layout.animating());
    desk.act_moving(Action::Overview(false));
    assert_eq!(desk.layout.overview_progress(&name_a()), Some(half));
    desk.tick(Duration::from_secs(5));
    assert_eq!(desk.layout.zoom(ws(1)), None);
    assert!(!desk.layout.animating());
}

#[test]
fn up_and_down_go_through_a_stack_and_on_to_the_next_workspace() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    desk.act(Action::FocusWindow(Vertical::Up));
    open(&mut desk);
    desk.act(Action::OverviewFocus(Vertical::Down));
    assert_eq!(desk.focus(), Some(b));
    desk.act(Action::OverviewFocus(Vertical::Down));
    assert_eq!(
        (desk.layout.current_workspace(), desk.focus()),
        (ws(2), None)
    );
    // The one with the focus comes to the middle.
    assert_eq!(drawn(&desk, 2), Rect::new(960, 600, 640, 400));
    desk.act(Action::OverviewFocus(Vertical::Up));
    assert_eq!(desk.focus(), Some(b));
    desk.act(Action::OverviewFocus(Vertical::Up));
    assert_eq!(desk.focus(), Some(a));
}

#[test]
fn scrolling_moves_the_rows_and_stops_at_the_ends() {
    let mut desk = Desk::new();
    open(&mut desk);
    desk.act(Action::OverviewScroll(Vertical::Down));
    assert_eq!(drawn(&desk, 2), Rect::new(960, 600, 640, 400));
    assert_eq!(desk.layout.current_workspace(), ws(1));
    for _ in 0..9 {
        desk.act(Action::OverviewScroll(Vertical::Down));
    }
    assert_eq!(drawn(&desk, 5), Rect::new(960, 600, 640, 400));
}

#[test]
fn it_goes_with_its_monitor() {
    let mut desk = Desk::new();
    open(&mut desk);
    desk.act(Action::DisconnectMonitor(name_a()));
    assert!(!desk.layout.overview_open());
    assert_eq!(desk.layout.zoom(ws(1)), None);
}
