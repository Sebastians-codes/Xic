//! Alt+Tab's cards on the desktop: when they come and go, which windows they
//! show, and how they are drawn. Nothing is there, or due, while no one
//! chooses. Icons and titles are the shell's.

use std::time::Duration;

use layout::{Rect, Size, WindowId, Zoom};

use crate::config::{OVERVIEW_BACKDROP_EDGE, OVERVIEW_BACKDROP_LINE};
use crate::desktop::Desktop;
use crate::desktop::clients::Clients;
use crate::desktop::switcher::cards::{APART, Cards, DOT, DOTS, RING};
use crate::desktop::switching::previews::Previews;
use crate::render::blur::{Blur, grown};
use crate::render::scene::{self, Backdrop, Content, Element, Paint, Plane, Scene, SurfaceKey};
use crate::server::{CardsInfo, ClientId, WindowRef};
use crate::surface::SurfaceId;

/// A choice made sooner than this shows no cards.
pub(in crate::desktop) const WAIT: Duration = Duration::from_millis(120);
/// How long they take to come in.
const FADE: Duration = Duration::from_millis(100);
const PANEL: u32 = 0x16_161e;
/// How much of the panel's colour covers what is behind, blurred or not.
const OVER_BLUR: f32 = 0.6;
const ALONE: f32 = 0.92;
pub(in crate::desktop) const PANEL_RADIUS: i32 = 20;
const PICTURE_RADIUS: i32 = 10;
/// The marks where there are more windows than cards.
const MORE: (u32, f32) = (0xff_ffff, 0.7);

#[derive(Debug, Default)]
pub(in crate::desktop) struct Shown {
    /// When they are to come, while one chooses without them.
    due: Option<Duration>,
    /// Since when they are there.
    since: Option<Duration>,
    /// They are to be drawn once more as they come in.
    coming: bool,
    /// The number of the monitor they are on.
    monitor: u32,
    cards: Cards<WindowId>,
    /// Reused: the windows chosen among and their sizes.
    sizes: Vec<(WindowId, Size)>,
    /// The clients' windows told to draw for their cards.
    peeked: Vec<WindowRef>,
    /// Room to list those that are to draw.
    wanted: Vec<WindowId>,
    kept: Kept,
    /// Windows drawn small on the shell's own surfaces.
    pub(in crate::desktop) previews: Previews,
    /// Buttons pressed at the cards: their release is no client's either.
    taken: Vec<u32>,
}

/// Whether the shell's titles may have one of a window hidden from shares.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(in crate::desktop) enum Kept {
    #[default]
    No,
    /// Such a window has a title now.
    Titled,
    /// None has any more, which the shell is yet to be told.
    Untold,
    /// It was told, but what it drew may be from before: as many changes of
    /// its titles had been seen then.
    Since(u64),
}

impl Kept {
    /// Such a window has a title now, or none has; the shell has changed its
    /// titles `changes` times.
    pub fn note(&mut self, titled: bool, changes: u64) {
        *self = match *self {
            _ if titled => Kept::Titled,
            Kept::Titled => Kept::Untold,
            Kept::Since(then) if then != changes => Kept::No,
            kept => kept,
        };
    }

    /// Whether the shell, told of all by now, has yet to be asked for titles
    /// without those of hidden windows; it is then, `changes` counted so far.
    pub fn outdated(&mut self, changes: u64) -> bool {
        let untold = *self == Kept::Untold;
        if untold {
            *self = Kept::Since(changes);
        }
        untold
    }

    /// Whether the titles are to be kept from shares.
    pub fn any(self) -> bool {
        self != Kept::No
    }
}

impl Shown {
    pub fn due(&self) -> Option<Duration> {
        self.due
    }

    pub fn coming(&self) -> bool {
        self.coming
    }

    /// Whether the cards are up, on any monitor.
    pub fn any(&self) -> bool {
        self.since.is_some()
    }

    pub fn on(&self, monitor: u32) -> bool {
        self.since.is_some() && self.monitor == monitor
    }

