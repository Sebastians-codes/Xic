//! Putting the monitors where the user chose to have them, and telling the
//! layout which is the primary one and which workspaces belong to which, as
//! those that are there allow.

use layout::{Action, MonitorId, MonitorName, Point, Rect, Tune, WorkspaceId};

use super::screens::{self, Accents, Homes, Put};
use super::{Desktop, Monitor, Monitors};
use crate::config;
use crate::modes::Wish;

/// What the user chose of the monitors. Nothing is as the config has it.
#[derive(Debug, Default)]
pub(in crate::desktop) struct Screens {
    pub places: Vec<Put>,
    pub primary: Option<String>,
    pub homes: Vec<Homes>,
    /// The sizes and rates wanted of them.
    pub wishes: Vec<Wish>,
    /// What programs may mark things with on each. xic draws nothing in them.
    pub accents: Vec<Accents>,
    /// Where `homes` last brought each workspace: one that a key takes
    /// elsewhere stays there.
    brought: [Option<MonitorName>; config::WORKSPACES.len()],
}

impl Screens {
    /// Where and at what scale this monitor was put, if it was.
    pub fn place(&self, name: &MonitorName) -> Option<&Put> {
        screens::of(&self.places, |p| &p.name, name)
    }

    /// The name of the monitor a workspace was given to.
    fn home(&self, workspace: usize) -> Option<&str> {
        let mut all = self.homes.iter();
        let found = all.find(|h| h.workspaces.contains(&workspace));
        found.map(|h| h.name.as_str())
    }
}

impl Monitors {
    /// The monitor that is there and meant by `name`.
    fn meant(&self, name: &str) -> Option<&MonitorName> {
        let there = || self.there().map(Monitor::name);
        let exact = there().find(|m| m.connector == name);
        exact.or_else(|| there().find(|m| screens::means(name, m)))
    }

    /// One of this identity that is there.
    fn known(&self, id: &MonitorId) -> Option<&MonitorName> {
        self.there().map(Monitor::name).find(|m| m.id == *id)
    }
}

impl Desktop {
    /// Where a monitor with no place of its own is to be put: right of all
    /// but `number` as they were placed, whatever their scales are now.
    pub fn free_place(&self, number: u32) -> Point {
        let others = self.monitors.there().filter(|m| m.number != number);
        let last = others.map(Monitor::home_bounds).max_by_key(Rect::right);
        last.map_or(Point::default(), screens::beside)
    }

    /// Where the backend put monitor `number`, if it is this one.
    pub fn given_place(&self, number: u32, name: &MonitorName) -> Option<Point> {
        let monitor = self.monitors.get(number).filter(|m| m.there())?;
        (monitor.name == *name).then_some(monitor.given.0)
    }

    pub fn set_accents(&mut self, accents: Vec<Accents>) {
        self.monitors.screens.accents = accents;
    }

    /// Puts the monitors where these say, each at its scale; those not named
    /// where their backend would have them, or beside.
    pub fn set_places(&mut self, places: Vec<Put>) {
        self.monitors.screens.places = places;
        // For the sizes they are to have: a display may yet have to be set.
        for at in 0..self.monitors.list.len() {
            let wanted = self.monitors.wanted_size(self.monitors.list[at].number);
            let monitor = &mut self.monitors.list[at];
            monitor.said = wanted.unwrap_or(monitor.window);
        }
        self.monitors.chosen.forget_own();
        for at in 0..self.monitors.list.len() {
            self.rescale(at);
        }
        self.settle_monitors();
    }

    /// The monitor of this name hosts the workspaces whose own is missing;
    /// the config's does if there is none of it. A session nothing was opened
    /// in yet starts on it.
    pub fn set_primary(&mut self, name: Option<String>) {
        self.monitors.screens.primary = name;
        self.follow_screens();
        let chosen = self.monitors.screens.primary.as_deref();
        let there = chosen.and_then(|name| self.monitors.meant(name)).cloned();
        if let Some(name) = there.filter(|_| self.opened == 0) {
            let bounds = self.monitors.named(&name.connector).map(Monitor::bounds);
            if let Some(r) = bounds {
                self.warp(Point {
                    x: r.loc.x + r.size.w / 2,
                    y: r.loc.y + r.size.h / 2,
                });
            }
            self.apply(Action::FocusMonitor(name));
        }
    }

