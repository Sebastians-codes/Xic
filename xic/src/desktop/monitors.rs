//! The monitors: as their backends report them, in their own pixels, with
//! the place, scale and logical size the layout and the clients speak of. The
//! pointer and where windows are said to be are in the coordinates of all
//! monitors; only a monitor's scene is in its own.

pub mod modes;
mod placing;
mod scales;
mod scaling;
pub mod screens;
mod spread;

pub(super) use placing::Screens;

use layout::{Action, MonitorId, MonitorInfo, MonitorName, Point, Rect, Size};

use super::Desktop;
use crate::backend::Event;
use crate::render::scale;
use crate::server::OutputInfo;

/// The number of the monitor a backend that has one reports without saying
/// which: the nested window, or the headless screen.
pub const OWN: u32 = 0;
/// What that monitor is called.
const OWN_CONNECTOR: &str = "nested";
/// What a monitor is taken to refresh at until the display says, in mHz.
const REFRESH: i32 = 60_000;
/// More monitors than any machine drives.
const MOST: usize = 16;

/// A monitor a backend plugs in; number [`OWN`] says who its own is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plug {
    /// The backend's number for it.
    pub number: u32,
    pub connector: String,
    pub id: MonitorId,
    /// In its own pixels.
    pub window: Size,
    /// Among all, in logical pixels.
    pub origin: Point,
    /// In 120ths.
    pub scale: u32,
    /// Millihertz.
    pub refresh: i32,
}

#[derive(Debug)]
pub struct Monitor {
    number: u32,
    name: MonitorName,
    window: Size,
    /// Where it lies now.
    origin: Point,
    /// Where its backend put it, and the scale that was meant for.
    given: (Point, u32),
    /// The same of where the user did, if they did.
    home: Point,
    base: u32,
    /// The size in its own pixels that `home` is meant for, and the one it
    /// was to have as the user last said where it lies.
    meant: Size,
    said: Size,
    scale: u32,
    refresh: i32,
    /// `window` in logical pixels; nothing until the backend says.
    size: Size,
    /// What of it is left for the windows, in its own coordinates; all of it
    /// if `None`.
    work: Option<Rect>,
}

impl Monitor {
    fn own() -> Self {
        Monitor::new(&Plug {
            number: OWN,
            connector: OWN_CONNECTOR.to_owned(),
            id: MonitorId::new("xic", "nested", "0"),
            window: Size::default(),
            origin: Point::default(),
            scale: scale::ONE,
            refresh: REFRESH,
        })
    }

    fn new(plug: &Plug) -> Self {
        let base = plug.scale.clamp(scale::ONE, scale::MOST);
        Monitor {
            number: plug.number,
            name: MonitorName {
                id: plug.id.clone(),
                connector: plug.connector.clone(),
            },
            window: plug.window,
            origin: plug.origin,
            given: (plug.origin, base),
            home: plug.origin,
            base,
            meant: plug.window,
            said: plug.window,
            scale: base,
            refresh: plug.refresh.max(1),
            size: Size::default(),
            work: None,
        }
    }

    /// Whether the backend has said how large it is.
    fn there(&self) -> bool {
        self.size.w > 0 && self.size.h > 0
    }

    pub fn number(&self) -> u32 {
        self.number
    }

    pub fn name(&self) -> &MonitorName {
        &self.name
    }

    pub fn connector(&self) -> &str {
        &self.name.connector
    }

    /// In logical pixels.
    pub fn size(&self) -> Size {
        self.size
    }

    /// Where it is among all.
    pub fn origin(&self) -> Point {
        self.origin
    }

    pub fn scale(&self) -> u32 {
        self.scale
    }

    /// In mHz.
    pub fn refresh(&self) -> i32 {
        self.refresh
    }

    /// Its own pixels.
    pub fn window(&self) -> Size {
        self.window
    }

    /// Where it lies among all.
    pub fn bounds(&self) -> Rect {
        Rect::new(self.origin.x, self.origin.y, self.size.w, self.size.h)
    }

