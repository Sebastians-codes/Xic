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
fn each_minimized_window_has_an_icon_of_its_own_after_the_apps() {
    let mut app = dock(vec![window("9", "foot", true), window("2", "firefox", false), window("4", "foot", true), window("3", "foot", false)]);
    assert_eq!(keys(&mut app), ["foot.desktop", "firefox.desktop", "min:4", "min:9"]);
    assert_eq!(app.dock_count(), Icons { pinned: 1, open: 3 });
    let entries = app.dock_entries();
    assert_eq!(entries[0].windows, ["3", "9", "4"], "a click on the app goes to one in sight first");
    assert_eq!((entries[2].windows.clone(), entries[2].minimized), (vec!["4".into()], true));
}

#[test]
fn an_app_that_is_not_pinned_has_no_second_icon_while_all_it_has_is_minimized() {
    let mut app = dock(vec![window("2", "firefox", true), window("5", "firefox", true)]);
    assert_eq!(keys(&mut app), ["foot.desktop", "min:2", "min:5"]);
    let mut none = dock(vec![window("2", "firefox", false)]);
    assert_eq!(none.dock_count(), Icons { pinned: 1, open: 1 });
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
    let cell = DockLook::default().cell() as f64;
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
fn a_minimized_window_is_not_pinned_nor_dragged() {
    let mut app = dock(vec![window("2", "firefox", true)]);
    app.dock_pin_toggle("min:2");
    assert_eq!(app.dock.pinned, ["foot.desktop"]);
    for (k, moves) in [(0, true), (1, false)] {
        app.dock_drag = Some(DockDrag { out: 0, k, start: 500.0, cur: 500.0, active: false });
        app.dock_drag_motion();
        assert_eq!(app.dock_drag.is_some_and(|d| d.active), moves, "icon {k}");
    }
}
