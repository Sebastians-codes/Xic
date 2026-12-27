use super::*;
use crate::app::input::tests::two_monitors;
use crate::services::compositor::Window;

fn window(id: &str, app: &str, minimized: bool) -> Window {
    Window { id: id.into(), app_id: app.into(), ws_id: (!minimized).then_some(1), minimized, ..Default::default() }
}

/// A dock with foot pinned and those windows open.
fn dock(windows: Vec<Window>) -> AppState {
    let mut app = two_monitors(STYLE_FULL, 0);
    let known = |id: &str| App { id: format!("{id}.desktop"), name: id.into(), argv: vec![id.into()], ..Default::default() };
    app.dock_apps = vec![known("foot"), known("firefox")];
    app.dock_scan = Some(Instant::now());
    app.dock.pinned = vec!["foot.desktop".into()];
    app.model.comp.windows = windows;
    app
}

fn keys(app: &mut AppState) -> Vec<String> {
    app.dock_entries().into_iter().map(|e| e.key).collect()
}

#[test]
fn an_app_has_one_icon_whichever_of_its_windows_are_minimized() {
    let mut app = dock(vec![window("9", "foot", true), window("2", "firefox", true), window("4", "foot", true), window("3", "foot", false)]);
    assert_eq!(keys(&mut app), ["foot.desktop", "firefox.desktop"]);
    assert_eq!(app.dock_count(), Icons { pinned: 1, open: 1 });
    let entries = app.dock_entries();
    assert_eq!(entries[0].windows, ["3", "9", "4"], "those in sight first");
    assert_eq!(entries[1].windows, ["2"]);
}

/// Minimizing one, or bringing it back, moves no icon.
#[test]
fn an_icon_stays_where_it_is_as_its_window_is_minimized() {
    for minimized in [false, true] {
        let mut app = dock(vec![window("5", "gone", false), window("2", "firefox", minimized)]);
        assert_eq!(keys(&mut app), ["foot.desktop", "firefox.desktop", "win:gone"]);
    }
}

#[test]
fn a_click_goes_to_the_app_and_from_there_to_what_is_minimized() {
    let next = |windows: Vec<Window>| {
        let mut app = dock(windows);
        let e = app.dock_entries().remove(0);
        app.dock_next(&e).to_string()
    };
    let focused = |id| Window { focused: true, ..window(id, "foot", false) };
    assert_eq!(next(vec![window("1", "foot", true)]), "1");
    assert_eq!(next(vec![window("1", "foot", true), window("2", "foot", false)]), "2");
    assert_eq!(next(vec![focused("2"), window("3", "foot", false), window("1", "foot", true)]), "1");
    assert_eq!(next(vec![focused("2"), window("3", "foot", false)]), "3");
    assert_eq!(next(vec![focused("2")]), "2");
}

/// They stay where they are, whichever has the focus.
#[test]
fn what_is_open_and_not_pinned_is_in_the_order_it_was_opened() {
    let of = |ids: &[&str]| ids.iter().map(|id| window(id, if *id == "7" { "firefox" } else { id }, false)).collect();
    for order in [["12", "7", "3"], ["3", "12", "7"]] {
        assert_eq!(keys(&mut dock(of(&order))), ["foot.desktop", "win:3", "firefox.desktop", "win:12"]);
    }
}

#[test]
fn one_dragged_among_the_pinned_is_pinned_there_and_nowhere_else() {
    let cell = Plan::new(DockLook::default(), Size::default(), Edge::Bottom, 1, 1920, 0).cell() as f64;
    let open = || vec![window("2", "firefox", false), window("3", "gone", false)];
    let drop = |k: usize, by: f64| {
        let mut app = dock(open());
        app.dock_drag = Some(DockDrag { out: 0, k, start: 500.0, cur: 500.0 + by, active: true });
        app.dock_release();
        app.dock.pinned.clone()
    };
    assert_eq!(drop(1, -2.0 * cell), ["firefox.desktop", "foot.desktop"]);
    assert_eq!(drop(1, cell), ["foot.desktop"], "on its own side it is not");
    assert_eq!(drop(2, -3.0 * cell), ["foot.desktop"], "nor one of no known app");
    assert_eq!(drop(0, 2.0 * cell), ["foot.desktop"], "a pinned one stays so");
}

#[test]
fn the_launchers_icon_is_first_where_it_was_chosen_and_stays_there() {
    let mut app = dock(vec![window("2", "firefox", false)]);
    assert!(!keys(&mut app).contains(&LAUNCHER.to_string()), "off as shipped");
    app.dock.launcher = true;
    assert_eq!(keys(&mut app), [LAUNCHER, "foot.desktop", "firefox.desktop"]);
    assert_eq!(app.dock_count(), Icons { pinned: 2, open: 1 });
    // It cannot be dragged, nor pinned or let go of, nor is anything before it.
    app.dock_drag = Some(DockDrag { out: 0, k: 0, start: 500.0, cur: 500.0, active: false });
    app.dock_drag.as_mut().unwrap().start -= 100.0;
    app.dock_drag_motion();
    assert!(app.dock_drag.take().is_some_and(|d| !d.active));
    app.dock_pin_toggle(LAUNCHER);
    app.dock_drag = Some(DockDrag { out: 0, k: 2, start: 900.0, cur: 0.0, active: true });
    app.dock_release();
    assert_eq!(app.dock.pinned, ["firefox.desktop", "foot.desktop"]);
    assert_eq!(keys(&mut app), [LAUNCHER, "firefox.desktop", "foot.desktop"]);
}

#[test]
fn a_click_on_the_launchers_icon_opens_it_on_that_monitor_and_closes_it() {
    let mut app = dock(Vec::new());
    app.dock.launcher = true;
    let click = |app: &mut AppState| {
        app.dock_drag = Some(DockDrag { out: 1, k: 0, start: 0.0, cur: 0.0, active: false });
        app.dock_release();
        (app.launcher.open, app.l_out)
    };
    assert_eq!(click(&mut app), (true, Some(1)));
    assert!(!click(&mut app).0);
}