    /// Where it was put, as large as it was meant to be there.
    fn home_bounds(&self) -> Rect {
        let size = scale::logical_size(self.meant, self.base);
        Rect::new(self.home.x, self.home.y, size.w, size.h)
    }

    pub fn contains(&self, at: Point) -> bool {
        let r = self.bounds();
        (r.loc.x..r.right()).contains(&at.x) && (r.loc.y..r.bottom()).contains(&at.y)
    }

    /// As clients are to see it.
    pub fn output(&self) -> OutputInfo {
        OutputInfo {
            name: self.name.connector.clone(),
            make: self.name.id.make.clone(),
            model: self.name.id.model.clone(),
            serial: self.name.id.serial.clone(),
            position: (self.origin.x, self.origin.y),
            size: (self.size.w, self.size.h),
            window: (self.window.w, self.window.h),
            scale: self.scale,
            refresh: self.refresh,
            number: self.number,
        }
    }

    fn info(&self) -> MonitorInfo {
        let whole = self.bounds();
        let work = self.work.map_or(whole, |w| {
            let (x, y) = (w.loc.x + self.origin.x, w.loc.y + self.origin.y);
            Rect::new(x, y, w.size.w, w.size.h)
        });
        MonitorInfo {
            id: self.name.id.clone(),
            connector: self.name.connector.clone(),
            rect: whole,
            work,
        }
    }
}

/// Says whether a monitor of `list` other than `number` is on a connector.
fn held_but(list: &[Monitor], number: u32) -> impl Fn(&str) -> bool {
    move |connector| {
        let mut others = list.iter().filter(|m| m.number != number);
        others.any(|m| m.name.connector == connector)
    }
}

/// The backend's own monitor, there once it has a size, then those plugged in.
#[derive(Debug)]
pub(super) struct Monitors {
    list: Vec<Monitor>,
    /// Counts what changed of any, for those who tell clients.
    version: u64,
    chosen: scales::Chosen,
    screens: Screens,
    offers: modes::Offers,
    /// A monitor has been there before.
    any: bool,
}

impl Default for Monitors {
    fn default() -> Self {
        Monitors {
            list: vec![Monitor::own()],
            version: 0,
            chosen: scales::Chosen::default(),
            screens: Screens::default(),
            offers: modes::Offers::default(),
            any: false,
        }
    }
}

impl Monitors {
    pub fn own(&self) -> &Monitor {
        &self.list[0]
    }

    fn find(&self, number: u32) -> Option<usize> {
        self.list.iter().position(|m| m.number == number)
    }

    pub fn get(&self, number: u32) -> Option<&Monitor> {
        self.find(number).map(|at| &self.list[at])
    }

    /// Those that are there.
    pub fn there(&self) -> impl Iterator<Item = &Monitor> {
        self.list.iter().filter(|m| m.there())
    }

    pub fn named(&self, connector: &str) -> Option<&Monitor> {
        self.there().find(|m| m.name.connector == connector)
    }

    pub fn at(&self, point: Point) -> Option<&Monitor> {
        self.there().find(|m| m.contains(point))
    }

    /// Whether a monitor may be plugged in as `plug` says.
    fn admits(&self, plug: &Plug) -> bool {
        let taken = |m: &Monitor| m.number != plug.number && m.name.connector == plug.connector;
        let known = self.find(plug.number).is_some();
        plug.window.w > 0
            && plug.window.h > 0
            && !plug.connector.is_empty()
            && !self.list.iter().any(taken)
            && (known || self.list.len() < MOST)
    }
}

impl Desktop {
    /// The monitors that are there, the backend's own first.
    pub fn monitors(&self) -> impl Iterator<Item = &Monitor> {
        self.monitors.there()
    }

    pub fn monitor(&self, number: u32) -> Option<&Monitor> {
        self.monitors.there().find(|m| m.number == number)
    }

    /// What the user chose of them.
    pub(super) fn screens(&self) -> &Screens {
        &self.monitors.screens
    }

    pub fn monitor_at(&self, point: Point) -> Option<&Monitor> {
        self.monitors.at(point)
    }

