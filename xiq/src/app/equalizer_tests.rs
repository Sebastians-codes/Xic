use super::*;
use crate::app::input::tests::two_monitors;
use crate::bar::parts::Part;
use crate::config::SCROLL_STEP;
use crate::services::eq::FLAT;
use crate::services::sys::AudioDev;

const PLOT: Rect = Rect::new(100, 100, 300, 200);

/// The sound popup is open for speakers, and there is a headset.
fn listening() -> AppState {
    let mut app = two_monitors(STYLE_FULL, 0);
    let device = |name: &str| AudioDev { name: name.into(), label: name.into() };
    app.sys_snap.sinks = vec![device("speakers"), device("headset")];
    app.sys_snap.sink = "speakers".into();
    app.on_enter(sid(0, Kind::Sys), 10.0, 10.0);
    app.popup_press(Part::Sound);
    app.step_eq(0.0);
    app.sys_ext.set(1.0);
    app
}

fn press(app: &mut AppState, act: EqAct, at: (f64, f64)) {
    if let Some(p) = app.pointer.as_mut() {
        (p.x, p.y) = at;
    }
    app.sys_press(act.into(), PLOT, at.0);
    app.step_eq(0.0);
}

fn click(app: &mut AppState, act: EqAct) {
    press(app, act, (0.0, 0.0));
    app.on_release();
}

/// Whether it is on, and which curve.
fn plays(app: &AppState, output: &str) -> (bool, String) {
    let (on, curve) = app.eq.kept.of(output);
    (on, curve.name)
}

fn names(app: &AppState) -> Vec<&str> {
    app.eq.cards.iter().map(|c| c.name.as_str()).collect()
}

/// Where the band is on the graph.
fn handle(app: &AppState, i: usize) -> (f64, f64) {
    let (x, y) = panel::handle(PLOT, app.eq.curve.bands[i]);
    (x.into(), y.into())
}

#[test]
fn a_curve_is_picked_for_the_output_that_plays_and_for_no_other() {
    let mut app = listening();
    assert!(!app.eq.view().unwrap().on);
    click(&mut app, EqAct::Pick(17));
    assert_eq!((plays(&app, "speakers"), plays(&app, "headset").0), ((true, "Vocals".into()), false));
    assert!(app.eq.is_active(), "what is drawn turns into it");
    app.sys_press(Target::SysSink(1), PLOT, 0.0);
    app.step_eq(0.0);
    assert!(!app.eq.view().unwrap().on, "the headset's is shown");
    click(&mut app, EqAct::On);
    assert!(plays(&app, "headset").0);
    click(&mut app, EqAct::On);
    assert!(!plays(&app, "headset").0 && plays(&app, "speakers").0);
}

#[test]
fn there_is_none_without_an_output() {
    let mut app = listening();
    app.sys_snap.sink.clear();
    app.step_eq(0.0);
    assert!(app.eq.view().is_none());
}

#[test]
fn a_new_curve_is_drawn_by_pulling_at_its_bands() {
    let mut app = listening();
    click(&mut app, EqAct::New);
    assert_eq!(plays(&app, "speakers"), (true, "My curve".into()));
    // Beside the handle: what is pulled at does not jump to the pointer.
    let (x, y) = handle(&app, 3);
    press(&mut app, EqAct::Graph, (x + 4.0, y - 3.0));
    assert_eq!(app.eq.curve.bands, FLAT);
    app.on_motion(x + 4.0, y - 3.0 - 40.0);
    let band = app.eq.curve.bands[3];
    assert!((band.db - 6.0).abs() < 0.01 && band.hz == FLAT[3].hz, "{band:?}");
    app.on_motion(x + 12.0, y - 43.0);
    assert_eq!(app.eq.curve.bands[3].hz, FLAT[3].hz, "a hand is never quite straight");
    app.on_motion(x + 44.0, y - 43.0);
    assert!(app.eq.curve.bands[3].hz > 1200.0);
    app.on_motion(x + 4.0, y - 4.0);
    assert_eq!(app.eq.curve.bands[3].db, 0.0, "flat holds it a little");
    app.on_motion(x + 4.0, -900.0);
    assert_eq!(app.eq.curve.bands[3].db, eq::DB);
    app.on_release();
    app.on_motion(x, y);
    assert_eq!(app.eq.curve.bands[3].db, eq::DB, "let go of");
    assert_eq!(app.eq.curve.bands[..3], FLAT[..3]);
    click(&mut app, EqAct::Done);
    assert_eq!((app.eq.editing(), names(&app)[0]), (false, "My curve"));
    assert_eq!(plays(&app, "speakers"), (true, "My curve".into()));
}

