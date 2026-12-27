use std::os::fd::RawFd;
use std::sync::{Arc, Mutex};

use super::*;
use crate::app::dock::{DockLook, DockSettings, Mode};
use crate::app::input::tests::two_monitors;
use crate::config::Look;
use crate::launcher::desktop::App;
use crate::services::compositor::{Backend, CompState, Window as Open};

/// What it was asked to do with windows.
type Asked = Arc<Mutex<Vec<String>>>;

struct Fake(bool, Asked, CompState);

impl Backend for Fake {
    fn name(&self) -> &'static str {
        "fake"
    }
    fn fd(&self) -> RawFd {
        -1
    }
    fn on_readable(&mut self) -> std::io::Result<bool> {
        Ok(false)
    }
    fn state(&self) -> &CompState {
        &self.2
    }
    fn pictures(&self) -> bool {
        self.0
    }
    fn focus_workspace(&self, _: i64) {}
    fn focus_window(&self, id: &str) {
        self.1.lock().unwrap().push(format!("focus {id}"));
    }
    fn go_to_window(&self, id: &str) {
        self.1.lock().unwrap().push(format!("go to {id}"));
    }
    fn window_action(&self, id: &str, a: WinAction) {
        self.1.lock().unwrap().push(format!("{a:?} {id}"));
    }
}

fn window(id: &str, app: &str) -> Open {
    Open { id: id.into(), app_id: app.into(), title: format!("title {id}"), ws_id: Some(1), ..Default::default() }
}

/// A dock that is out on monitor A, with foot, which has two windows, firefox,
/// which has one, and an app that does not run.
struct Desk {
    app: AppState,
    asked: Asked,
    now: Instant,
}

fn desk_on(pictures: bool) -> Desk {
    let mut app = two_monitors(STYLE_FULL, 0);
    let known = |id: &str| App { id: format!("{id}.desktop"), name: id.into(), argv: vec![id.into()], ..Default::default() };
    app.dock_apps = vec![known("foot"), known("firefox"), known("gimp")];
    app.dock_scan = Some(Instant::now());
    app.dock = DockSettings { enabled: true, pinned: app.dock_apps.iter().map(|a| a.id.clone()).collect(), ..Default::default() };
    app.model.comp.windows = vec![window("7", "foot"), window("3", "foot"), window("5", "firefox")];
    for o in &mut app.outs {
        (o.geom_w, o.geom_h) = (1920, 1080);
        o.dock.ext = Some(Tween::new(1.0, 0.3));
        let cell = |k: u32| Rect::new(k * 56, 0, 56, 68);
        o.drop_mut(Kind::Dock).hits = (0..3).map(|k| Hit { area: cell(k), track: cell(k), target: Target::DockItem(k as u8) }).collect();
    }
    let asked = Asked::default();
    app.backend = Some(Box::new(Fake(pictures, asked.clone(), CompState::default())));
    Desk { app, asked, now: Instant::now() }
}

fn desk() -> Desk {
    desk_on(true)
}

const FOOT: u32 = 0;
const FIREFOX: u32 = 1;
const GIMP: u32 = 2;

impl Desk {
    fn over(&mut self, k: u32) {
        self.app.pointer = Some(Ptr { out: 0, kind: Kind::Dock, x: k as f64 * 56.0 + 20.0, y: 30.0 });
    }

    fn on_panel(&mut self) {
        self.app.pointer = Some(Ptr { out: 0, kind: Kind::Previews, x: 1.0, y: 1.0 });
    }

    /// So many milliseconds pass, looked at as they begin and as they end.
    fn wait(&mut self, ms: u64) {
        self.app.previews_check(self.now);
        self.now += Duration::from_millis(ms);
        self.app.previews_check(self.now);
    }

    fn open(&self) -> Option<&str> {
        self.app.previews.open.as_ref().map(|on| on.key.as_str())
    }

    /// Those of icon `k` are there.
    fn opened(k: u32) -> Desk {
        let mut d = desk();
        d.over(k);
        d.wait(400);
        assert!(d.open().is_some());
        d
    }
}

#[test]
fn they_come_once_the_pointer_has_rested_on_an_icon() {
    let mut d = desk();
    d.over(FOOT);
    d.wait(300);
    assert_eq!(d.open(), None);
    assert!(d.app.next_preview_deadline().is_some(), "the loop wakes for it");
    d.wait(60);
    assert_eq!(d.open(), Some("foot.desktop"));
    assert_eq!(d.app.previews.due(), None, "and for nothing more");
}

#[test]
fn an_app_with_one_window_has_one_and_one_that_does_not_run_has_none() {
    assert_eq!(Desk::opened(FIREFOX).open(), Some("firefox.desktop"));
    let mut d = desk();
    d.over(GIMP);
    d.wait(5000);
    assert_eq!(d.open(), None);
}

