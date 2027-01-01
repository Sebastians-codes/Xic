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

/// The load is that now: how many bars are to be drawn for it.
fn load(app: &mut AppState, cpu: f32) -> usize {
    app.outs.iter_mut().for_each(|o| o.bar.change = Change::Nothing);
    app.sys_stats.cpu = cpu;
    app.heart_follows();
    app.outs.iter().filter(|o| o.bar.change == Change::Full).count()
}

#[test]
fn the_bar_is_drawn_again_only_as_the_load_gets_to_another_step() {
    let mut app = desk();
    for cpu in [0.02, 0.1, 0.05, 0.3] {
        assert_eq!(load(&mut app, cpu), 0, "{cpu}");
    }
    assert!(!app.heart.is_active(), "nothing moves at rest");
    assert!(load(&mut app, 0.95) > 0 && app.heart.is_active());
    while app.heart.advance(0.05) {}
    assert_eq!((app.heart.warm(), load(&mut app, 0.97)), (1.0, 0));
}

#[test]
fn beside_a_game_it_changes_at_once() {
    let mut app = desk();
    app.model.comp.fullscreen = true;
    assert!(load(&mut app, 0.95) > 0);
    assert!(app.heart.warm() == 1.0 && !app.heart.is_active());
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
    for mut app in [hidden, without] {
        assert_eq!(load(&mut app, 0.95), 0);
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
    app.model.comp.windows.push(Window { id: "7".into(), title: TITLE.into(), app_id: "foot".into(), ..Default::default() });
    click(&mut app);
    assert_eq!((app.started.len(), went.lock().unwrap().clone()), (1, vec!["7".to_string()]));
}