#[test]
fn a_curve_of_xiqs_is_copied_to_be_changed_and_nothing_stays_of_one_that_was_not() {
    let mut app = listening();
    click(&mut app, EqAct::Pick(13));
    click(&mut app, EqAct::On);
    let before = names(&app).len();
    for act in [EqAct::Edit, EqAct::New] {
        click(&mut app, act);
        assert!(app.eq.editing() && app.eq.curve.own());
        click(&mut app, EqAct::Done);
        assert_eq!((plays(&app, "speakers"), names(&app).len()), ((false, "Bass boost".into()), before), "{act:?}");
    }
    click(&mut app, EqAct::Edit);
    click(&mut app, EqAct::Flat);
    click(&mut app, EqAct::Done);
    assert_eq!(plays(&app, "speakers"), (true, "Bass boost 2".into()));
    assert_ne!(app.eq.kept.curve(13).unwrap().bands, FLAT);
    // One of the user's own is changed itself.
    click(&mut app, EqAct::Edit);
    click(&mut app, EqAct::Done);
    assert_eq!((names(&app).len(), names(&app)[0]), (before + 1, "Bass boost 2"));
}

#[test]
fn the_wheel_and_the_slider_make_a_band_wider_and_a_right_click_flat() {
    let mut app = listening();
    click(&mut app, EqAct::Pick(13));
    click(&mut app, EqAct::Edit);
    let at = handle(&app, 1);
    app.outs[0].drop_mut(Kind::Sys).hits = vec![Hit { area: PLOT, track: PLOT, target: EqAct::Graph.into() }];
    app.on_motion(at.0, at.1);
    assert_eq!(app.eq.editing.as_ref().unwrap().over, Some(1));
    let (first, q, beside) = (app.eq.curve.bands[0], app.eq.curve.bands[1].q, app.eq.curve.bands[5].q);
    app.on_scroll(-SCROLL_STEP);
    assert!(app.eq.curve.bands[1].q < q, "up makes it wider");
    // One that was pulled at has no hold on the wheel once it is let go of.
    let other = handle(&app, 5);
    app.on_motion(other.0, other.1);
    app.on_press(true);
    app.on_release();
    app.on_motion(at.0, at.1);
    app.on_scroll(SCROLL_STEP);
    assert!((app.eq.curve.bands[1].q - q).abs() < 1e-4 && app.eq.curve.bands[5].q == beside);
    assert_eq!(app.eq.editing.as_ref().unwrap().picked, 1);
    app.on_press(false);
    assert_eq!(app.eq.curve.bands[1].db, 0.0);
    assert_eq!(app.eq.curve.bands[0], first, "of that one alone");
    press(&mut app, EqAct::Width, (PLOT.right() as f64, 0.0));
    assert!((app.eq.curve.bands[1].q - eq::Q.0).abs() < 1e-3);
    app.on_motion(PLOT.x as f64, 0.0);
    assert!((app.eq.curve.bands[1].q - eq::Q.1).abs() < 1e-3);
    app.on_release();
    assert!(app.drag.is_none());
}

