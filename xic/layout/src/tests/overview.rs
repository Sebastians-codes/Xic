//! The overview: rows of workspaces, how they are drawn and what shows.

use super::*;

fn rows(desk: &Desk) -> Vec<WorkspaceId> {
    let name = name_a();
    let all = desk.layout.overview_rows(&name);
    all.filter(|&w| desk.layout.zoom(w).is_some()).collect()
}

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

/// A workspace drawn as large as it gets, in the middle of monitor A.
const MIDDLE: Rect = Rect::new(384, 240, 1792, 1120);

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
fn open_draws_an_empty_focused_workspace_large_and_alone() {
    let mut desk = Desk::new();
    desk.act(Action::FocusWorkspace(ws(2)));
    open(&mut desk);
    assert_eq!(rows(&desk), [ws(2)]);
    assert_eq!(drawn(&desk, 2), MIDDLE);
    // The other monitor is as it was.
    assert_eq!(desk.layout.zoom(ws(6)), None);
    assert_eq!(desk.layout.overview_progress(&name_b()), None);
}

#[test]
fn held_part_open_it_is_part_way_there() {
    let mut desk = Desk::new();
    desk.act(Action::OverviewAt(0.5));
    assert_eq!(desk.layout.overview_progress(&name_a()), Some(0.5));
    assert_eq!(drawn(&desk, 1), Rect::new(192, 120, 2176, 1360));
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
    desk.open();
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
    // Both that are to be seen are about the middle: the one with windows and
    // the one with the focus.
    let (upper, lower) = (drawn(&desk, 1), drawn(&desk, 2));
    assert_eq!(
        (upper.loc.y + lower.bottom()) / 2,
        800,
        "{upper:?} {lower:?}"
    );
    desk.act(Action::OverviewFocus(Vertical::Up));
    assert_eq!(desk.focus(), Some(b));
    desk.act(Action::OverviewFocus(Vertical::Up));
    assert_eq!(desk.focus(), Some(a));
}

#[test]
fn scrolling_moves_the_rows_and_stops_at_the_ends() {
    let mut desk = Desk::new();
    for n in 1..=5 {
        desk.go(n);
        desk.open();
    }
    desk.go(1);
    open(&mut desk);
    let middle = |desk: &Desk, n| drawn(desk, n).loc.y + drawn(desk, n).size.h / 2;
    desk.act(Action::OverviewScroll(Vertical::Down));
    assert_eq!(middle(&desk, 2), 800);
    assert_eq!(desk.layout.current_workspace(), ws(1));
    for _ in 0..9 {
        desk.act(Action::OverviewScroll(Vertical::Down));
    }
    assert_eq!(middle(&desk, 5), 800);
}

#[test]
fn it_goes_with_its_monitor() {
    let mut desk = Desk::new();
    open(&mut desk);
    desk.act(Action::DisconnectMonitor(name_a()));
    assert!(!desk.layout.overview_open());
    assert_eq!(desk.layout.zoom(ws(1)), None);
}

/// How wide the current workspace is drawn with windows on `rows` of them.
fn width_with(rows: usize) -> i32 {
    let mut desk = Desk::new();
    for n in 1..=rows {
        desk.go(n);
        desk.open();
    }
    open(&mut desk);
    drawn(&desk, rows.max(1)).size.w
}

#[test]
fn the_more_there_is_to_show_the_smaller_down_to_a_limit() {
    let widths = [0, 1, 2, 5].map(width_with);
    assert_eq!(widths[0], MIDDLE.size.w);
    assert!(widths[0] > widths[1] && widths[1] > widths[2], "{widths:?}");
    // Past the smallest they scroll.
    assert_eq!(widths[3], 768, "{widths:?}");
}

#[test]
fn a_strip_wider_than_the_monitor_is_shown_smaller_and_in_the_middle() {
    let mut desk = Desk::new();
    let _: [WindowId; 4] = desk.open_n();
    open(&mut desk);
    assert!(drawn(&desk, 1).size.w < MIDDLE.size.w);
    let held = desk.layout.overview_backdrop(ws(1)).unwrap();
    assert!(held.size.w > drawn(&desk, 1).size.w, "{held:?}");
    let off = held.loc.x + held.size.w / 2 - 1280;
    assert!(off.abs() <= 1, "{held:?}");
}

