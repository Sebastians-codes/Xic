//! Displays coming, going and changing their mode: which there are, and the
//! screens made and let go for that.

use std::io;

use super::{Drm, Hotplug, describe};
use crate::backend::Event;
use crate::backend::drm::choose;
use crate::backend::drm::looks::{self, Why};
use crate::backend::drm::plan::{self, Plan};
use crate::backend::drm::screen::{Screen, failed};
use crate::backend::drm::screens::{self, Change, Key};
use crate::backend::drm::uapi;
use crate::log::Level;
use crate::modes::Wish;

fn said(plan: &Plan) -> String {
    let (w, h) = (plan.mode.hdisplay, plan.mode.vdisplay);
    let hertz = choose::millihertz(&plan.mode) as f64 / 1000.0;
    format!("{} at {w}x{h}@{hertz:.3}", plan.name)
}

impl Drm {
    /// Makes the screens those of `plans`.
    pub(super) fn change_to(&mut self, plans: Vec<Plan>) -> io::Result<Vec<Hotplug>> {
        let now: Vec<(u32, Key)> = self.screens.iter().map(|s| (s.number, s.key())).collect();
        let found: Vec<Key> = plans
            .iter()
            .map(|p| Key {
                connector: p.pipe.connector,
                mode: p.mode,
                id: p.id.clone(),
            })
            .collect();
        let mut changed = Vec::new();
        for change in screens::changes(&now, &found) {
            let finished = self.gpu.renderer.finish();
            finished.map_err(|e| failed("Vulkan", e))?;
            match change {
                Change::Remove(number) => {
                    self.remove(number)?;
                    changed.push(Hotplug::Gone(number));
                }
                Change::Add { number, found } => {
                    let screen = self.make(number, &plans[found])?;
                    changed.push(self.show_on(screen));
                }
                Change::Mode { number, found } => {
                    changed.extend(self.change_mode(number, &plans[found])?);
                }
            }
        }
        if !changed.is_empty() {
            self.test();
        }
        Ok(changed)
    }

    /// The screen of `plan`, not among the others yet.
    pub(super) fn make(&mut self, number: u32, plan: &Plan) -> io::Result<Screen> {
        self.base = self.base.wrapping_add(1 << 20);
        Screen::new(number, plan.clone(), self.base, &mut self.gpu, &self.card)
    }

    fn show_on(&mut self, screen: Screen) -> Hotplug {
        let shown = describe(&screen);
        let (number, plan) = (screen.number, said(&screen.plan));
        crate::log!(Level::Info, "monitor {number}: {}, on {plan}", shown.id);
        self.screens.push(screen);
        self.screens.sort_by_key(|s| s.number);
        Hotplug::Here(shown)
    }

    /// Has a display that stays show in another mode. One the user chose is
    /// made ready and asked of the kernel first: the display stays as it is
    /// if that would refuse it, or there is no memory for it.
    fn change_mode(&mut self, number: u32, plan: &Plan) -> io::Result<Option<Hotplug>> {
        let mut ready = None;
        if plan.chosen() {
            match self.try_mode(number, plan)? {
                Some(screen) => ready = Some(screen),
                None => return Ok(None),
            }
        }
        self.remove(number)?;
        let screen = match ready {
            Some(screen) => screen,
            None => self.make(number, plan)?,
        };
        Ok(Some(self.show_on(screen)))
    }

    /// The screen of a chosen mode; `None`, and not tried again, if it cannot
    /// be had.
    fn try_mode(&mut self, number: u32, plan: &Plan) -> io::Result<Option<Screen>> {
        let refused = match self.make(number, plan) {
            Ok(screen) => match self.would_take(&screen) {
                Ok(()) => return Ok(Some(screen)),
                Err(error) => {
                    screen.remove(&mut self.gpu, &self.card)?;
                    error
                }
            },
            Err(error) => error,
        };
        crate::log!(Level::Warn, "{} cannot be: {refused}", said(plan));
        self.wanted.refused.push((plan.pipe.connector, plan.mode));
        Ok(None)
    }

    /// Lets a screen go and has its display dark.
    fn remove(&mut self, number: u32) -> io::Result<()> {
        let Some(at) = self.screens.iter().position(|s| s.number == number) else {
            return Ok(());
        };
        let mut screen = self.screens.remove(at);
        let name = &screen.plan.name;
        crate::log!(Level::Info, "monitor {number} on {name} is let go");
        if !screen.flips.paused() {
            let flags = uapi::ATOMIC_ALLOW_MODESET | uapi::ATOMIC_NONBLOCK;
            // Refused, the next mode set darkens it with what is not ours.
            if let Err(error) = self.card.commit(&screen.plan.pipe.off(), flags, 0) {
                crate::log!(Level::Debug, "{name} stays lit: {error}");
            }
        }
        // Whoever waits to hear of it does so of a monitor that stays, too.
        if let Some(picture) = screen.flips.pause() {
            self.heard.push((number, Event::Discarded { picture }));
        }
        screen.flips.take_returned(&mut self.returned);
        screen.remove(&mut self.gpu, &self.card)
    }

    /// Keeps the screens of the displays held, and of those we have dark:
    /// one may drop its connection in standby, and seen gone and back it
    /// would be a new monitor, lit with nobody there.
    fn hold(&self, plans: &mut Vec<Plan>) {
        let held: Vec<u32> = self.owed.held().collect();
        let stay = self.screens.iter();
        let stay = stay.filter(|s| s.flips.asleep() || held.contains(&s.plan.pipe.connector));
        looks::hold(plans, stay.map(|s| s.plan.clone()), |p| {
            (p.pipe.connector, p.pipe.crtc)
        });
    }

    /// Looks again at what is connected, for `why`. While the display is
    /// another's, nothing: coming back looks again.
    pub fn look(&mut self, why: Why) -> io::Result<Vec<Hotplug>> {
        if self.paused() {
            crate::log!(Level::Info, "displays {why:?}: not looked at while paused");
            return Ok(Vec::new());
        }
        let kept: Vec<choose::Feed> = self.screens.iter().map(|s| s.plan.feed).collect();
        let named = self.named.as_deref();
        let (all, plans) = plan::plans(&self.card, named, &kept, &self.wanted, false)?;
        if matches!(why, Why::Message | Why::Later) {
            self.try_given_up(&plans)?;
        }
        let there: Vec<u32> = plans.iter().map(|p| p.pipe.connector).collect();
        // One we have dark stays, so what is found on it counts for nothing.
        let shown = self.screens.iter().filter(|s| !s.flips.asleep());
        let shown: Vec<u32> = shown.map(|s| s.plan.pipe.connector).collect();
        let mut plans = self.without_given_up(plans);
        let said = looks::said(&all, &self.given_up);
        let level = if said != self.said {
            Level::Info
        } else {
            Level::Debug
        };
        crate::log!(level, "displays {why:?}: {said}");
        self.said = said;
        let refused = there.iter().any(|&c| self.given_up.may_try(c));
        self.owed
            .looked(why, self.clock.now(), &shown, &there, refused);
        self.hold(&mut plans);
        self.change_to(plans)
    }

    /// The user wants these modes from now on, also of displays still to
    /// come; what that changed.
    pub fn want_modes(&mut self, wishes: Vec<Wish>) -> io::Result<Vec<Hotplug>> {
        self.wanted.wishes = wishes;
        // Chosen once more, one is tried once more.
        self.wanted.refused.clear();
        self.look(Why::Wanted)
    }
}
