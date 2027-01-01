use std::os::fd::RawFd;
use std::sync::{Arc, Mutex};

use super::*;
use crate::app::input::tests::two_monitors;
use crate::model::Target;
use crate::services::compositor::{Backend, CompState, Window};

/// A classic bar on monitor A, and pulse installed.
fn desk() -> AppState {
    let mut app = two_monitors(STYLE_FULL, 0);
    app.dock_apps = vec![App { id: APP.into(), argv: vec!["/opt/pulse".into()], terminal: true, ..Default::default() }];
    (app.dock_scan, app.model.has_pulse) = (Some(Instant::now()), true);
    app
}

/// So many seconds after `from`.
fn after(from: Instant, seconds: f32) -> Instant {
    from + Duration::from_secs_f32(seconds)
}

/// Goes on to `now`, and how many bars are to be drawn for it.
fn step(app: &mut AppState, now: Instant) -> usize {
    app.outs.iter_mut().for_each(|o| o.bar.change = Change::Nothing);
    app.step_heart(now);
    app.outs.iter().filter(|o| o.bar.change == Change::Full).count()
}

fn said(from: u32, rate: f32, gap: Option<f32>) -> Said {
    Said { from, rate, tall: 1.0, uneven: 0.0, gap }
}

/// The largest it gets in the next second or so, and after how long.
fn peak(app: &mut AppState, from: Instant) -> (f32, f32) {
    let looks = (0..60).map(|i| i as f32 * 0.02).map(|t| {
        step(app, after(from, t));
        (app.heart.look().swell, t)
    });
    let looks: Vec<(f32, f32)> = looks.collect();
    looks.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).unwrap()
}

#[test]
fn it_beats_as_fast_as_the_recorder_says_and_in_its_colour() {
    let (mut app, from) = (desk(), Instant::now());
    app.heart.hear(said(1, 120.0, None), from);
    let mut beats = Vec::new();
    for i in 0..500 {
        step(&mut app, after(from, i as f32 * 0.01));
        if let Some(beat) = app.heart.beat.filter(|beat| beats.last() != Some(&beat.at)) {
            beats.push(beat.at);
        }
    }
    assert_eq!(beats.len(), 10, "two a second");
    assert_eq!((app.heart.look().rate, beats[9] - beats[1]), (120.0, Duration::from_secs(4)));
}

#[test]
fn it_beats_with_the_pulse_that_is_open_and_not_with_a_second_one() {
    let (mut app, from) = (desk(), Instant::now());
    app.heart.hear(said(1, 60.0, None), from);
    step(&mut app, from);
    // One is opened, and its beat begins now.
    app.heart.hear(said(2, 60.0, Some(1.0)), after(from, 0.4));
    let (high, when) = peak(&mut app, after(from, 0.4));
    assert!(high > 0.2 && (0.2..0.26).contains(&when), "{high} after {when}");
    // Others are not followed while that one is there, and it is a little late.
    for other in [said(1, 180.0, None), said(3, 180.0, Some(0.3))] {
        app.heart.hear(other, after(from, 1.0));
        assert_eq!(app.heart.beat.unwrap().at, after(from, 0.4));
    }
    assert!(step(&mut app, after(from, 1.45)) == 0);
    app.heart.hear(said(2, 60.0, Some(1.0)), after(from, 1.45));
    assert_eq!(app.heart.beat.unwrap().at, after(from, 1.45));
    // It is closed: after a while the recorder is heard again.
    app.heart.hear(said(1, 90.0, None), after(from, 6.0));
    assert_eq!(app.heart.drive(0.0, after(from, 6.0))[0], 90.0);
}

#[test]
fn with_no_pulse_to_say_it_the_load_drives_it() {
    let (mut app, from) = (desk(), Instant::now());
    app.sys_stats.cpu = 0.5;
    step(&mut app, from);
    assert_eq!(app.heart.beat.unwrap().rate, 115.0);
    app.heart.hear(said(1, 60.0, None), from);
    assert_eq!(app.heart.drive(0.5, after(from, 11.0))[0], 60.0);
    assert_eq!(app.heart.drive(0.5, after(from, 13.0))[0], 115.0, "what was said is too long ago");
}