#[test]
fn an_empty_workspace_has_a_place_to_drop_on() {
    let mut desk = Desk::new();
    desk.open();
    open(&mut desk);
    assert_eq!(desk.layout.overview_backdrop(ws(2)), Some(drawn(&desk, 2)));
}

#[test]
fn tiles_are_drawn_apart_only_while_small() {
    let mut desk = Desk::new();
    let [a, _, _, b] = desk.open_n();
    assert_eq!(desk.layout.overview_inset(a), 0);
    open(&mut desk);
    let gap = f64::from(desk.layout.overview_inset(b) * 2);
    let scale = f64::from(drawn(&desk, 1).size.w) / 2560.0;
    let gaps = f64::from(desk.layout.config().gaps);
    assert!((gaps + gap) * scale >= 7.0, "{gaps} {gap} {scale}");
}

#[test]
fn rows_are_the_workspaces_with_windows_and_one_empty_one_under_them() {
    let mut desk = Desk::new();
    desk.go(3);
    desk.open();
    desk.go(1);
    desk.open();
    open(&mut desk);
    assert_eq!(rows(&desk), [ws(1), ws(3), ws(4)]);
    assert_eq!(desk.layout.zoom(ws(2)), None);
}

#[test]
fn with_no_empty_one_under_them_the_spare_is_over_them() {
    let mut desk = Desk::new();
    desk.go(5);
    desk.open();
    open(&mut desk);
    assert_eq!(rows(&desk), [ws(4), ws(5)]);
}

#[test]
fn a_workspace_left_empty_goes_and_the_focused_row_stays_put() {
    let mut desk = Desk::new();
    desk.go(1);
    let a = desk.open();
    desk.go(3);
    desk.open();
    open(&mut desk);
    assert_eq!(rows(&desk), [ws(1), ws(3), ws(4)]);
    desk.act(Action::CloseWindow(a));
    assert_eq!(rows(&desk), [ws(3), ws(4)]);
}

/// Where the overview draws a window now.
fn seen(desk: &Desk, window: WindowId) -> Rect {
    let ws = desk.layout.workspace_of(window).unwrap();
    let zoom = desk.layout.zoom(ws).unwrap();
    zoom.rect(desk.layout.drawn(window).unwrap())
}

/// Four half-width windows, the last focused, the overview open and at rest.
fn open_moving() -> (Desk, [WindowId; 4]) {
    let mut desk = Desk::with(Config {
        animate_windows: true,
        default_width: 0.5,
        ..config(5)
    });
    let windows = desk.open_n();
    open(&mut desk);
    (desk, windows)
}

/// The x of a window on every frame until all rests, from `from`: it goes one
/// way only.
fn glides(desk: &mut Desk, window: WindowId, from: i32) {
    let mut xs = vec![from, seen(desk, window).loc.x];
    assert!((xs[1] - from).abs() <= 1, "moved at once: {xs:?}");
    for _ in 0..200 {
        if !desk.layout.animating() {
            let up = xs.windows(2).all(|w| w[0] <= w[1]);
            let down = xs.windows(2).all(|w| w[0] >= w[1]);
            assert!(up || down, "{xs:?}");
            return;
        }
        desk.tick(Duration::from_millis(6));
        xs.push(seen(desk, window).loc.x);
    }
    panic!("still moving: {xs:?}");
}

#[test]
fn a_row_glides_to_its_place_when_a_window_of_it_closes() {
    for gone in 0..4 {
        let (mut desk, windows) = open_moving();
        let kept = if gone == 0 { windows[1] } else { windows[0] };
        let from = seen(&desk, kept).loc.x;
        let panel = desk.layout.overview_backdrop(ws(1)).unwrap();
        desk.act_moving(Action::CloseWindow(windows[gone]));
        assert_eq!(desk.layout.overview_backdrop(ws(1)), Some(panel));
        glides(&mut desk, kept, from);
        let rest = desk.layout.overview_backdrop(ws(1)).unwrap();
        assert!(rest.size.w < panel.size.w, "{rest:?} {panel:?}");
    }
}

