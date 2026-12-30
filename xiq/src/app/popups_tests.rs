use super::*;
use crate::app::input::tests::two_monitors;
use crate::bar::nowplaying::Geom;
use crate::launcher::Key;
use crate::services::sys::{Needs, Net, SysWorker, Topics};

/// Where the icons are on the bar of `at_the_bar`, and a place with nothing.
const ICONS: [(Part, f64); 5] = [(Part::Net, 1600.0), (Part::Bluetooth, 1650.0), (Part::Sound, 1700.0), (Part::System, 1750.0), (Part::Battery, 1800.0)];
const NOWHERE: f64 = 300.0;

/// A classic bar on the first of two monitors, the pointer on it.
fn at_the_bar() -> AppState {
    let mut app = two_monitors(STYLE_FULL, 0);
    let icon = |(part, x): (Part, f64)| {
        let at = Rect::new(x as u32 - 10, 0, 20, N::BAR_H);
        Hit { area: at, track: at, target: Target::Open(part) }
    };
    app.outs[0].hits = ICONS.map(icon).to_vec();
    app.on_enter(sid(0, Kind::Bar), NOWHERE, 20.0);
    app
}

fn point(app: &mut AppState, part: Part) {
    app.on_motion(ICONS.iter().find(|i| i.0 == part).unwrap().1, 20.0);
}

fn click(app: &mut AppState, part: Part) {
    point(app, part);
    app.on_press(true);
    app.on_release();
}

/// The pointer rests where nothing is, for longer than anything waits.
fn away(app: &mut AppState) {
    app.on_motion(NOWHERE, 20.0);
    (app.sys_hold_until, app.latch_until) = (None, None);
    app.update_open();
}

/// What is open.
fn open(app: &AppState) -> Option<Popup> {
    Popup::ALL.into_iter().find(|p| app.popup_open(*p))
}

#[test]
fn an_icon_opens_its_popup_and_the_next_one_goes_over_to_its_own() {
    let mut app = at_the_bar();
    assert_eq!(open(&app), None);
    for (part, _) in ICONS {
        point(&mut app, part);
        assert_eq!(open(&app), part.popup());
    }
    away(&mut app);
    assert_eq!(open(&app), None);
}

#[test]
fn a_clicked_icon_keeps_its_popup_open_until_it_is_clicked_again() {
    let mut app = at_the_bar();
    click(&mut app, Part::Net);
    away(&mut app);
    assert_eq!((open(&app), app.popups.pinned()), (Some(Popup::Net), Some(Part::Net)));
    point(&mut app, Part::Sound);
    assert_eq!(open(&app), Some(Popup::Net), "passing over another icon changes nothing");
    click(&mut app, Part::Sound);
    away(&mut app);
    assert_eq!(open(&app), Some(Popup::Sound), "clicking it does");
    click(&mut app, Part::Sound);
    assert_eq!(open(&app), None, "though the pointer is there");
    app.on_motion(ICONS[2].1 + 1.0, 21.0);
    assert_eq!(open(&app), None, "and stays there");
    away(&mut app);
    point(&mut app, Part::Sound);
    assert_eq!(open(&app), Some(Popup::Sound), "until it comes again");
    away(&mut app);
    assert_eq!(open(&app), None, "nothing holds it now");
}

#[test]
fn no_two_icons_open_the_same_popup() {
    for popup in Popup::ALL {
        assert_eq!(Part::ALL.iter().filter(|p| p.popup() == Some(popup)).count(), 1, "{popup:?}");
    }
}

#[test]
fn a_popup_that_stays_has_the_keyboard_as_a_window_and_escape_closes_it() {
    let mut app = at_the_bar();
    point(&mut app, Part::Sound);
    assert_eq!(app.popup_keys(), Keys::None, "one just looked at takes no keys");
    app.keyboard_entered(Some(sid(0, Kind::Sys)));
    app.on_key(Key::Escape);
    assert_eq!(open(&app), Some(Popup::Sound), "nor hears any");
    click(&mut app, Part::Sound);
    assert_eq!(app.popup_keys(), Keys::Beside);
    app.on_key(Key::Text("x".into()));
    assert_eq!(open(&app), Some(Popup::Sound));
    app.on_key(Key::Escape);
    assert_eq!((open(&app), app.popup_keys()), (None, Keys::None));
}

