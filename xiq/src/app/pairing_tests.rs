use super::*;
use crate::bar::parts::Part;
use crate::services::sys::{Snapshot, SysWorker};
use crate::ui::render::fb::Rect;

type Told = Option<(u32, String, String)>;

fn told(number: u32, what: &str, with: &str) -> Told {
    Some((number, what.into(), with.into()))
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

/// As the hold after the pointer left is over.
fn time_passes(app: &mut AppState) {
    (app.sys_hold_until, app.latch_until) = (None, None);
    app.update_open();
}

fn leave(app: &mut AppState) {
    app.on_leave(Some(sid(0, Kind::Sys)));
    time_passes(app);
}

fn devices(names: &[&str]) -> Vec<Found> {
    names.iter().map(|n| Found { mac: format!("{n}:{n}"), name: n.to_string() }).collect()
}

/// The panel open under the pointer, searching, with two devices found; and
/// what the worker, which is nobody's, is asked for.
fn searching() -> (AppState, impl FnMut() -> Told) {
    let mut app = AppState { runner: None, ..Default::default() };
    let (worker, mut asked) = SysWorker::nobody();
    app.sys_worker = Some(worker);
    app.sys_snap.bt_on = Some(true);
    app.show_popup(Part::Bluetooth);
    app.on_enter(sid(0, Kind::Sys), 10.0, 10.0);
    click(&mut app, Target::SysBtSearch);
    assert_eq!(asked(), told(0, "search", "true"));
    app.sys_snap.found = devices(&["Phone", "Keyboard"]);
    (app, asked)
}

/// With the phone, the first of them, clicked.
fn pairing() -> (AppState, impl FnMut() -> Told) {
    let (mut app, mut asked) = searching();
    click(&mut app, Target::SysBtFound(0));
    assert_eq!(asked(), told(1, "pair", "Phone:Phone"));
    assert!(matches!(field(&app), Some(Field::Says("pairing\u{2026}"))));
    (app, asked)
}

fn field(app: &AppState) -> Option<Field<'_>> {
    Some(app.adding.as_ref()?.shown().pairing?.field)
}

/// A snapshot in which that is asked for the first attempt.
fn asks(app: &mut AppState, turn: u32, code: Code) {
    app.sys_snap.asked = Some(Asked { attempt: 1, turn, code });
    assert_eq!(app.pairing_told(), None);
}

fn ends(app: &mut AppState, how: Paired) -> Option<String> {
    (app.sys_snap.asked, app.sys_snap.paired) = (None, Some((1, how)));
    app.pairing_told()
}

#[test]
fn a_search_goes_on_until_it_is_ended_or_nobody_sees_it() {
    let (mut app, mut asked) = searching();
    click(&mut app, Target::SysBtSearch);
    assert_eq!((asked(), app.adding.is_none()), (told(0, "search", "false"), true));
    let (mut app, mut asked) = searching();
    leave(&mut app);
    assert_eq!((app.sys_ext.target(), asked()), (0.0, None), "still rolling up");
    app.sys_ext.set(0.0);
    app.step_sys(0.01);
    assert_eq!((asked(), app.adding.is_none()), (told(0, "search", "false"), true));
    let (mut app, mut asked) = searching();
    click(&mut app, Target::SysBt);
    assert_eq!((asked(), app.adding.is_none()), (told(0, "search", "false"), true), "Bluetooth is switched off");
    click(&mut app, Target::SysBtSearch);
    assert_eq!((asked(), app.adding.is_none()), (None, true));
}

#[test]
fn a_code_that_is_the_same_is_said_to_be() {
    let (mut app, mut asked) = pairing();
    asks(&mut app, 5, Code::Compare("004213".into()));
    assert_eq!(field(&app), Some(Field::Compare("004213")));
    assert!(!app.sys_wants_keys(), "there is nothing to type");
    click(&mut app, Target::SysBtYes);
    assert_eq!(asked(), told(5, "answer", "Same"));
    app.pairing_told();
    assert_eq!(field(&app), Some(Field::Says("accept it there too")), "an old snapshot does not ask again");
    assert_eq!(ends(&mut app, Paired::Yes), None);
    assert_eq!((asked(), app.adding.is_none()), (told(0, "search", "false"), true), "it is among the paired ones");
}