    /// Forgets the buttons held: their releases go elsewhere.
    pub fn forget_buttons(&mut self) {
        self.taken.clear();
    }

    /// How far they have come in, 0 to 1.
    fn strength(&self, now: Duration) -> f32 {
        let gone = self.since.map_or(Duration::ZERO, |s| now.saturating_sub(s));
        match self.coming {
            true => (gone.as_secs_f32() / FADE.as_secs_f32()).min(1.0),
            false => 1.0,
        }
    }
}

impl Desktop {
    /// Has the cards show the choice as it is now, or go with it. For after
    /// anything that may have changed it.
    pub(in crate::desktop) fn follow_choice(&mut self) {
        let Some(chosen) = self.switcher.chosen() else {
            return self.hide_cards();
        };
        if self.shown.since.is_none() && self.shown.due.is_none() {
            self.shown.due = Some(self.now + WAIT);
        }
        if self.shown.since.is_some() {
            self.lay_out_cards(chosen);
        }
    }

    /// Shows them, once the choice has lasted.
    pub(in crate::desktop) fn cards_due(&mut self) {
        if self.shown.due.is_none_or(|due| due > self.now) {
            return;
        }
        self.shown.due = None;
        let Some(chosen) = self.switcher.chosen() else {
            return;
        };
        let Some(monitor) = self.focused_monitor().map(|m| m.number()) else {
            return;
        };
        self.shown.monitor = monitor;
        self.shown.since = Some(self.now);
        self.shown.coming = self.animate;
        self.lay_out_cards(chosen);
    }

    /// A refresh of their monitor while they come in.
    pub(in crate::desktop) fn cards_frame(&mut self) {
        if self.shown.coming {
            let since = self.shown.since.unwrap_or_default();
            // Once more after that, as they stay.
            self.shown.coming = self.now < since + FADE;
            self.dirty = true;
        }
    }

    fn hide_cards(&mut self) {
        self.shown.due = None;
        if self.shown.since.take().is_some() {
            self.shown.coming = false;
            self.shown.cards.shown.clear();
            self.peek_at_cards();
            (self.dirty, self.changed) = (true, true);
        }
    }

    fn lay_out_cards(&mut self, chosen: WindowId) {
        let Some(monitor) = self.monitors.get(self.shown.monitor) else {
            return self.hide_cards();
        };
        let size = monitor.size();
        let layout = &self.layout;
        let sized = |&w: &WindowId| {
            let placed = layout.placement(w).map(|p| p.rect.size);
            Some((w, placed.or_else(|| layout.minimized_size(w))?))
        };
        self.shown.sizes.clear();
        let row = self.switcher.row().iter().filter_map(sized);
        self.shown.sizes.extend(row);
        let at = self.shown.sizes.iter().position(|&(w, _)| w == chosen);
        let at = at.unwrap_or(usize::MAX);
        self.shown.cards.lay_out(size, &self.shown.sizes, at);
        self.peek_at_cards();
        (self.dirty, self.changed) = (true, true);
    }

    /// Writes for the shell where the cards' titles go.
    pub(in crate::desktop) fn write_cards(&self, into: &mut CardsInfo) {
        into.output.clear();
        into.titles.clear();
        (into.chosen, into.overview) = (0, false);
        let monitor = self.monitors.get(self.shown.monitor);
        let Some(monitor) = monitor.filter(|m| self.shown.on(m.number())) else {
            self.write_overview_titles(into);
            if into.output.is_empty() {
                self.write_pin_title(into);
            }
            return;
        };
        into.output.push_str(monitor.connector());
        let chosen = self.switcher.chosen();
        into.chosen = chosen.map_or(0, |w| self.number_of(w));
        let cards = self.shown.cards.shown.iter();
        let titles = cards.map(|c| (self.number_of(c.window), c.title));
        into.titles.extend(titles);
    }