    /// The one with the keyboard's focus.
    pub fn focused_monitor(&self) -> Option<&Monitor> {
        let focused = self.layout.focused_info()?;
        self.monitors.named(&focused.connector)
    }

    /// Counts the changes of any monitor.
    pub fn monitors_version(&self) -> u64 {
        self.monitors.version
    }

    /// The size of the backend's own monitor, in logical pixels.
    pub fn size(&self) -> Size {
        self.monitors.own().size
    }

    /// Whether `at` is off the window xic has in a host's session. On
    /// hardware there is none: a display has its number then, and its name.
    pub fn off_window(&self, at: Point) -> bool {
        let own = self.monitors.own();
        own.connector() == OWN_CONNECTOR && own.there() && !own.contains(at)
    }

    /// The scale of the first monitor there is, the backend's own if it is,
    /// in 120ths.
    pub fn scale(&self) -> u32 {
        let first = self.monitors.there().next();
        first.unwrap_or_else(|| self.monitors.own()).scale
    }

    pub(super) fn resize(&mut self, number: u32, window: Size) {
        if let Some(at) = self.monitors.find(number) {
            let monitor = &mut self.monitors.list[at];
            (monitor.window, monitor.said) = (window, window);
            self.fit(at);
            self.settle_monitors();
        }
    }

    /// Plugs a monitor in, or changes a plugged one. False if there can be
    /// no such monitor.
    pub fn plug(&mut self, plug: &Plug) -> bool {
        if !self.monitors.admits(plug) {
            return false;
        }
        let fresh = Monitor::new(plug);
        let at = match self.monitors.find(plug.number) {
            Some(at) => {
                // Another monitor on the same number: the old one went.
                if self.monitors.list[at].name != fresh.name {
                    self.disconnect(at);
                    self.monitors.list[at] = fresh;
                } else {
                    let old = &mut self.monitors.list[at];
                    (old.window, old.origin) = (fresh.window, fresh.origin);
                    (old.given, old.refresh) = (fresh.given, fresh.refresh);
                    old.size = Size::default();
                }
                at
            }
            None => {
                self.monitors.list.push(fresh);
                self.monitors.list.len() - 1
            }
        };
        self.rescale(at);
        self.settle_monitors();
        true
    }

    /// A plugged monitor is gone; its workspaces move to another. Number
    /// [`OWN`] stands empty then, until one takes it: the others stay as
    /// they are. The last one there is stays as [`OWN`], showing nothing, and
    /// a waiting lock is not confirmed. A host's window is never unplugged.
    pub fn unplug(&mut self, number: u32) {
        let hosted = number == OWN && self.monitors.own().connector() == OWN_CONNECTOR;
        let Some(at) = self.monitors.find(number).filter(|_| !hosted) else {
            return;
        };
        if self.monitors.there().all(|m| m.number == number) {
            self.stay_as_own(at);
            return;
        }
        if self.over == Some(number) {
            self.lose_pointer();
        }
        self.disconnect(at);
        if number == OWN {
            self.monitors.list[at] = Monitor::own();
        } else {
            self.monitors.list.remove(at);
        }
        self.monitors.offers_none(number);
        self.settle_monitors();
    }

    /// The monitor at `at` is number [`OWN`] from now on, in the empty one's
    /// place.
    fn stay_as_own(&mut self, at: usize) {
        if at == 0 {
            return;
        }
        let mut last = self.monitors.list.remove(at);
        let number = std::mem::replace(&mut last.number, OWN);
        self.monitors.list[0] = last;
        if self.over == Some(number) {
            self.over = Some(OWN);
        }
        self.monitors.offers_none(number);
        self.monitors.version += 1;
        self.dirty = true;
    }

    fn disconnect(&mut self, at: usize) {
        let monitor = &self.monitors.list[at];
        if monitor.there() {
            let name = monitor.name.clone();
            self.monitors.version += 1;
            self.apply(Action::DisconnectMonitor(name));
        }
    }

