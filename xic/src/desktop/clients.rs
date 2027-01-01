//! Clients' windows on the layout: their wishes become layout actions, and
//! what the layout then says about them becomes orders to the server.

mod places;

use std::time::Duration;

use layout::{Action, Effect, Point, Rect, Size, WindowId};

use self::places::Places;
use super::Desktop;
use super::bars::Bars;
use super::opens::Opens;
use super::settling::Settling;
use crate::server::{ClientId, NewSizes, Order, WindowRef, Wish};

/// What an action means for the keyboard of a window waiting to be taken in.
#[derive(Clone, Copy)]
pub(super) enum Deed {
    Closes,
    /// The user turns to a window, also one the layout had focused.
    Turns,
    Other,
}

impl Deed {
    pub fn of(action: &Action) -> Self {
        match action {
            Action::CloseWindow(_) => Deed::Closes,
            Action::Activate(_) | Action::PointerFocus(_) => Deed::Turns,
            _ => Deed::Other,
        }
    }
}

#[derive(Default)]
pub(super) struct Clients {
    /// The layout's name for each client window, and its app id's hash.
    windows: Vec<(WindowId, WindowRef, u64)>,
    /// The window being opened for a client right now.
    pub(super) arriving: Option<(WindowRef, u64)>,
    pub(super) opens: Opens,
    pub(super) bars: Bars,
    /// Nobody is to have the keyboard: Alt+Tab is choosing.
    held_back: bool,
    pub(super) settling: Settling,
    /// The client window the layout has focused.
    focused: Option<WindowRef>,
    orders: Vec<Order>,
    places: Places,
}

impl Clients {
    pub fn of(&self, window: WindowId) -> Option<WindowRef> {
        let found = self.windows.iter().find(|w| w.0 == window);
        found.map(|w| w.1)
    }

    /// The first window whose app id has this hash.
    pub(super) fn of_app(&self, app: u64) -> Option<WindowId> {
        let found = self.windows.iter().find(|w| w.2 == app);
        found.map(|w| w.0)
    }

    /// Every client window the layout has.
    pub(super) fn every(&self) -> Vec<WindowId> {
        self.windows.iter().map(|w| w.0).collect()
    }

    pub(super) fn window(&self, client: WindowRef) -> Option<WindowId> {
        let found = self.windows.iter().find(|w| w.1 == client);
        found.map(|w| w.0)
    }

    /// Passes on what a layout effect means for client windows. A request to
    /// close one that is not a client's is left to the caller.
    pub fn hear(&mut self, effect: Effect) {
        match effect {
            Effect::Opened(window) => {
                let client = self.arriving.take();
                self.windows.extend(client.map(|(c, app)| (window, c, app)));
            }
            Effect::Configure {
                window,
                size,
                fullscreen,
                floating,
            } => {
                let order = self.of(window).map(|window| {
                    let rect = Rect {
                        size,
                        ..Rect::default()
                    };
                    let size = self.bars.content(window, rect, fullscreen).size;
                    Order::Configure {
                        window,
                        size: (size.w, size.h),
                        fullscreen,
                        floating,
                    }
                });
                self.orders.extend(order);
            }
            Effect::Visibility { window, visible } => {
                let order = self.of(window);
                self.orders
                    .extend(order.map(|window| Order::Visible { window, visible }));
            }
            Effect::Focus(window) => {
                self.focused = window.and_then(|w| self.of(w));
                self.settling.keyboard = None;
                self.turn_keyboard();
            }
            Effect::RequestClose(window) => {
                self.orders.extend(self.of(window).map(Order::Close));
            }
            Effect::Redraw(_) | Effect::Animate(_) => {}
        }
    }

    /// Sends the keyboard where it is to be: to a waiting window, or else
    /// where the layout's focus is.
    fn turn_keyboard(&mut self) {
        let to = self.settling.keyboard.or(self.focused);
        self.orders
            .push(Order::Focus(to.filter(|_| !self.held_back)));
    }

    /// Takes the keyboard from every window, or lets it go back.
    pub fn hold_keyboard(&mut self, held_back: bool) {
        self.held_back = held_back;
        self.turn_keyboard();
    }

    /// Has a window draw for a small picture of it, or no longer.
    pub fn peek(&mut self, window: WindowRef, on: bool) {
        self.orders.push(Order::Peek { window, on });
    }

    /// Has a window draw for the pinned preview of it, or no longer.
    pub fn pin(&mut self, window: WindowRef, on: bool) {
        self.orders.push(Order::Pin { window, on });
    }

