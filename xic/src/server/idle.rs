//! The user doing nothing: who asked to hear of it, and the surfaces in
//! sight that ask for it not to happen.

use std::time::Duration;

use wire::proto::ext_idle_notification_v1::ev;

use super::{Cx, Fault, Server};
use crate::config;
use crate::surface::SurfaceId;

/// More than any program sets up.
const MOST: usize = 64;

/// An `ext_idle_notification_v1`.
#[derive(Debug)]
pub struct Notification {
    object: u32,
    timeout: Duration,
    /// Only the user's input counts: inhibitors are not heeded.
    input_only: bool,
    made: Duration,
    idled: bool,
}

/// A `zwp_idle_inhibitor_v1`.
#[derive(Debug)]
pub struct Inhibition {
    pub object: u32,
    pub surface: SurfaceId,
}

/// What every notification is timed from.
#[derive(Debug, Default)]
pub struct Idle {
    /// The user's last input.
    active: Duration,
    /// Some surface in sight inhibits, and when the last one stopped.
    inhibited: bool,
    lifted: Duration,
}

impl Idle {
    /// When `n` becomes idle; `None` if nothing but input or an inhibitor's
    /// end can bring that about.
    fn due(&self, n: &Notification) -> Option<Duration> {
        if n.idled || (self.inhibited && !n.input_only) {
            return None;
        }
        let mut since = self.active.max(n.made);
        if !n.input_only {
            since = since.max(self.lifted);
        }
        Some(since.saturating_add(n.timeout))
    }
}

impl Cx<'_> {
    pub fn add_idle_notification(
        &mut self,
        object: u32,
        timeout: Duration,
        input_only: bool,
    ) -> Result<(), Fault> {
        if self.resources.idle_notifications.len() >= MOST {
            return Err(Fault::implementation(object, "too many notifications"));
        }
        let made = self.shared.now;
        let timeout = timeout.max(config::IDLE_FLOOR);
        self.resources.idle_notifications.push(Notification {
            object,
            timeout,
            input_only,
            made,
            idled: false,
        });
        Ok(())
    }

    pub fn add_idle_inhibitor(&mut self, object: u32, surface: SurfaceId) -> Result<(), Fault> {
        if self.resources.idle_inhibitors.len() >= MOST {
            return Err(Fault::implementation(object, "too many inhibitors"));
        }
        let inhibition = Inhibition { object, surface };
        self.resources.idle_inhibitors.push(inhibition);
        Ok(())
    }

    /// Whether a surface of this client in sight inhibits idling.
    fn inhibits(&self) -> bool {
        let surfaces = &self.resources.surfaces;
        let mut all = self.resources.idle_inhibitors.iter();
        all.any(|i| surfaces.visible(i.surface))
    }

    pub fn remove_idle_notification(&mut self, object: u32) {
        let all = &mut self.resources.idle_notifications;
        all.retain(|n| n.object != object);
    }

    /// Tells those whose time has come.
    fn idle_due(&mut self) -> Result<(), Fault> {
        for at in 0..self.resources.idle_notifications.len() {
            let Some(n) = self.resources.idle_notifications.get(at) else {
                break;
            };
            let due = self.shared.idle.due(n);
            if due.is_some_and(|due| due <= self.shared.now) {
                let object = n.object;
                self.resources.idle_notifications[at].idled = true;
                self.send(object, |out| ev::idled(out, object))?;
            }
        }
        Ok(())
    }

    fn resume_idled(&mut self) -> Result<(), Fault> {
        for at in 0..self.resources.idle_notifications.len() {
            let Some(n) = self.resources.idle_notifications.get_mut(at) else {
                break;
            };
            if std::mem::take(&mut n.idled) {
                let object = n.object;
                self.send(object, |out| ev::resumed(out, object))?;
            }
        }
        Ok(())
    }
}

impl Server {
    /// The user did something.
    pub fn user_active(&mut self) {
        self.shared.idle.active = self.shared.now;
        self.shared.outputs.light();
        self.each_client(|cx| cx.resume_idled());
    }

    /// Looks at the inhibitors again: after anything that may have changed
    /// what is in sight.
    pub fn settle_idle(&mut self) {
        let mut inhibited = false;
        for index in 0..self.clients.capacity() {
            if let Some(id) = self.clients.handle_at(index) {
                self.on_client(id, |cx| {
                    inhibited |= cx.inhibits();
                    Ok(())
                });
            }
        }
        if std::mem::replace(&mut self.shared.idle.inhibited, inhibited) && !inhibited {
            self.shared.idle.lifted = self.shared.now;
        }
    }

    /// When someone next becomes idle if nothing happens.
    pub fn idle_deadline(&self) -> Option<Duration> {
        let all = self
            .clients()
            .flat_map(|(_, c)| &c.resources.idle_notifications);
        all.filter_map(|n| self.shared.idle.due(n)).min()
    }

    pub fn check_idle(&mut self) {
        self.each_client(|cx| cx.idle_due());
    }
}
