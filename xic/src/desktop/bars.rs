//! Titlebars: a bar over each window whose client draws none, with its title and what
//! minimizes, maximizes and closes it. The layout knows of none: its windows
//! have theirs within, and what a client is told and says is of the rest.
//! `look` draws them, `press` has what the pointer does there.

use layout::{Action, Placement, Rect, Size, WindowId};

use super::Desktop;
use crate::config::{TITLEBAR, TITLEBARS};
use crate::server::WindowRef;

mod look;
mod press;

/// What a bar has to press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Button {
    Minimize,
    Maximize,
    Close,
}

#[derive(Debug)]
pub(super) struct Bars {
    pub on: bool,
    /// The windows a rule says it of, and whether they have one.
    ruled: Vec<(WindowRef, bool)>,
    /// Those that draw their own, which get no second one.
    own: Vec<WindowRef>,
    /// Those that had one as they closed, while they are still drawn.
    closing: Vec<WindowRef>,
    pub(super) pointer: press::Pointer,
}

/// What of a window at `rect` its client draws, under a bar `high`.
fn beneath(rect: Rect, high: i32) -> Rect {
    let (x, y) = (rect.loc.x, rect.loc.y + high);
    Rect::new(x, y, rect.size.w, (rect.size.h - high).max(1))
}

impl Default for Bars {
    fn default() -> Self {
        Bars {
            on: TITLEBARS,
            ruled: Vec::new(),
            own: Vec::new(),
            closing: Vec::new(),
            pointer: press::Pointer::default(),
        }
    }
}

impl Bars {
    /// How high the bar of a client's window is, 0 with none.
    pub fn high(&self, window: WindowRef) -> i32 {
        let ruled = self.ruled.iter().find(|r| r.0 == window);
        let has = ruled.map_or_else(|| !self.own.contains(&window), |r| r.1);
        match self.on && has {
            true => TITLEBAR,
            false => 0,
        }
    }

    /// What a rule says of whether a window has one, if it does.
    pub fn rule(&mut self, window: WindowRef, ruled: Option<bool>) {
        if let Some(has) = ruled {
            self.ruled.retain(|r| r.0 != window);
            self.ruled.push((window, has));
        }
    }

    /// Whether its client draws one itself.
    pub fn owns(&mut self, window: WindowRef, own: bool) {
        self.own.retain(|&w| w != window);
        if own {
            self.own.push(window);
        }
    }

    /// What a client draws of its window at `rect`.
    pub fn content(&self, window: WindowRef, rect: Rect, fullscreen: bool) -> Rect {
        match self.high(window) {
            0 => rect,
            _ if fullscreen => rect,
            high => beneath(rect, high),
        }
    }

    /// The window has closed; `drawn` says its picture is still drawn.
    pub fn closed(&mut self, window: WindowRef, drawn: bool) {
        if drawn && self.high(window) > 0 {
            self.closing.push(window);
        }
        self.ruled.retain(|r| r.0 != window);
        self.own.retain(|&w| w != window);
    }

    /// What a closed window's kept picture takes of the place it had, and
    /// whether there was a bar over it.
    fn kept(&self, window: WindowRef, rect: Rect) -> (Rect, bool) {
        match self.closing.contains(&window) {
            true => (beneath(rect, TITLEBAR), true),
            false => (rect, false),
        }
    }

    pub fn forgotten(&mut self, window: WindowRef) {
        self.closing.retain(|&w| w != window);
    }
}

impl Desktop {
    /// How high the bar over a window is as it is now, 0 with none.
    fn bar_over(&self, window: WindowId, fullscreen: bool) -> i32 {
        let client = self.clients.of(window).filter(|_| !fullscreen);
        client.map_or(0, |w| self.clients.bars.high(w))
    }

    /// Where the layout has a window, and what its client draws there.
    pub(super) fn content_at(&self, window: WindowId) -> Option<(Placement, Rect)> {
        let placed = self.layout.placement(window)?;
        let high = self.bar_over(window, placed.fullscreen);
        Some((placed, beneath(placed.rect, high)))
    }

    /// What a window's client draws of it at `rect`.
    pub(super) fn content_in(&self, window: WindowId, rect: Rect) -> Rect {
        let placed = self.layout.placement(window);
        let fullscreen = placed.is_some_and(|p| p.fullscreen);
        beneath(rect, self.bar_over(window, fullscreen))
    }

    /// How large what a window's client draws is, also of one minimized.
    pub fn content_size(&self, window: WindowId) -> Option<Size> {
        if let Some((_, rect)) = self.content_at(window) {
            return Some(rect.size);
        }
        let size = self.layout.minimized_size(window)?;
        let rect = Rect {
            size,
            ..Rect::default()
        };
        Some(beneath(rect, self.bar_over(window, false)).size)
    }

    /// A window's size in the layout whose client draws this much.
    pub(super) fn with_bar(&self, window: WindowId, size: Size) -> Size {
        let covers = |p: Placement| p.fullscreen;
        let fullscreen = self.layout.placement(window).is_some_and(covers);
        let high = self.bar_over(window, fullscreen);
        Size {
            h: size.h + high,
            ..size
        }
    }

    /// The same of one that opens. A size of nothing stays that.
    pub(super) fn opening_with_bar(&self, size: Size, client: WindowRef) -> Size {
        let high = self.clients.bars.high(client);
        let h = if size.h > 0 { size.h + high } else { size.h };
        Size { h, ..size }
    }

    /// Every client's window gets a bar, or loses it: a tile's client then
    /// draws less, a float is larger.
    pub(super) fn set_titlebars(&mut self, on: bool) {
        if on == self.clients.bars.on {
            return;
        }
        let bar = |desktop: &Desktop, w| desktop.bar_over(w, false);
        let windows = self.clients.every();
        let had: Vec<i32> = windows.iter().map(|&w| bar(self, w)).collect();
        self.clients.bars.on = on;
        for (&window, had) in windows.iter().zip(had) {
            self.reframed(window, had);
        }
        (self.dirty, self.changed) = (true, true);
    }

    /// A rule says of an open window whether it has a bar.
    pub(super) fn rule_bar(&mut self, client: WindowRef, ruled: Option<bool>) {
        let had = self.clients.bars.high(client);
        self.clients.bars.rule(client, ruled);
        if let Some(window) = self.clients.window(client) {
            self.reframed(window, had);
        }
    }

    /// A window's client says of an open one whether it draws its own bar.
    pub(super) fn own_bar(&mut self, client: WindowRef, own: bool) {
        let had = self.clients.bars.high(client);
        self.clients.bars.owns(client, own);
        if let Some(window) = self.clients.window(client) {
            self.reframed(window, had);
        }
    }

    fn reframed(&mut self, window: WindowId, had: i32) {
        let by = self.bar_over(window, false) - had;
        if by != 0 {
            self.apply(Action::Reframe { window, by });
        }
    }
}

#[cfg(test)]
mod tests;