    /// What tells one app's windows from another's: the app id, or with none
    /// the client. xic's own are one app.
    pub fn app(&self, window: WindowId) -> (u64, Option<ClientId>) {
        match self.windows.iter().find(|w| w.0 == window) {
            Some(&(_, client, 0)) => (0, Some(client.client)),
            Some(&(_, _, app)) => (app, None),
            None => (0, None),
        }
    }

    /// Of the orders from `told` on, only the last word on the keyboard.
    fn say_keyboard_once(&mut self, told: usize) {
        let mut later = self.orders.split_off(told);
        later.retain(|o| !matches!(o, Order::Focus(_)));
        self.orders.append(&mut later);
        self.turn_keyboard();
    }

    /// The layout has done a deed, while the waiting window `held` had the
    /// keyboard, if one did.
    pub fn acted(&mut self, deed: Deed, held: Option<WindowRef>) {
        match deed {
            // Another window's going leaves the newest its keyboard.
            Deed::Closes if held.is_some() && self.settling.keyboard.is_none() => {
                self.settling.keyboard = held;
                self.turn_keyboard();
            }
            Deed::Turns if self.settling.keyboard.take().is_some() => self.turn_keyboard(),
            _ => {}
        }
    }

    /// Whether any client has a window.
    pub fn any(&self) -> bool {
        !self.windows.is_empty()
    }

    pub fn is_client(&self, window: WindowId) -> bool {
        self.of(window).is_some()
    }
}

impl Desktop {
    /// A client's window asks something.
    pub fn wish(&mut self, wish: Wish, now: Duration) {
        self.now = now;
        match wish {
            Wish::Shell(wish) => self.shell_wish(wish),
            Wish::Scale { monitor, scale } => self.set_scale_of(monitor, scale),
            Wish::Mapped {
                window,
                fullscreen,
                settle,
                mut about,
            } => match settle {
                true => {
                    // One coming back takes the keyboard from nobody.
                    if self.returns(&about) {
                        about.set.focus = Some(false);
                    }
                    self.clients.settling.wait(window, fullscreen, about, now);
                    self.clients.turn_keyboard();
                }
                false => {
                    self.arrive(window, fullscreen, about);
                }
            },
            Wish::App { window, app } => {
                let found = self.clients.windows.iter_mut().find(|w| w.1 == window);
                if let Some(found) = found {
                    found.2 = app;
                }
                self.clients.settling.named(window, app);
            }
            Wish::Resized {
                window,
                size,
                answer,
            } => {
                if let Some(window) = self.clients.window(window) {
                    let size = Size {
                        w: size.0,
                        h: size.1,
                    };
                    let size = self.with_bar(window, size);
                    self.apply(Action::ClientResized {
                        window,
                        size,
                        answer,
                    });
                }
            }
            Wish::Drawn { window, size } => {
                if let Some(window) = self.clients.window(window) {
                    let size = Size {
                        w: size.0,
                        h: size.1,
                    };
                    let size = self.with_bar(window, size);
                    if self.layout.drew_off(window, size) {
                        self.apply(Action::ClientDrew { window, size });
                    }
                }
            }
            Wish::Limits { window, min, max } => {
                if let Some(window) = self.clients.window(window) {
                    self.limit(window, min, max);
                }
            }
            Wish::Unmapped(client) => {
                if let Some(returning) = &mut self.returning {
                    returning.closed(client);
                }
                let had = self.clients.settling.keyboard == Some(client);
                if self.clients.settling.forget(client) {
                    if had {
                        self.clients.turn_keyboard();
                    }
                    // Never arranged: only what it showed is to be let go.
                    return self.order(Order::Forget(client));
                }
                let Some(window) = self.clients.window(client) else {
                    return;
                };
                self.fade_out(window, Some(client));
                self.clients.windows.retain(|w| w.1 != client);
                self.clients.opens.closed(client);
                self.numbers.retain(|&(w, _)| w != window);
                self.apply(Action::CloseWindow(window));
            }
            Wish::Ruled { window, set } => self.ruled(window, set),
            Wish::OwnBar { window, own } => self.own_bar(window, own),
            Wish::Activate(client) => {
                if self.clients.settling.contains(client) {
                    self.clients.settling.keyboard = Some(client);
                    return self.clients.turn_keyboard();
                }
                if let Some(window) = self.clients.window(client) {
                    self.apply(Action::Activate(window));
                }
            }
            Wish::Grab {
                window,
                button,
                edges,
            } => {
                if let Some(window) = self.clients.window(window) {
                    self.client_grab(window, button, edges);
                }
            }
            Wish::Fullscreen { window, on } => {
                if self.clients.settling.fullscreen(window, on) {
                    return;
                }
                if let Some(window) = self.clients.window(window) {
                    self.apply(Action::SetFullscreen { window, on });
                }
            }
        }
    }