#[test]
fn between_two_beats_nothing_is_drawn_and_nothing_wakes() {
    let (mut app, from) = (desk(), Instant::now());
    app.heart.hear(said(1, 50.0, None), from);
    // (The first one also brings the colour.)
    let drawn: Vec<f32> = (0..240).map(|i| i as f32 * 0.01).filter(|t| step(&mut app, after(from, *t)) > 0).collect();
    let quiet: Vec<&f32> = drawn.iter().filter(|t| (0.75..1.25).contains(*t)).collect();
    assert!(drawn.len() > 20 && quiet.is_empty(), "{drawn:?}");
    let at = after(from, 2.0);
    step(&mut app, at);
    assert!(app.heart.look().swell == 0.0 && app.heart.wait(at).unwrap() > Duration::from_millis(350));
}

#[test]
fn beside_a_game_it_changes_its_colour_and_nothing_moves() {
    let (mut app, from) = (desk(), Instant::now());
    app.model.comp.fullscreen = true;
    app.heart.hear(said(1, 150.0, None), from);
    assert!(step(&mut app, from) > 0);
    assert_eq!(app.heart.look(), Look { rate: 150.0, swell: 0.0 });
    app.heart.hear(said(1, 153.0, None), after(from, 5.0));
    assert!((1..300).all(|i| step(&mut app, after(from, 5.0 + i as f32 * 0.01)) == 0), "that is not seen");
    assert_eq!(app.next_heart_deadline(), None);
}

#[test]
fn a_heart_that_no_bar_shows_follows_nothing() {
    let mut hidden = desk();
    hidden.bar_prefs.monitors.get_mut("A").unwrap().arrange({
        let mut parts = crate::bar::parts::Parts::usual(STYLE_FULL);
        parts.change(Part::Pulse, |s| s.shown = false);
        parts
    });
    let mut without = desk();
    without.model.has_pulse = false;
    let from = Instant::now();
    for mut app in [hidden, without] {
        app.heart.hear(said(1, 150.0, None), from);
        assert!((0..100).all(|i| step(&mut app, after(from, i as f32 * 0.01)) == 0));
        assert_eq!(app.next_heart_deadline(), None);
    }
}

struct Desk(CompState, Arc<Mutex<Vec<String>>>);

impl Backend for Desk {
    fn name(&self) -> &'static str {
        "desk"
    }
    fn fd(&self) -> RawFd {
        -1
    }
    fn on_readable(&mut self) -> std::io::Result<bool> {
        Ok(false)
    }
    fn state(&self) -> &CompState {
        &self.0
    }
    fn focus_workspace(&self, _: i64) {}
    fn focus_window(&self, _: &str) {}
    fn go_to_window(&self, id: &str) {
        self.1.lock().unwrap().push(id.into());
    }
    fn window_action(&self, _: &str, _: crate::services::compositor::WinAction) {}
}

#[test]
fn a_click_opens_pulse_in_a_terminal_or_goes_to_the_one_that_is_open() {
    let (mut app, went) = (desk(), Arc::default());
    app.backend = Some(Box::new(Desk(CompState::default(), Arc::clone(&went))));
    let heart = Rect::new(1700, 0, 16, N::BAR_H);
    app.outs[0].hits = vec![Hit { area: heart, track: heart, target: Target::Pulse }];
    app.on_enter(sid(0, Kind::Bar), 1705.0, 20.0);
    let click = |app: &mut AppState| {
        app.on_press(true);
        app.on_release();
    };
    click(&mut app);
    assert_eq!(app.started.len(), 1);
    assert!(app.started[0].len() > 1 && app.started[0].last().unwrap() == "/opt/pulse", "{:?}", app.started);
    let window = |id: &str, title: &str| Window { id: id.into(), title: title.into(), app_id: "foot".into(), ..Default::default() };
    app.model.comp.windows.push(window("6", "pulse.rs \u{b7} edi"));
    for (id, title) in [("7", "pulse"), ("8", "pulse \u{b7} hyq2")] {
        app.model.comp.windows.truncate(1);
        app.model.comp.windows.push(window(id, title));
        click(&mut app);
    }
    assert_eq!((app.started.len(), went.lock().unwrap().clone()), (1, vec!["7".to_string(), "8".into()]));
    // pulse names the window of any program.
    assert!(app.go_to_numbered(6).is_ok() && app.go_to_numbered(7).is_err());
    assert_eq!(went.lock().unwrap().last().unwrap(), "6");
}