/// Escape gives up what is typed first, and only then the popup.
#[test]
fn a_password_holds_its_popup_against_passing_by_but_not_against_a_click() {
    let mut app = at_the_bar();
    app.sys_worker = Some(SysWorker::nobody().0);
    app.sys_snap.nets = vec![Net { ssid: "Hotel".into(), needs: Needs::Password { least: 8 }, ..Default::default() }];
    click(&mut app, Part::Net);
    let ask = |app: &mut AppState| app.sys_press(Target::SysNet(0), Rect::new(0, 0, 1, 1), 0.0);
    ask(&mut app);
    assert_eq!(app.popup_keys(), Keys::All);
    app.keyboard_entered(Some(sid(0, Kind::Sys)));
    app.on_key(Key::Text("x".into()));
    app.on_key(Key::Escape);
    assert_eq!((app.password.is_none(), app.popup_keys(), open(&app)), (true, Keys::Beside, Some(Popup::Net)));
    ask(&mut app);
    point(&mut app, Part::Sound);
    assert_eq!((open(&app), app.password.is_some()), (Some(Popup::Net), true));
    click(&mut app, Part::Sound);
    assert_eq!((open(&app), app.password.is_some()), (Some(Popup::Sound), false));
}

/// (A test only notes what would be run.)
#[test]
fn what_ends_the_session_takes_two_clicks_on_the_same_icon() {
    let mut app = at_the_bar();
    click(&mut app, Part::System);
    let press = |app: &mut AppState, i| {
        app.set_drop_hover_target(Some(Target::SysPower(i)));
        app.sys_press(Target::SysPower(i), Rect::new(0, 0, 1, 1), 0.0);
        app.started.iter().map(|argv| argv.last().unwrap().clone()).collect::<Vec<_>>()
    };
    assert!(press(&mut app, 4).is_empty());
    assert!(press(&mut app, 3).is_empty(), "another one asks anew");
    assert!(press(&mut app, 4).is_empty(), "and so does the first");
    app.set_drop_hover_target(None);
    assert!(press(&mut app, 4).is_empty(), "or once the pointer was elsewhere");
    app.close_popup();
    click(&mut app, Part::System);
    assert!(press(&mut app, 4).is_empty(), "or the popup was closed");
    assert_eq!(open(&app), Some(Popup::System));
    assert_eq!(press(&mut app, 4), ["systemctl poweroff"]);
    assert_eq!((open(&app), app.power_sure), (None, None));
    // Nothing is lost by this one.
    assert_eq!(press(&mut app, 0).len(), 2);
}

/// An xic that notes what it is asked of the session.
#[derive(Default)]
struct Session(crate::services::compositor::CompState, std::rc::Rc<std::cell::RefCell<Vec<crate::services::compositor::SessionAct>>>);

impl crate::services::compositor::Backend for Session {
    fn name(&self) -> &'static str {
        "xic"
    }
    fn fd(&self) -> std::os::fd::RawFd {
        -1
    }
    fn on_readable(&mut self) -> std::io::Result<bool> {
        Ok(false)
    }
    fn state(&self) -> &crate::services::compositor::CompState {
        &self.0
    }
    fn focus_workspace(&self, _: i64) {}
    fn focus_window(&self, _: &str) {}
    fn window_action(&self, _: &str, _: crate::services::compositor::WinAction) {}
    fn session(&self, act: crate::services::compositor::SessionAct) -> bool {
        self.1.borrow_mut().push(act);
        true
    }
}

/// Also when the launcher, which does the same, was not opened yet.
#[test]
fn xic_is_asked_to_lock_and_to_end_the_session_from_the_first_click_on() {
    use crate::services::compositor::SessionAct;
    let mut app = at_the_bar();
    let asked = std::rc::Rc::default();
    app.backend = Some(Box::new(Session(Default::default(), std::rc::Rc::clone(&asked))));
    for i in [0, 1, 1] {
        app.sys_press(Target::SysPower(i), Rect::new(0, 0, 1, 1), 0.0);
    }
    assert_eq!((asked.take(), app.started.len()), (vec![SessionAct::Lock, SessionAct::Quit], 0));
}