    /// Takes in the windows that have waited long enough. The keyboard stays
    /// where it is: arriving gives it to none.
    pub(super) fn take_in_settled(&mut self) {
        let settling = &self.clients.settling;
        if settling.due().is_none_or(|due| due > self.now) {
            return;
        }
        let mut at = settling.keyboard.or(self.clients.focused);
        let told = self.clients.orders.len();
        // A rule may send the one with the keyboard elsewhere.
        let mut sent = false;
        while let Some(waited) = self.clients.settling.take_due(self.now) {
            sent |= Some(waited.window) == at && waited.about.set.sends();
            let returned = self.arrive(waited.window, waited.fullscreen, waited.about);
            at = at.filter(|&w| !returned || w != waited.window);
        }
        let here = self.layout.current_workspace();
        let window = at.and_then(|at| self.clients.window(at));
        match sent && window.and_then(|w| self.layout.workspace_of(w)) != Some(here) {
            true => self.clients.settling.keyboard = None,
            false => self.keep_keyboard(at),
        }
        // Where the layout's focus went on the way is nobody's business.
        self.clients.say_keyboard_once(told);
    }

    /// Has the keyboard at `at` again, if there was somewhere.
    fn keep_keyboard(&mut self, at: Option<WindowRef>) {
        let Some(at) = at else {
            return;
        };
        if self.clients.settling.contains(at) {
            self.clients.settling.keyboard = Some(at);
            self.clients.turn_keyboard();
        } else if let Some(window) = self.clients.window(at) {
            self.apply(Action::Activate(window));
        }
    }

    pub(super) fn order(&mut self, order: Order) {
        self.clients.orders.push(order);
    }

    /// Where the pointer is among the monitors, while it is on one.
    pub fn pointer(&self) -> Option<Point> {
        self.pointer
    }

    /// Says whether the pointer is about to move onto a popup, which then
    /// keeps the focus where it is.
    pub fn set_on_popup(&mut self, on_popup: bool) {
        self.on_popup = on_popup;
    }

    /// The clients' windows that are in sight, the one on top first: the
    /// floats before the tiles under them. With each, where what the client
    /// draws of it is among the monitors, and the monitor it is on: nothing of
    /// it shows or is hit outside that.
    pub fn client_windows(&self) -> impl Iterator<Item = (WindowRef, Rect, Rect)> {
        self.find_places();
        let windows = self.clients.windows.iter();
        let tiles = windows.filter_map(|&(window, ..)| self.clients.places.at(window));
        let bars = &self.clients.bars;
        self.found_floats()
            .chain(tiles.filter(|p| !p.floating).filter_map(|p| p.listed(bars)))
    }

    /// The floating ones of those.
    pub fn client_floats(&self) -> impl Iterator<Item = (WindowRef, Rect, Rect)> {
        // Most often there is none, and every motion asks twice.
        if self.shown_floats().next().is_some() {
            self.find_places();
        }
        self.found_floats()
    }

    fn found_floats(&self) -> impl Iterator<Item = (WindowRef, Rect, Rect)> {
        let floats = self.shown_floats();
        floats.filter_map(|w| self.clients.places.at(w)?.listed(&self.clients.bars))
    }

    /// The floats of the shown workspaces, the topmost of each first.
    fn shown_floats(&self) -> impl Iterator<Item = WindowId> {
        let shown = self.monitors().filter_map(|m| {
            let shown = self.layout.shown_on(m.name())?;
            self.layout.workspace(shown)
        });
        shown.flat_map(|ws| ws.floating().iter().rev().copied())
    }

    fn find_places(&self) {
        let clients = &self.clients;
        clients.places.find(&self.layout, &clients.windows);
    }

    /// Moves the orders gathered since the last call to the end of `into`.
    pub fn take_orders(&mut self, into: &mut Vec<Order>) {
        into.append(&mut self.clients.orders);
    }

    /// The size a window opened now would get, tiled and fullscreen.
    pub fn new_window_sizes(&self) -> NewSizes {
        let said = |size: Option<Size>| size.map_or((0, 0), |s| (s.w, s.h));
        let tiled = self.layout.new_window_size();
        NewSizes {
            tiled: said(tiled),
            fullscreen: said(self.layout.new_fullscreen_size()),
            float: self.clients.opens.floats(self.layout.current_workspace()),
            titlebars: self.clients.bars.on,
        }
    }
}

#[cfg(test)]
mod tests;
