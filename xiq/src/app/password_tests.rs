use super::*;
use crate::services::sys::SysWorker;
use crate::ui::render::fb::Rect;

const PANEL: u32 = 0;

fn net(ssid: &str, needs: Needs) -> Net {
    Net { ssid: ssid.into(), signal: 50, needs, ..Default::default() }
}

/// The panel open under the pointer, with a network that is known, one that
/// wants a password and one that wants more; and what the worker, which is
/// nobody's, is asked for.
fn at_the_hotel() -> (AppState, impl FnMut() -> Option<(u32, String, String)>) {
    let mut app = AppState { runner: None, ..Default::default() };
    let (worker, asked) = SysWorker::nobody();
    app.sys_worker = Some(worker);
    app.sys_snap.wifi_on = true;
    app.sys_snap.nets = vec![net("Home", Needs::Nothing), net("Hotel", Needs::Password { least: 8 }), net("Office", Needs::More)];
    app.show_popup(Part::Net);
    app.on_enter(sid(PANEL as usize, Kind::Sys), 10.0, 10.0);
    assert_eq!(app.sys_ext.target(), 1.0);
    (app, asked)
}

fn click(app: &mut AppState, target: Target) {
    app.sys_press(target, Rect::new(0, 0, 1, 1), 0.0);
}

fn key(app: &mut AppState, keys: &[Key]) {
    keys.iter().for_each(|k| app.on_key(k.clone()));
}

fn text(typed: &str) -> Vec<Key> {
    typed.chars().map(|c| Key::Text(c.into())).collect()
}

/// The field of the hotel, with the keyboard.
fn asked_for() -> (AppState, impl FnMut() -> Option<(u32, String, String)>) {
    let (mut app, asked) = at_the_hotel();
    click(&mut app, Target::SysNet(1));
    assert!(app.password_wants_keys());
    app.keyboard_entered(Some(sid(0, Kind::Sys)));
    (app, asked)
}

fn says(app: &AppState) -> Option<(usize, &str)> {
    app.password.as_ref().map(|p| (p.shown().typed, p.shown().says))
}

/// As the hold after the pointer left is over.
fn time_passes(app: &mut AppState) {
    (app.sys_hold_until, app.latch_until) = (None, None);
    app.update_open();
}

#[test]
fn a_known_network_is_connected_to_and_a_new_one_asks_for_its_password() {
    let (mut app, mut asked) = at_the_hotel();
    click(&mut app, Target::SysNet(0));
    assert_eq!((asked(), says(&app)), (Some((0, "Home".into(), String::new())), None));
    click(&mut app, Target::SysNet(1));
    assert_eq!((asked(), says(&app)), (None, Some((0, "password"))));
    click(&mut app, Target::SysNetBack);
    assert_eq!(says(&app), None);
}

#[test]
fn what_is_typed_is_sent_once_it_can_be_the_password() {
    let (mut app, mut asked) = asked_for();
    key(&mut app, &text("secretx"));
    key(&mut app, &[Key::Enter]);
    assert_eq!(asked(), None, "too short");
    key(&mut app, &[Key::Backspace, Key::Text("s".into()), Key::Text(" ".into()), Key::Enter]);
    assert_eq!(asked(), Some((1, "Hotel".into(), "secrets ".into())));
    assert_eq!(says(&app), Some((0, "connecting\u{2026}")));
    assert!(!app.password_wants_keys(), "the keyboard is given back");
    key(&mut app, &[Key::Enter]);
    assert_eq!(asked(), None, "once");
    assert_eq!(app.password_joined(1, Attempt::Connected), None);
    assert_eq!(says(&app), None);
}

#[test]
fn the_button_does_what_enter_does() {
    let (mut app, mut asked) = asked_for();
    key(&mut app, &text("12345678"));
    click(&mut app, Target::SysNetJoin);
    assert!(asked().is_some_and(|a| a.2 == "12345678"));
}

#[test]
fn a_wrong_password_is_asked_for_again() {
    let (mut app, mut asked) = asked_for();
    key(&mut app, &text("12345678"));
    key(&mut app, &[Key::Enter]);
    assert_eq!(asked().unwrap().0, 1);
    assert_eq!(app.password_joined(7, Attempt::Connected), None, "another attempt's end");
    assert_eq!(says(&app), Some((0, "connecting\u{2026}")));
    assert_eq!(app.password_joined(1, Attempt::WrongPassword), None);
    assert_eq!(says(&app), Some((0, "wrong password, try again")));
    assert!(app.password_wants_keys());
    key(&mut app, &text("87654321"));
    key(&mut app, &[Key::Enter]);
    assert_eq!(asked().unwrap(), (2, "Hotel".into(), "87654321".into()));
}

/// The user works in something else by then: no keyboard is taken.
#[test]
fn what_goes_wrong_after_the_panel_closed_is_only_told() {
    let (mut app, _asked) = asked_for();
    key(&mut app, &text("12345678"));
    key(&mut app, &[Key::Enter]);
    app.on_leave(Some(sid(0, Kind::Sys)));
    time_passes(&mut app);
    assert_eq!(app.sys_ext.target(), 0.0, "it closes though it still connects");
    assert_eq!(app.password_joined(1, Attempt::WrongPassword).as_deref(), Some("Not connected to Hotel: the password is wrong"));
    assert!(says(&app).is_none() && !app.password_wants_keys());
}