    /// The workspaces belong to the monitors these say; those not named to
    /// the ones the config gives them to.
    pub fn set_homes(&mut self, homes: Vec<Homes>) {
        self.monitors.screens.homes = homes;
        self.follow_screens();
    }

    /// Workspaces belong to no monitor until something is on them, or again to
    /// those that the config and `set_homes` say.
    pub fn set_free(&mut self, on: bool) {
        self.apply(Action::Tune(Tune::FreeWorkspaces(on)));
        if !on {
            self.monitors.screens.brought = Default::default();
            self.follow_screens();
        } else if self.opened == 0 && self.returning.is_none() {
            self.apply(Action::StartFree);
        }
    }

    /// Monitors came, went or changed: each gets its place, and what depends
    /// on which are there is told anew.
    pub(super) fn settle_monitors(&mut self) {
        self.put_all();
        self.spread();
        self.follow_screens();
    }

    /// Notes where each monitor was meant to be, and for which size and scale.
    fn put_all(&mut self) {
        let monitors = &mut self.monitors;
        for at in 0..monitors.list.len() {
            let usual = monitors.usual_size(monitors.list[at].number);
            let monitor = &mut monitors.list[at];
            let (home, base) = monitor.given;
            let given = (home, base, usual.unwrap_or(monitor.window));
            let put = monitors.screens.place(&monitor.name);
            let put = put.map(|p| (p.at, p.scale, monitor.said));
            (monitor.home, monitor.base, monitor.meant) = put.unwrap_or(given);
        }
        if monitors.screens.places.is_empty() {
            return;
        }
        let placed = |m: &Monitor| monitors.screens.place(&m.name).is_some();
        let lie: Vec<_> = monitors
            .there()
            .map(|m| (m.home_bounds(), placed(m)))
            .collect();
        let there = monitors.list.iter_mut().filter(|m| m.there());
        for (monitor, at) in there.zip(screens::apart(&lie)) {
            monitor.home = at;
        }
    }

    fn follow_screens(&mut self) {
        self.follow_primary();
        if self.layout.config().free_workspaces {
            return;
        }
        for at in 0..config::WORKSPACES.len() {
            self.follow_home(at);
        }
    }

    fn follow_primary(&mut self) {
        let chosen = self.monitors.screens.primary.as_deref();
        let there = chosen.and_then(|name| self.monitors.meant(name));
        let primary = there.map_or_else(
            || (config::identity(config::PRIMARY), None),
            |m| (m.id.clone(), Some(m.connector.clone())),
        );
        let now = self.layout.config();
        if now.primary.as_ref() != Some(&primary.0) || now.primary_on != primary.1 {
            let (id, on) = primary;
            self.apply(Action::Tune(Tune::Primary(id, on)));
        }
    }

    /// Brings a workspace to the monitor it was given to, once that is
    /// there; back to the config's when it is given to none any more.
    fn follow_home(&mut self, workspace: usize) {
        let screens = &self.monitors.screens;
        let brought = screens.brought[workspace].as_ref();
        let given = screens.home(workspace);
        let to = match (given, brought) {
            (Some(name), _) => self.monitors.meant(name),
            (None, Some(_)) => {
                let home = config::identity(config::WORKSPACES[workspace].1);
                self.monitors.known(&home)
            }
            (None, None) => None,
        };
        let Some(to) = to.filter(|&to| Some(to) != brought).cloned() else {
            return;
        };
        self.monitors.screens.brought[workspace] = given.is_some().then(|| to.clone());
        self.apply(Action::MoveWorkspaceToMonitor {
            workspace: WorkspaceId(workspace),
            monitor: to,
        });
    }
}