    /// Tells the layout of a monitor as it is now.
    fn connect(&mut self, at: usize) {
        let info = self.monitors.list[at].info();
        self.apply(Action::ConnectMonitor(info));
    }

    /// Gives the layout the logical size a monitor's pixels and scale make.
    fn fit(&mut self, at: usize) {
        let monitor = &mut self.monitors.list[at];
        let size = scale::logical_size(monitor.window, monitor.scale);
        // The place, the rate and the scale are told whether or not the size
        // changed.
        self.monitors.version += 1;
        self.dirty = true;
        if size == monitor.size {
            return;
        }
        (monitor.size, monitor.work) = (size, None);
        if !monitor.there() {
            return;
        }
        self.connect(at);
        if !std::mem::replace(&mut self.monitors.any, true) {
            for _ in 0..self.options.demo {
                self.apply(Action::OpenWindow);
            }
        }
    }

    /// Puts the backend's own monitor at `origin` among all, until a backend
    /// can say where its monitors are.
    pub fn set_origin(&mut self, origin: Point) {
        let own = &mut self.monitors.list[0];
        if origin != own.given.0 {
            (own.given.0, own.origin) = (origin, origin);
            self.monitors.version += 1;
            if own.there() {
                self.connect(0);
                self.settle_monitors();
            }
        }
    }

    /// The windows tile within `work`, in the monitors' coordinates, on the
    /// monitor of this connector from now on.
    pub fn set_work_area(&mut self, connector: &str, work: Rect) {
        let named = self
            .monitors
            .list
            .iter()
            .position(|m| m.connector() == connector);
        let Some(at) = named.filter(|&at| self.monitors.list[at].there()) else {
            return;
        };
        let monitor = &mut self.monitors.list[at];
        let (x, y) = (work.loc.x - monitor.origin.x, work.loc.y - monitor.origin.y);
        let local = Rect::new(x, y, work.size.w, work.size.h);
        let whole = Rect::new(0, 0, monitor.size.w, monitor.size.h);
        if monitor.work.unwrap_or(whole) != local {
            monitor.work = Some(local);
            self.connect(at);
        }
    }

    /// A display says a refresh takes this many nanoseconds; 0 if that
    /// varies.
    pub(super) fn measured(&mut self, number: u32, nanoseconds: u32) {
        let Some(at) = self.monitors.find(number).filter(|_| nanoseconds > 0) else {
            return;
        };
        let nanoseconds = u64::from(nanoseconds);
        // To the nearest: 6059138 ns is the panel's 165.040 Hz.
        let millihertz = (1_000_000_000_000 + nanoseconds / 2) / nanoseconds;
        let millihertz = i32::try_from(millihertz).unwrap_or(i32::MAX);
        let refresh = &mut self.monitors.list[at].refresh;
        // Small differences between measurements are no new mode.
        if millihertz.abs_diff(*refresh).saturating_mul(200) > refresh.unsigned_abs() {
            *refresh = millihertz;
            self.monitors.version += 1;
        }
    }

    /// An event of monitor `number` with its positions as the monitors have
    /// them: logical pixels, among all.
    pub fn in_logical(&self, number: u32, event: Event) -> Event {
        let Event::Pointer { x, y } = event else {
            return event;
        };
        let Some(monitor) = self.monitors.get(number) else {
            return event;
        };
        let on = |v: i32, from: i32| scale::logical(v, monitor.scale).saturating_add(from);
        Event::Pointer {
            x: on(x, monitor.origin.x),
            y: on(y, monitor.origin.y),
        }
    }

    /// Where the pointer is in the own pixels of the backend's own monitor,
    /// while it is on that one.
    pub fn pointer_on_window(&self) -> Option<(i32, i32)> {
        let own = self.monitors.own();
        let at = self.pointer.filter(|_| self.over == Some(OWN))?;
        let on = |v: i32, from: i32| scale::physical(v.saturating_sub(from), own.scale);
        Some((on(at.x, own.origin.x), on(at.y, own.origin.y)))
    }
}

#[cfg(test)]
mod tests;