#[test]
fn passing_over_the_icons_opens_nothing() {
    let mut d = desk();
    for k in [FOOT, FIREFOX, FOOT, FIREFOX] {
        d.over(k);
        d.wait(200);
    }
    assert_eq!(d.open(), None);
}

#[test]
fn a_compositor_that_cannot_draw_them_has_none() {
    let mut d = desk_on(false);
    d.over(FOOT);
    d.wait(5000);
    assert_eq!(d.open(), None);
    assert_eq!(d.app.previews.due(), None);
}

#[test]
fn they_stay_on_the_way_to_them_and_while_the_pointer_is_there() {
    let mut d = Desk::opened(FOOT);
    d.app.pointer = None;
    d.wait(200);
    assert!(d.open().is_some());
    d.on_panel();
    d.wait(60_000);
    assert!(d.open().is_some());
    d.over(FOOT);
    d.wait(60_000);
    assert!(d.open().is_some(), "and back on the icon");
    d.app.pointer = None;
    d.wait(400);
    assert_eq!(d.open(), None);
}

#[test]
fn they_go_after_an_icon_without_windows_too() {
    let mut d = Desk::opened(FOOT);
    d.over(GIMP);
    d.wait(400);
    assert_eq!(d.open(), None);
}

#[test]
fn on_another_icon_its_windows_take_their_place() {
    let mut d = Desk::opened(FOOT);
    d.over(FIREFOX);
    d.wait(100);
    assert_eq!(d.open(), Some("foot.desktop"), "it may be on its way over that one");
    d.wait(30);
    assert_eq!(d.open(), Some("firefox.desktop"));
}

#[test]
fn a_press_on_the_dock_ends_them_until_the_pointer_has_left_the_icon() {
    let mut d = Desk::opened(FOOT);
    d.app.dock_press(0, FOOT as usize, true);
    // (Let go before anything is drawn.)
    d.app.dock_drag = None;
    d.wait(5000);
    assert_eq!(d.open(), None, "it was clicked");
    d.over(FIREFOX);
    d.wait(10);
    d.over(FOOT);
    d.wait(400);
    assert_eq!(d.open(), Some("foot.desktop"));
}

#[test]
fn an_app_that_was_just_started_does_not_show_its_first_window_at_once() {
    let mut d = desk();
    d.over(GIMP);
    d.wait(400);
    d.app.dock_press(0, GIMP as usize, true);
    d.wait(10);
    d.app.dock_drag = None;
    d.app.model.comp.windows.push(window("9", "gimp"));
    d.wait(5000);
    assert_eq!(d.open(), None);
    d.app.pointer = None;
    d.wait(10);
    d.over(GIMP);
    d.wait(400);
    assert_eq!(d.open(), Some("gimp.desktop"));
}

#[test]
fn an_open_menu_and_a_dock_that_goes_end_them() {
    let mut d = Desk::opened(FOOT);
    let menu = crate::app::menu::Menu { widget: Kind::Dock, tray: false, picker: false, out: 0, x: 0, y: 0, out_of: 0 };
    d.app.menu = Some(menu);
    d.wait(0);
    assert_eq!(d.open(), None);
    let mut d = Desk::opened(FOOT);
    d.on_panel();
    d.app.outs[0].dock.ext = Some(Tween::new(0.5, 0.3));
    d.wait(0);
    assert_eq!(d.open(), None);
}

#[test]
fn a_click_goes_to_the_window_and_the_button_closes_it() {
    let mut d = Desk::opened(FOOT);
    d.on_panel();
    d.app.previews.shown = vec!["3".into(), "7".into()];
    d.app.preview_press(Target::PreviewClose(1));
    assert!(d.open().is_some(), "for the next");
    d.app.preview_press(Target::Preview(0));
    assert_eq!(d.open(), None);
    d.app.preview_press(Target::Preview(9));
    assert_eq!(*d.asked.lock().unwrap(), ["Close 7", "go to 3"]);
}

/// The pointer goes along to what is clicked, and stays where the wheel turns.
#[test]
fn a_click_on_an_icon_goes_to_its_window_and_the_wheel_only_gives_the_focus() {
    let mut d = Desk::opened(FOOT);
    let foot = d.app.dock_entries().iter().position(|e| e.key == "foot.desktop").unwrap();
    d.app.dock_scroll(foot, 1);
    d.app.dock_press(0, foot, true);
    d.app.dock_release();
    let asked = d.asked.lock().unwrap();
    assert!(matches!(&asked[..], [a, b] if a.starts_with("focus ") && b.starts_with("go to ")), "{asked:?}");
}

#[test]
fn they_follow_the_windows_and_go_with_the_last() {
    let mut d = Desk::opened(FOOT);
    d.on_panel();
    let names = |d: &mut Desk, most| {
        let ids = d.app.windows_of("foot.desktop");
        d.app.preview_windows(ids, most).into_iter().map(|w| w.name).collect::<Vec<_>>()
    };
    assert_eq!(names(&mut d, 9), ["title 3", "title 7"], "in the order they were opened");
    assert_eq!(names(&mut d, 1), ["title 7"], "but of too many those used last");
    d.app.model.comp.windows[1].title = String::new();
    assert_eq!(names(&mut d, 9), ["foot", "title 7"]);
    d.app.model.comp.windows.retain(|w| w.app_id != "foot");
    d.wait(0);
    assert_eq!(d.open(), None);
}

