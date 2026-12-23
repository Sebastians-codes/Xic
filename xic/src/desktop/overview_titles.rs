//! The icon and title on each window of a resting overview: where they go,
//! and the dark strip they stand on. The shell draws them, on the surface it
//! draws Alt+Tab's titles on. Not while anything of it moves.

use layout::{Rect, WindowId, WorkspaceId, Zoom};

use super::Desktop;
use super::monitors::Monitor;
use super::switcher::cards::TITLE;
use crate::render::scene::{Content, Element, Plane};
use crate::server::{CardsInfo, WindowRef};

/// Between a strip and its window's edges.
pub(super) const INSET: i32 = 4;
/// Narrower, a strip holds no more than an icon.
pub(super) const NARROWEST: i32 = 60;
/// The dark ground the titles are light on, whatever the window shows.
const GROUND: u32 = 0x16_161e;
const STRENGTH: f32 = 0.85;
const RADIUS: i32 = 8;

/// The strip a title stands on, over `at`.
pub(super) fn strip(at: Rect) -> Element {
    let mut strip = Element::new(Content::Fill, at, GROUND);
    (strip.opacity, strip.corner_radius) = (STRENGTH, RADIUS);
    strip
}

impl Desktop {
    /// The monitor whose overview is open and at rest.
    pub(super) fn titled_monitor(&self) -> Option<&Monitor> {
        if !self.layout.overview_open() || self.layout.animating() || self.locked {
            return None;
        }
        let whole = |m: &&Monitor| self.layout.overview_progress(m.name()) == Some(1.0);
        self.monitors.there().find(whole)
    }

    /// The strips of `monitor`'s windows, at places on it: none for a window
    /// that is carried, too narrow, partly outside or under a float.
    fn title_strips<'a>(
        &'a self,
        monitor: &Monitor,
    ) -> impl Iterator<Item = (WindowId, Rect)> + 'a {
        let (origin, size) = (monitor.origin(), monitor.size());
        let carried = self.layout.carried_small().map(|c| c.0);
        let drawn = move |zoom: Zoom, window: WindowId| {
            let placed = self.layout.placement(window)?;
            Some(zoom.rect(placed.rect))
        };
        let rows = self.layout.workspaces().iter().enumerate();
        let rows = rows.filter_map(|(at, ws)| Some((self.layout.zoom(WorkspaceId(at))?, ws)));
        rows.flat_map(move |(zoom, ws)| {
            let tiled = ws.columns().iter().flat_map(|c| c.windows());
            let tiled = tiled.map(|&w| (w, 0));
            // With how many floats lie beneath it or are it.
            let floats = ws.floating().iter().enumerate();
            let floats = floats.map(|(at, &w)| (w, at + 1));
            tiled.chain(floats).filter_map(move |(window, below)| {
                let r = drawn(zoom, window).filter(|_| carried != Some(window))?;
                let strip = Rect::new(
                    r.loc.x + INSET,
                    r.bottom() - TITLE - INSET,
                    r.size.w - 2 * INSET,
                    TITLE,
                );
                let under = |&f: &WindowId| drawn(zoom, f).is_some_and(|f| f.intersects(&strip));
                // What is carried is drawn elsewhere and covers nothing here.
                let mut over = ws.floating()[below..].iter();
                let hidden = over.any(|f| carried != Some(*f) && under(f));
                let at = Rect::new(
                    strip.loc.x - origin.x,
                    strip.loc.y - origin.y,
                    strip.size.w,
                    strip.size.h,
                );
                let inside =
                    at.loc.x >= 0 && at.loc.y >= 0 && at.right() <= size.w && at.bottom() <= size.h;
                (at.size.w >= NARROWEST && inside && !hidden).then_some((window, at))
            })
        })
    }

    /// Tells the shell where the overview's titles go, if there is one.
    pub(super) fn write_overview_titles(&self, into: &mut CardsInfo) {
        let Some(monitor) = self.titled_monitor() else {
            return;
        };
        let strips = self.title_strips(monitor);
        into.titles
            .extend(strips.map(|(window, at)| (self.number_of(window), at)));
        if !into.titles.is_empty() {
            into.output.push_str(monitor.connector());
            into.chosen = self.layout.focus().map_or(0, |w| self.number_of(w));
            into.overview = true;
        }
    }

    /// Whether a window that has a title in the overview is one `hidden`.
    pub(super) fn overview_titles_any(&self, hidden: impl Fn(WindowRef) -> bool) -> bool {
        self.titled_monitor().is_some_and(|monitor| {
            let mut strips = self.title_strips(monitor);
            strips.any(|(window, _)| self.clients.of(window).is_some_and(&hidden))
        })
    }

    /// Whether an overview has any title.
    pub(super) fn overview_has_titles(&self) -> bool {
        let monitor = self.titled_monitor();
        monitor.is_some_and(|m| self.title_strips(m).next().is_some())
    }

    /// Appends the titles of the overview of monitor `number` with their
    /// strips, among all monitors' places: none while the shell shows none.
    pub(super) fn append_overview_titles(
        &self,
        number: u32,
        out: &mut Vec<Element>,
        layers: &mut impl FnMut(Plane, &mut Vec<Element>),
    ) {
        let monitor = self.titled_monitor().filter(|m| m.number() == number);
        let Some(monitor) = monitor else {
            return;
        };
        let (from, origin) = (out.len(), monitor.origin());
        for (_, mut at) in self.title_strips(monitor) {
            at.loc.x += origin.x;
            at.loc.y += origin.y;
            out.push(strip(at));
        }
        let titles = out.len();
        if titles > from {
            layers(Plane::Titles, out);
        }
        if out.len() == titles {
            out.truncate(from);
        }
    }

    /// Has the shell told when the overview comes to rest or starts to move.
    pub(super) fn follow_titles(&mut self) {
        let titled = self.titled_monitor().is_some();
        if titled != self.titled {
            self.titled = titled;
            (self.dirty, self.changed) = (true, true);
        }
    }
}