#[test]
fn the_launcher_s_power_icons_ask_for_a_second_click_too() {
    let mut app = at_the_bar();
    let at = |k: u32| Rect::new(100 * k, 0, 50, 50);
    let open = |app: &mut AppState| {
        (app.l_out, app.launcher.open) = (Some(0), true);
        app.l_ext.set(1.0);
        app.outs[0].drop_mut(Kind::Launcher).hits = [0u8, 4].map(|i| Hit { area: at(i.into()), track: at(i.into()), target: Target::SysPower(i) }).to_vec();
        app.on_enter(sid(0, Kind::Launcher), 600.0, 10.0);
    };
    let press = |app: &mut AppState, k: u32| {
        app.on_motion(100.0 * k as f64 + 20.0, 20.0);
        app.on_press(true);
        app.on_release();
        (app.launcher.open, app.started.len())
    };
    open(&mut app);
    assert_eq!(press(&mut app, 4), (true, 0));
    app.on_motion(600.0, 10.0);
    assert_eq!(press(&mut app, 4), (true, 0), "the pointer was elsewhere");
    app.launcher_close();
    open(&mut app);
    assert_eq!(press(&mut app, 4), (true, 0), "it was closed");
    assert_eq!(press(&mut app, 4), (false, 1));
    assert_eq!(app.started[0].last().unwrap(), "systemctl poweroff");
    open(&mut app);
    assert_eq!(press(&mut app, 0), (false, 2), "nothing is lost by this one");
}

/// The launcher open on the first monitor, with rows of 40 under each other.
fn at_the_launcher(pinned: usize) -> AppState {
    let mut app = at_the_bar();
    (app.outs[0].geom_w, app.outs[0].geom_h) = (1920, 1080);
    (app.l_out, app.launcher.open) = (Some(0), true);
    app.launcher.rows = (0..9).map(|i| crate::launcher::Row { title: i.to_string(), sub: String::new(), icon: String::new(), hl: Vec::new(), action: crate::launcher::Action::App(i) }).collect();
    grown(&mut app, pinned);
    let row = |i: u16| {
        let at = Rect::new(0, 40 * i as u32, 600, 40);
        Hit { area: at, track: at, target: Target::LauncherRow(i) }
    };
    app.outs[0].drop_mut(Kind::Launcher).hits = (0..9).map(row).collect();
    app
}

/// As high as with so many apps pinned.
fn grown(app: &mut AppState, pinned: usize) -> i32 {
    let g = crate::launcher::view::Geom::for_screen(app.outs[0].screen(), &app.panels, pinned);
    app.outs[0].launcher_geom = Some(g);
    g.stand.origin((app.outs[0].screen_w as i32, app.outs[0].screen().1 as i32)).1
}

#[test]
fn a_row_that_comes_under_a_resting_pointer_is_not_selected() {
    let mut app = at_the_launcher(0);
    app.on_enter(sid(0, Kind::Launcher), 300.0, 100.0);
    app.on_motion(300.0, 100.0);
    assert_eq!(app.launcher.sel, 0, "it opened there");
    app.on_motion(300.0, 140.0);
    assert_eq!(app.launcher.sel, 3);
    // The first app is pinned: the launcher begins higher up, and the
    // compositor says where in it the pointer is now.
    app.launcher.sel = 0;
    let up = grown(&mut app, 0) - grown(&mut app, 1);
    assert!(up > 30);
    app.on_motion(300.0, 140.0 + up as f64);
    assert_eq!(app.launcher.sel, 0);
    // It is moved again, a little at a time.
    (1..=4).for_each(|k| app.on_motion(300.0 + k as f64, 140.0 + up as f64));
    assert_eq!(app.launcher.sel, (140 + up as usize) / 40);
}

#[test]
fn escape_closes_an_app_s_menu_before_the_launcher() {
    let mut app = at_the_launcher(0);
    let menu = crate::app::menu::Menu { widget: Kind::Dock, tray: false, picker: false, out: 0, x: 0, y: 0, out_of: 0 };
    app.menu = Some(menu);
    app.on_key(Key::Escape);
    assert!(app.menu.is_none() && app.launcher.open);
    app.menu = Some(menu);
    app.on_key(Key::Down);
    assert!(app.menu.is_none() && app.launcher.sel == 1, "any other key is the launcher's as well");
    app.on_key(Key::Escape);
    assert!(!app.launcher.open);
}

