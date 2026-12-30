//! Windows coming back after a restart: the workspaces as they were at once,
//! and each window to its own place as it opens. What the user does meanwhile
//! goes first: nothing here takes the focus once they have pressed something.

use std::collections::HashMap;

use layout::{Action, MonitorId, MonitorName, WorkspaceId};

use super::Desktop;
use crate::backend::Event;
use crate::reopen::{By, Place, Returning, Session};
use crate::server::{About, WindowRef, app_hash};

impl Desktop {
    /// Puts the workspaces as `session` has them and keeps its windows'
    /// places for them.
    pub fn reopen(&mut self, session: &Session) {
        let named = self.layout.workspaces().iter().map(|w| w.name().to_owned());
        let named: HashMap<_, _> = named.zip((0..).map(WorkspaceId)).collect();
        let on = |id: &MonitorId| -> Option<MonitorName> {
            let mut monitors = self.monitors();
            monitors
                .find(|m| m.name().id == *id)
                .map(|m| m.name().clone())
        };
        // Of a monitor that is not there the workspaces stay where they are.
        let mut actions = Vec::new();
        for (name, monitor) in &session.homes {
            if let (Some(&workspace), Some(monitor)) = (named.get(name), on(monitor)) {
                actions.push(Action::MoveWorkspaceToMonitor { workspace, monitor });
            }
        }
        let shown = session.shown.iter().filter_map(|(m, n)| Some((on(m)?, n)));
        for (monitor, name) in shown {
            // One that belongs to none opens where the focus is.
            actions.push(Action::FocusMonitor(monitor));
            actions.extend(named.get(name).copied().map(Action::FocusWorkspace));
        }
        // The one with the focus last, which so keeps it.
        let focus = session.focus.as_ref().and_then(|name| named.get(name));
        actions.extend(focus.copied().map(Action::FocusWorkspace));
        let homes = session.homes.iter();
        let homes = homes.filter_map(|(n, m)| Some((*named.get(n)?, on(m)?)));
        let homes: Vec<_> = homes.collect();
        for action in actions {
            self.apply(action);
        }
        let here = self.layout.current_workspace();
        let places = session.windows.iter().map(|w| Place {
            app: app_hash(&w.app),
            start: w.process,
            seat: layout::Seat {
                workspace: named.get(&w.workspace).copied().unwrap_or(here),
                stand: w.stand,
                fullscreen: w.fullscreen,
                focused: w.focused,
            },
        });
        let places = places.collect();
        self.returning = Returning::new(places, self.now).map(|r| r.at_home(homes));
    }

    /// The windows that are still coming back.
    pub fn returning(&self) -> Option<&Returning> {
        self.returning.as_ref()
    }

    /// Whether windows are opened again after a restart at all.
    pub fn reopens(&self) -> bool {
        self.reopens
    }

    /// Whether Mod is held.
    pub fn mod_held(&self) -> bool {
        self.held.logo
    }

    /// Whether a window like this may be one that comes back: not one over
    /// another, nor what is never remembered.
    fn may_return(about: &About) -> bool {
        about.parent.is_none() && about.set.reopen != Some(false)
    }

    fn by(about: &About) -> By {
        match about.start {
            Some(start) => By::Start(start),
            None if about.x11 => By::Unknown,
            None => By::None,
        }
    }

    /// Whether this window is to have a place kept for it.
    pub(super) fn returns(&self, about: &About) -> bool {
        let returning = self.returning.as_ref();
        returning.is_some_and(|r| {
            Self::may_return(about) && r.expects(about.app, Self::by(about), self.now)
        })
    }

    /// Opens a window in the place kept for it, if one is.
    pub(super) fn come_back(&mut self, window: WindowRef, about: &About) -> bool {
        if !Self::may_return(about) {
            return false;
        }
        let returning = self.returning.as_mut();
        let seat = returning.and_then(|r| r.take(window, about.app, Self::by(about), self.now));
        let Some(seat) = seat else {
            return false;
        };
        let workspace = seat.workspace;
        let free = self.layout.is_free(workspace);
        self.apply(Action::Reopen(seat));
        let home = self.returning.as_ref().and_then(|r| r.home(workspace));
        // It belonged to no monitor: it is where it was, now that a window is
        // on it again.
        if let Some(monitor) = home.filter(|_| free).cloned() {
            self.apply(Action::MoveWorkspaceToMonitor { workspace, monitor });
        }
        true
    }