#[test]
fn a_minimized_window_is_among_its_apps() {
    let mut d = desk();
    d.app.model.comp.windows[0].minimized = true;
    assert_eq!(d.app.windows_of("foot.desktop"), ["3", "7"]);
    let ids = d.app.windows_of("foot.desktop");
    let shown = d.app.preview_windows(ids, 9);
    assert_eq!(shown.iter().map(|w| w.minimized).collect::<Vec<_>>(), [false, true]);
}

/// The pointer is on them and not on the dock.
#[test]
fn a_dock_that_hides_stays_for_them() {
    let mut d = Desk::opened(FOOT);
    d.app.outs.truncate(1);
    d.app.dock.mode = Mode::Autohide;
    d.on_panel();
    let to = |d: &Desk| d.app.outs[0].dock.ext.as_ref().map(|t| t.target());
    d.app.step_dock(0.0);
    assert_eq!(to(&d), Some(1.0));
    assert!(!d.app.dock_active(), "without the loop running for it");
    d.app.close_previews();
    d.app.outs[0].dock.ext = Some(Tween::new(1.0, 0.3));
    d.app.step_dock(0.0);
    assert!(d.app.dock_active(), "then it waits a moment, and goes");
}

/// A panel's place on a screen of 1920 by 1080, and the dock's.
fn on_screen(d: &mut Desk, size: (u32, u32), k: u32) -> (Rect, Rect) {
    let key = d.app.dock_entries()[k as usize].key.clone();
    let (told, off, middle) = d.app.preview_place(&On { out: 0, key }).unwrap();
    let whole = if told.edge.vertical() { 1080 } else { 1920 };
    let (x, y) = told.corner(size, off, middle, whole);
    let (x, y) = match told.edge {
        Edge::Bottom => (x, y + 1080 - told.from - told.deep),
        Edge::Top => (x, y + told.from),
        Edge::Left => (x + told.from, y),
        Edge::Right => (x + 1920 - told.from - told.deep, y),
    };
    let icons = d.app.dock_count();
    (Rect::new(x, y, size.0, size.1), d.app.dock_plan(0, icons).on_screen((1920, 1080), d.app.dock_above(0)))
}

#[test]
fn it_is_beside_the_icon_and_off_the_dock_at_every_edge_and_in_every_look() {
    for edge in Edge::ALL {
        for look in DockLook::ALL {
            let mut d = desk();
            d.app.dock.edge = edge;
            d.app.dock.look = *look;
            for n in [1, 4] {
                let size = Plan::new(n, edge.vertical(), 1000).size;
                let (panel, dock) = on_screen(&mut d, size, FIREFOX);
                let gap = match edge {
                    Edge::Bottom => dock.y.checked_sub(panel.bottom()),
                    Edge::Top => panel.y.checked_sub(dock.bottom()),
                    Edge::Left => panel.x.checked_sub(dock.right()),
                    Edge::Right => dock.x.checked_sub(panel.right()),
                };
                assert_eq!(gap, Some(AWAY), "{edge:?} {look:?}");
                // The middle one of three icons is in the middle.
                let middle = if edge.vertical() { (panel.y + panel.h / 2, 540) } else { (panel.x + panel.w / 2, 960) };
                assert!(middle.0.abs_diff(middle.1) <= 24, "{edge:?} {look:?}: {middle:?}");
            }
        }
    }
}

#[test]
fn a_panel_at_the_end_of_the_screen_stays_on_it() {
    assert_eq!(along(960, 200, 1920), 860);
    assert_eq!(along(20, 200, 1920), AWAY);
    assert_eq!(along(1900, 200, 1920), 1920 - 200 - AWAY);
    assert_eq!(along(960, 5000, 1920), AWAY, "longer than there is room");
}

#[test]
fn the_pictures_places_are_told_in_the_compositors_units() {
    let plan = Plan::new(2, false, 1000);
    let shown = |id: &str| Window { id: id.into(), name: id.into(), focused: false, minimized: false };
    let windows = [shown("3"), shown("7")];
    let one = pictures(&plan, &windows, (100, 50), 1.0);
    let at = plan.cells[1].picture;
    assert_eq!(one[1], ("7".into(), [at.x + 100, at.y + 50, at.w, at.h].map(|v| v as i32)));
    let large = pictures(&plan, &windows, (100, 50), 1.5);
    let ends = |p: &Picture| (p.1[0] + p.1[2], p.1[1] + p.1[3]);
    assert_eq!(ends(&large[1]), (up(at.right() + 100, 1.5) as i32, up(at.bottom() + 50, 1.5) as i32));
}