#[test]
fn a_code_that_is_another_is_refused() {
    let (mut app, mut asked) = pairing();
    asks(&mut app, 5, Code::Compare("004213".into()));
    click(&mut app, Target::SysBtNo);
    assert_eq!(asked(), told(5, "answer", "No"));
    assert_eq!(ends(&mut app, Paired::Refused), None);
    assert_eq!(field(&app), Some(Field::Says("wrong code, or it refused")));
    click(&mut app, Target::SysBtBack);
    assert_eq!((field(&app), asked()), (None, None), "there is nothing to stop any more");
    click(&mut app, Target::SysBtFound(1));
    assert_eq!(asked(), told(2, "pair", "Keyboard:Keyboard"));
}

#[test]
fn a_code_for_the_device_is_shown_until_it_is_typed_there() {
    let (mut app, mut asked) = pairing();
    for (turn, typed) in [(1, 0), (2, 3)] {
        asks(&mut app, turn, Code::Type { code: "004213".into(), typed });
        assert_eq!(field(&app), Some(Field::Type { code: "004213", typed }));
    }
    click(&mut app, Target::SysBtYes);
    assert_eq!((asked(), app.sys_wants_keys()), (None, false), "nothing waits for an answer here");
}

#[test]
fn a_code_the_device_shows_is_typed_here() {
    let (mut app, mut asked) = pairing();
    asks(&mut app, 1, Code::Enter { digits: true });
    assert!(app.sys_wants_keys());
    app.keyboard_entered(Some(sid(0, Kind::Sys)));
    key(&mut app, &text("00a42 1"));
    key(&mut app, &[Key::Enter]);
    assert_eq!(asked(), None, "it has six digits");
    key(&mut app, &text("39"));
    assert_eq!(field(&app), Some(Field::Enter { typed: "004213", says: "the code it shows", ready: true }), "and no more");
    key(&mut app, &[Key::Enter]);
    assert_eq!(asked(), told(1, "answer", "Entered(\"004213\")"));
    assert!(!app.sys_wants_keys(), "the keyboard is given back");
    asks(&mut app, 2, Code::Enter { digits: false });
    key(&mut app, &text("a0"));
    key(&mut app, &[Key::Backspace]);
    click(&mut app, Target::SysBtYes);
    assert_eq!(asked(), told(2, "answer", "Entered(\"a\")"));
}

#[test]
fn accepts_keys_only_for_a_code_that_is_to_be_typed_here() {
    let (mut app, mut asked) = pairing();
    app.keyboard_entered(Some(sid(0, Kind::Sys)));
    key(&mut app, &text("12"));
    asks(&mut app, 1, Code::Enter { digits: true });
    assert!(matches!(field(&app), Some(Field::Enter { typed: "", .. })));
    key(&mut app, &[Key::Escape]);
    assert_eq!((asked(), field(&app)), (told(0, "stop pairing", ""), None));
    assert!(app.adding.is_some(), "the search goes on");
}

/// As the launcher or the lock over it takes the keyboard.
#[test]
fn typing_a_code_is_given_up_when_something_else_gets_the_keyboard() {
    let (mut app, mut asked) = pairing();
    asks(&mut app, 1, Code::Enter { digits: true });
    app.keyboard_entered(Some(sid(0, Kind::Sys)));
    app.keyboard_left();
    assert_eq!((asked(), field(&app)), (told(0, "stop pairing", ""), None));
}