    pub(super) fn returning_heard(&mut self, event: Event) {
        let pressed = matches!(
            event,
            Event::Key { pressed: true, .. } | Event::Button { pressed: true, .. }
        );
        if let Some(returning) = self.returning.as_mut().filter(|_| pressed) {
            returning.acted();
        }
    }

    pub(super) fn returning_due(&mut self) {
        let now = self.now;
        self.returning.take_if(|r| r.ends() <= now);
    }
}

#[cfg(test)]
mod tests {
    use layout::{Point, Size};

    use super::*;
    use crate::desktop::settings::Change;
    use crate::desktop::{Options, Plug};

    fn id(serial: &str) -> MonitorId {
        MonitorId::new("Acme", "Wide", serial)
    }

    /// Two monitors side by side, and the workspaces' names.
    fn two() -> (Desktop, Vec<String>) {
        let mut desktop = Desktop::new(Options::default());
        desktop.handle(Event::Resized(Size { w: 1000, h: 600 }), Default::default());
        desktop.plug(&Plug {
            number: 1,
            connector: "DP-1".into(),
            id: id("7"),
            window: Size { w: 800, h: 600 },
            origin: Point { x: 1000, y: 0 },
            scale: 120,
            refresh: 60_000,
        });
        let names = desktop.layout.workspaces().iter();
        let names = names.map(|w| w.name().to_owned()).collect();
        (desktop, names)
    }

    /// Workspaces 4 and 6 on this monitor, which shows 6; 1 in front.
    fn session(names: &[String], on: &str) -> Session {
        Session {
            shown: vec![(id(on), names[6].clone())],
            homes: vec![(names[4].clone(), id(on)), (names[6].clone(), id(on))],
            focus: Some(names[1].clone()),
            ..Session::default()
        }
    }

    #[test]
    fn accepts_workspaces_back_on_their_monitor_and_shown_there() {
        let (mut desktop, names) = two();
        desktop.reopen(&session(&names, "7"));
        let layout = &desktop.layout;
        for at in [4, 6] {
            assert_eq!(layout.workspace_monitor(WorkspaceId(at)), Some(&id("7")));
        }
        assert!(layout.shown().any(|w| w == WorkspaceId(6)));
        assert_eq!(layout.current_workspace(), WorkspaceId(1));
    }

    #[test]
    fn workspaces_that_belong_to_no_monitor_come_back_as_they_were() {
        use layout::{Stand, Width};
        let (mut desktop, names) = two();
        desktop.change(Change::FreeWorkspaces(true));
        let mut session = session(&names, "7");
        let own = desktop.monitors.own().name().id.clone();
        session.shown.push((own, names[1].clone()));
        let stand = Stand::Tiled {
            column: 0,
            row: 0,
            width: Width::Auto,
            pinned: false,
            share: None,
        };
        session.windows.push(crate::reopen::Window {
            app: "org.example.app".into(),
            process: 0,
            workspace: names[4].clone(),
            stand,
            fullscreen: false,
            focused: true,
        });
        desktop.reopen(&session);
        assert!(desktop.layout.is_free(WorkspaceId(4)));
        assert!(desktop.layout.shown().any(|w| w == WorkspaceId(6)));
        assert_eq!(desktop.layout.current_workspace(), WorkspaceId(1));
        let place = desktop.returning().and_then(|r| r.home(WorkspaceId(4)));
        assert_eq!(place.map(|m| &m.id), Some(&id("7")));
    }

    #[test]
    fn rejects_moving_or_showing_those_of_a_monitor_that_is_not_there() {
        let (mut desktop, names) = two();
        let homes = |d: &Desktop| -> Vec<Option<MonitorId>> {
            let all = (0..names.len()).map(WorkspaceId);
            all.map(|w| d.layout.workspace_monitor(w).cloned())
                .collect()
        };
        let before = homes(&desktop);
        desktop.reopen(&session(&names, "gone"));
        assert_eq!(homes(&desktop), before);
        assert!(!desktop.layout.shown().any(|w| w == WorkspaceId(6)));
        assert_eq!(desktop.layout.current_workspace(), WorkspaceId(1));
    }
}