#[test]
fn a_row_stays_where_it_is_while_a_window_of_it_is_carried() {
    let (mut desk, [a, b, _, d]) = open_moving();
    let panel = desk.layout.overview_backdrop(ws(1)).unwrap();
    let from = seen(&desk, d);
    let rect = desk.layout.placement(b).unwrap().rect;
    let at = Point { x: 10, y: 10 };
    desk.act(Action::Carry {
        window: b,
        rect,
        at,
    });
    assert_eq!(desk.layout.overview_backdrop(ws(1)), Some(panel));
    assert_eq!(seen(&desk, d).size, from.size);
    let _ = a;
}

#[test]
fn a_strip_too_long_to_fit_still_shows_the_window_with_the_focus() {
    let mut desk = Desk::with(Config {
        default_width: 0.5,
        ..config(5)
    });
    let windows: [WindowId; 12] = desk.open_n();
    open(&mut desk);
    let screen = monitor_a().rect;
    for &window in windows.iter().rev() {
        assert_eq!(desk.focus(), Some(window));
        let at = seen(&desk, window);
        assert!(
            at.loc.x >= screen.loc.x && at.right() <= screen.right(),
            "{at:?}"
        );
        desk.left();
    }
}

#[test]
fn a_row_s_panel_goes_with_its_strip_as_the_view_scrolls() {
    let mut desk = Desk::with(Config {
        animate_windows: true,
        default_width: 0.5,
        ..config(5)
    });
    let windows: [WindowId; 12] = desk.open_n();
    open(&mut desk);
    // How far the first tile is from the panel's left edge.
    let apart = |desk: &Desk| {
        let panel = desk.layout.overview_backdrop(ws(1)).unwrap();
        seen(desk, windows[0]).loc.x - panel.loc.x
    };
    let (from, at) = (seen(&desk, windows[0]).loc.x, apart(&desk));
    desk.act_moving(Action::Activate(windows[5]));
    let mut xs = vec![from, seen(&desk, windows[0]).loc.x];
    while desk.layout.animating() {
        desk.tick(Duration::from_millis(6));
        xs.push(seen(&desk, windows[0]).loc.x);
        assert!(
            (apart(&desk) - at).abs() <= 2,
            "{} {at} {xs:?}",
            apart(&desk)
        );
        assert!(xs.len() < 200, "still moving: {xs:?}");
    }
    assert!(xs.windows(2).all(|w| w[0] <= w[1]), "{xs:?}");
    assert_eq!(desk.focus(), Some(windows[5]));
}

/// The panel reaches to where the monitor or the strip's ends are drawn,
/// whichever is further out, to the pixel or two.
fn hugs(desk: &Desk, first: WindowId, last: WindowId) {
    let panel = desk.layout.overview_backdrop(ws(1)).unwrap();
    let screen = drawn(desk, 1);
    let left = screen.loc.x.min(seen(desk, first).loc.x);
    let right = screen.right().max(seen(desk, last).right());
    let off = (panel.loc.x - left, panel.right() - right);
    assert!(off.0.abs() <= 2 && off.1.abs() <= 2, "{off:?} {panel:?}");
}

#[test]
fn a_row_s_panel_goes_with_a_strip_the_fingers_slide_and_let_go() {
    for count in [4, 12] {
        for velocity in [0.0, 1500.0] {
            let mut desk = Desk::with(Config {
                animate_windows: true,
                default_width: 0.5,
                ..config(5)
            });
            let windows: Vec<WindowId> = (0..count).map(|_| desk.open()).collect();
            open(&mut desk);
            let (first, last) = (windows[0], windows[count - 1]);
            desk.act_moving(Action::Grab(Swipe::Strip));
            for _ in 0..50 {
                desk.now += Duration::from_millis(6);
                desk.act_moving(Action::Drag(12.0));
                desk.act_moving(Action::Tick);
                hugs(&desk, first, last);
            }
            desk.act_moving(Action::LetGo {
                velocity,
                throw: Duration::from_millis(100),
            });
            for _ in 0..200 {
                hugs(&desk, first, last);
                if !desk.layout.animating() {
                    break;
                }
                desk.tick(Duration::from_millis(6));
            }
            assert!(!desk.layout.animating());
        }
    }
}
