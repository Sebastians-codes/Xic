//! The bar's heart (`Part::Pulse`): it follows the machine's load, and a click
//! opens pulse. It costs nothing of its own: the load is looked at for the bar
//! anyway (`sys_tick`), and the heart is drawn again only on another step.

use super::*;
use crate::bar::heart;
use crate::bar::parts::Part;
use crate::launcher::desktop::App;
use crate::ui::anim::Tween;

/// pulse, as the desktop knows it, and what its window is called.
const APP: &str = "pulse.desktop";
const TITLE: &str = "pulse";

pub struct Heart {
    step: u8,
    warm: Tween,
}

impl Default for Heart {
    fn default() -> Self {
        Self { step: 0, warm: Tween::out_cubic(0.0, 2.0 * N::FADE_S) }
    }
}

impl Heart {
    pub fn warm(&self) -> f32 {
        self.warm.value()
    }

    pub fn is_active(&self) -> bool {
        self.warm.is_active()
    }

    pub fn advance(&mut self, dt: f32) -> bool {
        self.warm.step(dt)
    }
}

/// Whether pulse is among them.
pub(super) fn installed(apps: &[App]) -> bool {
    apps.iter().any(|a| a.id == APP)
}

impl AppState {
    /// The machine's load was taken anew.
    pub(super) fn heart_follows(&mut self) {
        let shows = |i: usize| self.bar_shows(i) && self.bar_prefs.of(&self.outs[i].name).arranged().shows(Part::Pulse);
        if !self.model.has_pulse || !(0..self.outs.len()).any(shows) {
            return;
        }
        let step = heart::step(self.sys_stats.cpu, self.heart.step);
        if std::mem::replace(&mut self.heart.step, step) == step {
            return;
        }
        // (Beside a game it is drawn once and does not glide.)
        if self.model.comp.fullscreen {
            self.heart.warm.set(heart::warmth(step));
        } else {
            self.heart.warm.to(heart::warmth(step));
        }
        self.dirty();
    }

    /// A click on it: to the pulse that is open, or else one opens.
    pub(super) fn heart_press(&mut self) {
        let open = self.model.comp.windows.iter().find(|w| w.title == TITLE).map(|w| w.id.clone());
        if let (Some(id), Some(b)) = (open, self.backend.as_ref()) {
            return b.go_to_window(&id);
        }
        if let Some(app) = self.dock_app(APP) {
            let argv = app.argv.clone();
            self.spawn_app(&app, argv);
        }
    }
}

#[cfg(test)]
#[path = "heart_tests.rs"]
mod tests;
