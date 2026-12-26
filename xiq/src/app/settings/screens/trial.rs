//! A size and rate that was just chosen is only tried: the one before is back
//! by itself unless somebody says that they can see it. The app holds that,
//! not the page, so that a screen gone dark with the panel on it, or a panel
//! that is closed, changes nothing about it. xic takes this setting while the
//! session is locked too.

use std::time::{Duration, Instant};

use super::modes::{Tried, ASKS};
use super::*;

/// How long one is tried. A screen takes some seconds to show a new one.
const FOR: Duration = Duration::from_secs(15);

pub struct Trial {
    /// What xic's setting was, and what it is meanwhile.
    was: String,
    now: String,
    /// The screen's connector, and what it is to have.
    screen: String,
    size: (u32, u32),
    rate: i32,
    until: Instant,
    /// The seconds left that the page says.
    said: u64,
    /// How high the page was as the question was last brought into sight.
    seen: u32,
}

impl Trial {
    fn left(&self, now: Instant) -> Duration {
        self.until.saturating_duration_since(now)
    }

    /// In seconds, a part of one being one.
    fn seconds(&self, now: Instant) -> u64 {
        self.left(now).as_millis().div_ceil(1000) as u64
    }

    /// As the page with these screens shows it, if its own is there.
    pub(super) fn tried(&self, outs: &[One]) -> Option<Tried> {
        let screen = outs.iter().position(|o| o.named.connector == self.screen)?;
        let there = outs[screen].modes.iter().any(|m| m.current && (m.size, m.rate) == (self.size, self.rate));
        Some(Tried { screen, size: self.size, rate: self.rate, left: self.said, there })
    }
}

/// Has that screen show this. Another one on trial is over by that: what was
/// before both is what comes back.
pub(super) fn begin(app: &mut AppState, screen: &Named, to: ScreenMode, now: Instant) {
    let Some(backend) = app.backend.as_ref() else { return };
    let is = || backend.settings().iter().find(|s| s.name == "modes").map_or("auto", |s| s.value.as_str());
    let was = app.screen_trial.take().map_or_else(|| is().to_string(), |t| t.was);
    let next = place::moded(&was, screen, (!to.usual).then_some((to.size, to.rate)));
    backend.set_setting("modes", &next);
    if next == was {
        return;
    }
    let mut trial = Trial { was, now: next, screen: screen.connector.clone(), size: to.size, rate: to.rate, until: now + FOR, said: 0, seen: 0 };
    trial.said = trial.seconds(now);
    app.screen_trial = Some(trial);
    app.trial_in_sight();
}

/// It stays, if the screen has it. Where screens were put is said anew: the
/// others moved along with this one's edges.
pub(super) fn keep(app: &mut AppState, outs: &[One]) {
    let Some(trial) = app.screen_trial.take_if(|t| t.tried(outs).is_some_and(|t| t.there)) else { return };
    let Some(backend) = app.backend.as_mut() else { return };
    backend.keep_setting("modes", &trial.now);
    if backend.keeps("screens") {
        put(app, outs);
    }
}

impl AppState {
    /// The one before is back.
    pub(super) fn trial_over(&mut self) {
        let Some(trial) = self.screen_trial.take() else { return };
        if let Some(backend) = &self.backend {
            backend.set_setting("modes", &trial.was);
        }
        self.dirty_settings();
    }

    /// Time has passed.
    pub(in crate::app) fn trial_check(&mut self, now: Instant) {
        let Some(trial) = &mut self.screen_trial else { return };
        let left = trial.seconds(now);
        if left == 0 {
            return self.trial_over();
        }
        if left != std::mem::replace(&mut trial.said, left) {
            self.dirty_settings();
        }
        self.trial_in_sight();
    }

    /// Until that has something to do: each second while the page is there to
    /// say so.
    pub fn next_trial_deadline(&self, now: Instant) -> Option<Duration> {
        let left = self.screen_trial.as_ref()?.left(now);
        let second = Duration::from_nanos(left.subsec_nanos().into());
        Some(if self.settings.is_some() { second } else { left })
    }

    /// Scrolls to the question as it is first asked, and again when the panel
    /// is another height, as it is on a screen that became smaller.
    fn trial_in_sight(&mut self) {
        let (Some(i), Some(fonts), Some(trial)) = (self.settings, self.fonts.as_ref(), &self.screen_trial) else { return };
        if self.settings_page_now() != PAGE_SCREENS || self.settings_find.on {
            return;
        }
        let v = self.settings_view(i);
        let high = shell::viewport(&v).h;
        if high == trial.seen {
            return;
        }
        let rows = shell::page(&v, PAGE_SCREENS, None, (fonts, &SetAnim::default()), 0).names;
        let at = rows.iter().find(|n| n.name == ASKS).and_then(|n| n.at);
        if let Some(trial) = &mut self.screen_trial {
            trial.seen = high;
        }
        if let Some(top) = at {
            self.settings_scroll = self.settings_scroll.min(top).max((top + ROW_H + 2 * CARD_PAD as u32).saturating_sub(high));
            self.dirty_settings();
        }
    }
}

#[cfg(test)]
mod tests;