#[test]
fn the_panel_stays_for_a_password_that_is_begun_and_not_for_an_empty_field() {
    let (mut app, _asked) = asked_for();
    key(&mut app, &text("1"));
    app.on_leave(Some(sid(0, Kind::Sys)));
    time_passes(&mut app);
    assert_eq!((app.sys_ext.target(), says(&app)), (1.0, Some((1, "password"))));
    key(&mut app, &[Key::Escape]);
    assert_eq!((app.sys_ext.target(), says(&app)), (0.0, None), "given up");
    let (mut app, _asked) = asked_for();
    app.on_leave(Some(sid(0, Kind::Sys)));
    time_passes(&mut app);
    assert_eq!((app.sys_ext.target(), says(&app)), (0.0, None));
}

#[test]
fn accepts_keys_only_while_the_panel_has_the_keyboard() {
    let (mut app, _asked) = asked_for();
    key(&mut app, &text("12"));
    assert_eq!(says(&app).unwrap().0, 2);
}

#[test]
fn rejects_keys_meant_for_something_else() {
    let (mut app, _asked) = at_the_hotel();
    click(&mut app, Target::SysNet(1));
    key(&mut app, &text("12"));
    assert_eq!(says(&app).unwrap().0, 0, "the keyboard has not come yet");
    app.keyboard_entered(Some(sid(0, Kind::Launcher)));
    key(&mut app, &text("12"));
    assert_eq!(says(&app).unwrap().0, 0);
}

/// As the launcher or the lock over it takes the keyboard.
#[test]
fn it_is_given_up_when_something_else_gets_the_keyboard() {
    let (mut app, _asked) = asked_for();
    key(&mut app, &text("12345678"));
    app.keyboard_left();
    assert_eq!(says(&app), None);
}

/// A refusal can be faster than the word that the keyboard went.
#[test]
fn giving_the_keyboard_back_is_not_taken_for_losing_it() {
    let (mut app, _asked) = asked_for();
    key(&mut app, &text("12345678"));
    key(&mut app, &[Key::Enter]);
    app.sys_gives_keys = true; // (the frame that gave it back was drawn)
    app.password_joined(1, Attempt::Failed);
    app.keyboard_left();
    assert_eq!(says(&app), Some((0, "could not connect, try again")));
    app.keyboard_entered(Some(sid(0, Kind::Sys)));
    app.keyboard_left();
    assert_eq!(says(&app), None, "but this is");
}

#[test]
fn a_network_that_wants_more_says_so_and_takes_no_keys() {
    let (mut app, mut asked) = at_the_hotel();
    click(&mut app, Target::SysNet(2));
    assert!(says(&app).unwrap().1.contains("nmtui"));
    assert!(!app.password_wants_keys() && asked().is_none());
}

/// Clicked on a desktop widget, with the panel closed.
fn on_a_widget(network: u8) -> AppState {
    let (mut app, _asked) = at_the_hotel();
    app.on_leave(Some(sid(0, Kind::Sys)));
    time_passes(&mut app);
    app.net_page = 1;
    app.on_enter(sid(0, Kind::W(W::Net)), 10.0, 10.0);
    assert_eq!(app.sys_ext.target(), 0.0);
    click(&mut app, Target::SysNet(network));
    app
}

#[test]
fn a_network_clicked_on_a_widget_opens_the_panel_for_its_password() {
    let mut app = on_a_widget(1);
    assert!(app.sys_ext.target() == 1.0 && app.password_wants_keys());
    assert_eq!((app.net_page, app.password.as_ref().unwrap().shown().row), (0, 1), "among those the widget shows");
    app.on_leave(Some(sid(0, Kind::W(W::Net))));
    time_passes(&mut app);
    assert!(app.password_wants_keys(), "on the way to the panel, or typing right away");
}

#[test]
fn what_only_says_something_goes_with_the_pointer() {
    let mut app = on_a_widget(2);
    assert_eq!(app.sys_ext.target(), 1.0);
    app.on_leave(Some(sid(0, Kind::W(W::Net))));
    time_passes(&mut app);
    assert_eq!((app.sys_ext.target(), says(&app)), (0.0, None));
}

#[test]
fn switching_wifi_off_takes_the_field_away() {
    let (mut app, _asked) = asked_for();
    click(&mut app, Target::SysWifi);
    assert_eq!(says(&app), None);
}

#[test]
fn the_other_networks_come_a_few_at_a_time_and_then_the_first_again() {
    let (mut app, _asked) = at_the_hotel();
    app.sys_snap.nets = (0..9).map(|i| net(&i.to_string(), Needs::Nothing)).collect();
    let pages: Vec<_> = (0..4)
        .map(|_| {
            click(&mut app, Target::SysMoreNets);
            app.net_page
        })
        .collect();
    assert_eq!(pages, [1, 2, 0, 1]);
    app.sys_snap.nets[5].needs = Needs::Password { least: 8 };
    click(&mut app, Target::SysNet(5));
    assert_eq!(app.password.as_ref().unwrap().shown().row, 1, "of those shown");
}