    /// Notes whether a window with a title, on a card or in an overview, is
    /// one `hidden` from shares. The shell has changed its titles `changes`
    /// times.
    pub(crate) fn note_hidden_titles(&mut self, changes: u64, hidden: impl Fn(WindowRef) -> bool) {
        let carded = self.shown.peeked.iter().any(|&w| hidden(w));
        let titled = self.overview_titles_any(&hidden) || self.pin_title_any(&hidden);
        self.shown.kept.note(carded || titled, changes);
    }

    /// See [`Kept::outdated`].
    pub(crate) fn titles_outdated(&mut self, changes: u64) -> bool {
        self.shown.kept.outdated(changes)
    }

    /// Whether the titles are to be kept from shares.
    pub(crate) fn titles_kept(&self) -> bool {
        self.shown.kept.any()
    }

    /// Has the windows on cards, on the panel that asks what to record and on
    /// the shell's own surfaces draw though hidden, and no others.
    pub(in crate::desktop) fn peek_at_cards(&mut self) {
        let mut peeked = std::mem::take(&mut self.shown.peeked);
        let cards = self.shown.cards.shown.iter().map(|c| c.window);
        let mut wanted = std::mem::take(&mut self.shown.wanted);
        wanted.clear();
        let previews = self.shown.previews.windows();
        wanted.extend(cards.chain(self.choice_windows()).chain(previews));
        let clients = &mut self.clients;
        let has = |clients: &Clients, window: WindowRef| {
            wanted.iter().any(|&c| clients.of(c) == Some(window))
        };
        peeked.retain(|&window| {
            let stays = has(clients, window);
            if !stays {
                clients.peek(window, false);
            }
            stays
        });
        for &card in &wanted {
            if let Some(window) = clients.of(card).filter(|w| !peeked.contains(w)) {
                clients.peek(window, true);
                peeked.push(window);
            }
        }
        self.shown.peeked = peeked;
        self.shown.wanted = wanted;
    }

    /// A button while one chooses: a press on a card goes to its window. No
    /// client gets any of it. Whether it was taken.
    pub(in crate::desktop) fn card_button(&mut self, code: u32, pressed: bool) -> bool {
        if !pressed {
            let taken = &mut self.shown.taken;
            let at = taken.iter().position(|&c| c == code);
            return at.map(|at| taken.swap_remove(at)).is_some();
        }
        if self.shown.since.is_none() {
            return false;
        }
        self.shown.taken.push(code);
        let on = self.over.filter(|&n| self.shown.on(n));
        let monitor = on.and_then(|n| self.monitors.get(n));
        if let Some((at, monitor)) = self.pointer.zip(monitor) {
            let origin = monitor.origin();
            let hit = self.shown.cards.at(at.x - origin.x, at.y - origin.y);
            if hit.is_some_and(|window| self.switcher.pick(window)) {
                self.end_switch(true);
            }
        }
        true
    }

    /// Appends the cards to the picture of the monitor they are on.
    pub(in crate::desktop) fn draw_cards(
        &self,
        number: u32,
        scene: &mut Scene,
        mut contents: impl FnMut(WindowRef, Rect, bool, &mut Vec<Element>),
        mut layers: impl FnMut(Plane, &mut Vec<Element>),
    ) {
        let monitor = self.monitors.get(number).filter(|_| self.shown.on(number));
        let Some(monitor) = monitor else {
            return;
        };
        let from = scene.elements.len();
        let out = &mut scene.elements;
        let look = self.look_on(monitor);
        panel(out, self.shown.cards.panel, look.blur);
        let chosen = self.switcher.chosen();
        for card in &self.shown.cards.shown {
            let (window, size) = (card.window, card.picture.size);
            let picture = self.draw_small(window, size, card.picture, out, &mut contents);
            out.push(edge(picture));
            if chosen == Some(card.window) {
                let around = grown(picture, RING + APART);
                out.push(scene::ring(
                    &look,
                    around,
                    PICTURE_RADIUS + RING + APART,
                    RING,
                ));
            }
        }
        for mark in self.shown.cards.more.into_iter().flatten() {
            dots(out, mark);
        }
        let titles = out.len();
        layers(Plane::Titles, out);
        scene::shift(&mut out[titles..], monitor.origin());
        let strength = self.shown.strength(self.now);
        for element in &mut out[from..] {
            element.opacity *= strength;
        }
    }