/// Escape gives up the name first, then ends the changing, then the popup.
#[test]
fn a_name_is_typed_and_escape_goes_back_a_step_at_a_time() {
    let mut app = listening();
    click(&mut app, EqAct::New);
    assert_eq!(app.popup_keys(), popups::Keys::Beside);
    click(&mut app, EqAct::Name);
    assert_eq!(app.popup_keys(), popups::Keys::All);
    app.keyboard_entered(Some(sid(0, Kind::Sys)));
    app.on_key(Key::Text("Night".into()));
    app.on_key(Key::BackAll);
    app.on_key(Key::Text("Late night".into()));
    app.on_key(Key::Text("far too long for it".into()));
    app.on_key(Key::Enter);
    assert_eq!((plays(&app, "speakers").1.as_str(), app.eq.naming()), ("Late night", false));
    click(&mut app, EqAct::Name);
    app.on_key(Key::Backspace);
    app.on_key(Key::Escape);
    assert_eq!((plays(&app, "speakers").1.as_str(), app.eq.editing()), ("Late night", true));
    app.on_key(Key::Escape);
    assert!(!app.eq.editing() && app.popup_open(Popup::Sound));
    app.on_key(Key::Escape);
    assert!(!app.popup_open(Popup::Sound));
    assert_eq!(names(&app)[0], "Late night");
}

#[test]
fn what_is_typed_takes_the_place_of_a_name_that_was_only_just_clicked() {
    let mut app = listening();
    click(&mut app, EqAct::New);
    app.keyboard_entered(Some(sid(0, Kind::Sys)));
    let mut typed = |clicks: usize, keys: &[Key]| {
        (0..clicks).for_each(|_| click(&mut app, EqAct::Name));
        keys.iter().for_each(|key| app.on_key(key.clone()));
        app.on_key(Key::Enter);
        plays(&app, "speakers").1
    };
    assert_eq!(typed(1, &[Key::Text("N".into()), Key::Text("ight".into())]), "Night");
    assert_eq!(typed(1, &[]), "Night", "left as it is");
    assert_eq!(typed(2, &[Key::Text("s".into())]), "Nights", "a second click is for a letter");
    assert_eq!(typed(1, &[Key::Backspace, Key::Text("Day".into())]), "Day");
}

#[test]
fn deleting_takes_two_clicks_with_nothing_between_them() {
    let mut app = listening();
    click(&mut app, EqAct::Pick(19));
    let before = names(&app).len();
    click(&mut app, EqAct::Edit);
    click(&mut app, EqAct::Delete);
    app.set_drop_hover_target(Some(EqAct::Graph.into()));
    app.set_drop_hover_target(Some(EqAct::Delete.into()));
    click(&mut app, EqAct::Delete);
    assert!(app.eq.editing(), "it asks anew");
    click(&mut app, EqAct::Delete);
    assert!(!app.eq.editing());
    assert_eq!(plays(&app, "speakers"), (true, "Rock".into()), "as before");
    assert_eq!(names(&app).len(), before);
}

#[test]
fn a_curve_that_is_changed_holds_the_popup_open_but_not_against_a_game() {
    let mut app = listening();
    app.unpin_popup();
    click(&mut app, EqAct::New);
    assert_eq!(app.popup_keys(), popups::Keys::Beside, "for Escape");
    click(&mut app, EqAct::Name);
    app.on_leave(Some(sid(0, Kind::Sys)));
    (app.sys_hold_until, app.latch_until) = (None, None);
    app.update_open();
    assert!(app.popup_open(Popup::Sound) && app.eq.editing());
    app.model.comp.fullscreen = true;
    app.step_popups(0.0);
    app.update_open();
    assert!(!app.eq.editing() && !app.popup_open(Popup::Sound));
}

/// The output's cable is pulled while its curve is changed.
#[test]
fn another_output_does_not_change_which_curve_is_being_changed() {
    let mut app = listening();
    click(&mut app, EqAct::New);
    app.sys_snap.sink = "headset".into();
    app.step_eq(0.0);
    assert_eq!((app.eq.editing(), app.eq.output.as_str()), (true, "speakers"));
    click(&mut app, EqAct::Done);
    app.step_eq(0.0);
    assert_eq!((app.eq.output.as_str(), plays(&app, "headset").0), ("headset", false));
}