#[test]
fn a_search_ends_as_its_popup_goes_over_to_another() {
    let mut app = at_the_bar();
    app.sys_worker = Some(SysWorker::nobody().0);
    app.sys_snap.bt_on = Some(true);
    point(&mut app, Part::Bluetooth);
    app.toggle_search();
    point(&mut app, Part::Bluetooth);
    assert!(app.adding.is_some());
    point(&mut app, Part::Sound);
    assert!(app.adding.is_none());
}

#[test]
fn a_game_and_another_monitors_bar_let_go_of_a_popup() {
    let mut app = at_the_bar();
    click(&mut app, Part::System);
    away(&mut app);
    app.model.comp.fullscreen = true;
    app.step_popups(0.0);
    app.update_open();
    assert_eq!(open(&app), None);
    // One opened beside the game stays.
    click(&mut app, Part::System);
    away(&mut app);
    app.step_popups(0.0);
    app.update_open();
    assert_eq!(open(&app), Some(Popup::System));
    app.model.comp.fullscreen = false;
    app.step_popups(0.0);
    app.on_leave(Some(sid(0, Kind::Bar)));
    app.on_enter(sid(1, Kind::Bar), 900.0, N::BUMP_H as f64 - 2.0);
    assert_eq!(app.popups.pinned(), None);
}

#[test]
fn nothing_opens_on_top_of_a_popup_that_stays() {
    let mut app = at_the_bar();
    let at = |left, right| Geom::span(left, right, 16);
    app.outs[0].drop_mut(Kind::Sys).geom = at(1300, 1700);
    app.outs[0].drop_mut(Kind::Cal).geom = at(800, 1200);
    click(&mut app, Part::Net);
    assert!(!app.popup_in_the_way(Kind::Cal), "beside it");
    app.outs[0].drop_mut(Kind::Cal).geom = at(1000, 1400);
    assert!(app.popup_in_the_way(Kind::Cal));
    app.unpin_popup();
    assert!(!app.popup_in_the_way(Kind::Cal), "one that goes makes way");
}

#[test]
fn the_volume_is_set_in_its_popup() {
    let mut app = at_the_bar();
    app.model.set_volume(0.2, true);
    app.sys_press(Target::SysMute, Rect::new(0, 0, 1, 1), 0.0);
    assert!(!app.model.muted);
    app.sys_press(Target::SysVolume, Rect::new(100, 0, 200, 6), 200.0);
    assert!(app.drag.is_some_and(|d| d.target == Target::SysVolume && d.dragged));
    app.on_release();
    assert!(!app.model.muted, "letting go of it is no click on it");
}

#[test]
fn what_the_bars_show_is_asked_for_and_no_more() {
    let mut app = two_monitors(STYLE_NOTCH, 0);
    assert_eq!(app.bar_topics(), Topics::NONE, "closed");
    app.on_enter(sid(1, Kind::Bar), 900.0, N::BUMP_H as f64 - 2.0);
    assert_eq!(app.bar_topics(), Topics::NET | Topics::BLUETOOTH, "open");
    let mut app = two_monitors(STYLE_FULL, 0);
    let mut parts = app.bar_prefs.of("A").arranged();
    parts.change(Part::Bluetooth, |s| s.shown = false);
    app.bar_prefs.monitors.get_mut("A").unwrap().parts = Some(parts);
    assert_eq!(app.bar_topics(), Topics::NET);
}

#[test]
fn the_bars_own_menu_has_the_place_of_what_hangs_there() {
    let mut app = at_the_bar();
    point(&mut app, Part::Net);
    assert_eq!(open(&app), Some(Popup::Net));
    app.show_menu(menu::Menu { widget: Kind::Bar, tray: false, picker: false, out: 0, x: 0, y: 0, out_of: 0 });
    assert_eq!(open(&app), None, "though the pointer is there, and at once");
    assert!(app.sys_hold_until.is_none());
    assert!(app.bar_wants, "the bar stays under its menu");
    app.close_menu();
    point(&mut app, Part::Sound);
    assert_eq!(open(&app), Some(Popup::Sound));
    // One that was pinned is there for longer than a menu.
    click(&mut app, Part::Sound);
    app.show_menu(menu::Menu { widget: Kind::Bar, tray: false, picker: false, out: 0, x: 0, y: 0, out_of: 0 });
    assert_eq!(open(&app), Some(Popup::Sound));
}