    /// Appends a window drawn small to fit `into`, and says where it is. One
    /// with no place in the layout is taken to be `size` large.
    pub(in crate::desktop) fn draw_small(
        &self,
        window: WindowId,
        size: Size,
        into: Rect,
        out: &mut Vec<Element>,
        contents: &mut impl FnMut(WindowRef, Rect, bool, &mut Vec<Element>),
    ) -> Rect {
        let placed = self.layout.placement(window);
        let size = placed.map_or(size, |p| p.rect.size);
        let whole = Rect::new(0, 0, size.w, size.h);
        let from = out.len();
        match (
            self.paint(window, &|_| scene::Own::default()),
            self.clients.of(window),
        ) {
            (Paint::Client(_), Some(client)) => {
                if placed.is_some_and(|p| p.fullscreen) {
                    let black = crate::config::WINDOW_BACKGROUND;
                    out.push(Element::new(Content::Fill, whole, black));
                }
                contents(client, whole, false, out);
            }
            (Paint::Demo { colour, number }, _) => {
                out.push(Element::new(Content::Fill, whole, colour));
                let number = Content::Number(number);
                out.push(Element::new(number, whole, crate::config::WINDOW_NUMBER));
            }
            _ => {}
        }
        let zoom = Zoom::fit(whole, into);
        scene::zoomed(out, from, zoom);
        let picture = zoom.rect(whole);
        for element in &mut out[from..] {
            element.clip = Some(picture);
            element.corner_radius = PICTURE_RADIUS;
        }
        picture
    }
}

/// The faint line just inside a picture, as around the overview's rows: a
/// dark window stands out from the panel by it.
pub(in crate::desktop) fn edge(picture: Rect) -> Element {
    let (colour, opacity) = OVERVIEW_BACKDROP_EDGE;
    let line = Content::Border(OVERVIEW_BACKDROP_LINE.0);
    let mut edge = Element::new(line, picture, colour);
    (edge.opacity, edge.corner_radius) = (opacity, PICTURE_RADIUS);
    edge
}

/// The mark that the row goes on where it is.
fn dots(out: &mut Vec<Element>, mark: Rect) {
    let (colour, opacity) = MORE;
    for at in 0..DOTS {
        let rect = Rect::new(mark.loc.x + 2 * DOT * at, mark.loc.y, DOT, DOT);
        let mut dot = Element::new(Content::Fill, rect, colour);
        (dot.opacity, dot.corner_radius) = (opacity, DOT / 2);
        out.push(dot);
    }
}

impl Desktop {
    /// Whether what draws the monitors can blur, as its backend says.
    pub fn renderer_blurs(&mut self, can: bool) {
        self.dirty |= std::mem::replace(&mut self.blur_drawn, can) != can;
    }
}

/// What lies behind the cards, over a blur of what is there if that is on and
/// can be drawn: without one the panel alone keeps the titles readable.
pub(in crate::desktop) fn panel(out: &mut Vec<Element>, area: Rect, blur: Blur) {
    if blur.on {
        // A name no client's surface has, nor a cursor's picture.
        let key = SurfaceKey {
            client: ClientId::made(u32::MAX),
            surface: SurfaceId::made(u32::MAX),
        };
        let content = Content::Backdrop(Backdrop { key, area, blur });
        let mut behind = Element::new(content, area, 0);
        behind.corner_radius = PANEL_RADIUS;
        out.push(behind);
    }
    let mut panel = Element::new(Content::Fill, area, PANEL);
    panel.corner_radius = PANEL_RADIUS;
    panel.opacity = if blur.on { OVER_BLUR } else { ALONE };
    out.push(panel);
}

#[cfg(test)]
mod tests;