/// The user turns to the device, and is asked for its code any moment.
#[test]
fn the_panel_stays_while_a_device_is_being_paired() {
    let (mut app, _asked) = pairing();
    leave(&mut app);
    asks(&mut app, 1, Code::Compare("004213".into()));
    time_passes(&mut app);
    assert_eq!((app.sys_ext.target(), field(&app)), (1.0, Some(Field::Compare("004213"))));
    let note = ends(&mut app, Paired::NoAnswer);
    assert_eq!((app.sys_ext.target(), note.as_deref()), (0.0, Some("Not paired with Phone: no answer, is it in pairing mode?")));
}

#[test]
fn only_one_device_is_paired_at_a_time_and_a_click_gives_it_up() {
    let (mut app, mut asked) = pairing();
    click(&mut app, Target::SysBtFound(1));
    assert_eq!(asked(), None);
    click(&mut app, Target::SysBtBack);
    assert_eq!((asked(), field(&app)), (told(0, "stop pairing", ""), None));
    assert_eq!(ends(&mut app, Paired::Failed), None, "nobody waits for it any more");
    assert_eq!(field(&app), None);
}

#[test]
fn what_another_attempt_was_asked_or_came_to_is_not_taken_for_this_one() {
    let (mut app, _asked) = pairing();
    app.sys_snap.asked = Some(Asked { attempt: 7, turn: 9, code: Code::Enter { digits: true } });
    app.sys_snap.paired = Some((7, Paired::Yes));
    assert_eq!(app.pairing_told(), None);
    assert_eq!(field(&app), Some(Field::Says("pairing\u{2026}")));
}

#[test]
fn it_ends_when_bluetooth_does() {
    let (mut app, mut asked) = pairing();
    app.sys_snap = Snapshot::default();
    assert_eq!(app.pairing_told(), None);
    assert_eq!((asked(), asked()), (told(0, "stop pairing", ""), told(0, "search", "false")));
    assert_eq!(app.sys_ext.target(), 1.0, "the pointer is still there");
}

/// Only one of them can have the keyboard.
#[test]
fn a_password_and_a_code_are_not_asked_for_at_once() {
    use crate::services::sys::{Needs, Net};
    let (mut app, mut asked) = pairing();
    app.sys_snap.nets = vec![Net { ssid: "Hotel".into(), needs: Needs::Password { least: 8 }, ..Default::default() }];
    // (On a widget: the popup that opens is another one.)
    click(&mut app, Target::SysNet(0));
    assert_eq!((asked(), field(&app)), (told(0, "stop pairing", ""), None));
    assert_eq!(asked(), told(0, "search", "false"));
    assert!(app.password_wants_keys() && !app.pairing_wants_keys());
    app.show_popup(Part::Bluetooth);
    assert!(!app.sys_wants_keys() && app.password.is_none(), "nor is it out of sight");
}

#[test]
fn the_other_devices_come_a_few_at_a_time_and_are_paired_where_they_are() {
    let (mut app, _asked) = searching();
    app.sys_snap.found = devices(&["a", "b", "c", "d", "e", "f"]);
    click(&mut app, Target::SysBtMore);
    assert_eq!(app.adding.as_ref().unwrap().shown().page, 1);
    click(&mut app, Target::SysBtFound(3));
    let shown = app.adding.as_ref().unwrap().shown().pairing.unwrap();
    assert_eq!((shown.name, shown.row), ("d", 1), "c is the first of the last four");
    click(&mut app, Target::SysBtBack);
    click(&mut app, Target::SysBtMore);
    assert_eq!(app.adding.as_ref().unwrap().shown().page, 0);
}

#[test]
fn found_devices_are_the_nearest_first_but_stay_under_the_pointer() {
    let (old, new) = (devices(&["Phone", "Keyboard"]), devices(&["Mouse", "Keyboard"]));
    assert_eq!(settled(&old, new.clone(), false), new);
    assert_eq!(settled(&old, new, true), devices(&["Phone", "Keyboard", "Mouse"]));
}
