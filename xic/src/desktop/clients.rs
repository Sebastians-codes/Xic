//! Clients' windows on the layout: their wishes become layout actions, and
//! what the layout then says about them becomes orders to the server.

use std::time::Duration;

use layout::{Action, Effect, Point, Rect, WindowId};

use super::Desktop;
use crate::server::{Order, OutputInfo, WindowRef, Wish};

/// What the one monitor is called, and how often it refreshes (mHz).
pub(super) const CONNECTOR: &str = "nested";
/// What the monitor is taken to refresh at until the display says.
pub(super) const REFRESH: i32 = 60_000;

#[derive(Default)]
pub(super) struct Clients {
    /// The layout's name for each client window.
    windows: Vec<(WindowId, WindowRef)>,
    /// The window being opened for a client right now.
    arriving: Option<WindowRef>,
    orders: Vec<Order>,
}

impl Clients {
    pub fn of(&self, window: WindowId) -> Option<WindowRef> {
        let found = self.windows.iter().find(|w| w.0 == window);
        found.map(|w| w.1)
    }

    fn window(&self, client: WindowRef) -> Option<WindowId> {
        let found = self.windows.iter().find(|w| w.1 == client);
        found.map(|w| w.0)
    }

    /// Passes on what a layout effect means for client windows. A request to
    /// close one that is not a client's is left to the caller.
    pub fn hear(&mut self, effect: Effect) {
        match effect {
            Effect::Opened(window) => {
                let client = self.arriving.take();
                self.windows.extend(client.map(|c| (window, c)));
            }
            Effect::Configure {
                window,
                size,
                fullscreen,
            } => {
                let order = self.of(window).map(|window| Order::Configure {
                    window,
                    size: (size.w, size.h),
                    fullscreen,
                });
                self.orders.extend(order);
            }
            Effect::Visibility { window, visible } => {
                let order = self.of(window);
                self.orders
                    .extend(order.map(|window| Order::Visible { window, visible }));
            }
            Effect::Focus(window) => {
                let client = window.and_then(|w| self.of(w));
                self.orders.push(Order::Focus(client));
            }
            Effect::RequestClose(window) => {
                self.orders.extend(self.of(window).map(Order::Close));
            }
            Effect::Redraw(_) | Effect::Animate(_) => {}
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
            Wish::Scale(scale) => self.set_scale(scale),
            Wish::Mapped { window, fullscreen } => {
                self.clients.arriving = Some(window);
                self.apply(Action::OpenWindow);
                if fullscreen {
                    self.wish(Wish::Fullscreen { window, on: true }, now);
                }
            }
            Wish::Unmapped(client) => {
                let Some(window) = self.clients.window(client) else {
                    return;
                };
                self.fade_out(window, Some(client));
                self.clients.windows.retain(|w| w.1 != client);
                self.numbers.retain(|&(w, _)| w != window);
                self.apply(Action::CloseWindow(window));
            }
            Wish::Activate(client) => {
                if let Some(window) = self.clients.window(client) {
                    self.apply(Action::Activate(window));
                }
            }
            Wish::Fullscreen { window, on } => {
                if let Some(window) = self.clients.window(window) {
                    self.apply(Action::SetFullscreen { window, on });
                }
            }
        }
    }

    pub(super) fn order(&mut self, order: Order) {
        self.clients.orders.push(order);
    }

    /// Where the pointer is, while it is on the monitor.
    pub fn pointer(&self) -> Option<Point> {
        self.pointer
    }

    /// Says whether the pointer is about to move onto a popup, which then
    /// keeps the focus where it is.
    pub fn set_on_popup(&mut self, on_popup: bool) {
        self.on_popup = on_popup;
    }

    /// The clients' windows that are in sight, and where.
    pub fn client_windows(&self) -> impl Iterator<Item = (WindowRef, Rect)> {
        self.clients.windows.iter().filter_map(|&(window, client)| {
            let placement = self.layout.placement(window)?;
            placement
                .on_screen
                .then(|| (client, self.local(placement.rect)))
        })
    }

    /// Moves the orders gathered since the last call to the end of `into`.
    pub fn take_orders(&mut self, into: &mut Vec<Order>) {
        into.append(&mut self.clients.orders);
    }

    /// The size a window opened now would get.
    pub fn new_window_size(&self) -> (i32, i32) {
        let size = self.layout.new_window_size();
        size.map_or((0, 0), |s| (s.w, s.h))
    }

    /// The monitor as clients are to see it; `None` until there is one.
    pub fn output(&self) -> Option<OutputInfo> {
        (self.size.w > 0).then(|| OutputInfo {
            name: CONNECTOR.to_owned(),
            make: self.monitor.make.clone(),
            model: self.monitor.model.clone(),
            position: (self.origin.x, self.origin.y),
            size: (self.size.w, self.size.h),
            window: (self.window.w, self.window.h),
            scale: self.scale,
            refresh: self.refresh,
        })
    }
}
