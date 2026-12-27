//! The server's side of arranging windows: carrying out orders, keyboard
//! focus, frame demand and the clients that stopped answering.

use std::time::Duration;

use wire::proto::{wl_keyboard, xdg_toplevel, xdg_wm_base};

use layout::Rect;

use super::{ClientId, Cx, Data, Fault, NewSizes, Order, Server, WindowRef};
use crate::log::Level;
use crate::shell::{Kind, Parent, XdgId};
use crate::surface::SurfaceId;
use crate::surface::fifo::Barrier;

/// A client that leaves a ping unanswered this long has hung.
pub const PING_TIMEOUT: Duration = Duration::from_secs(10);

impl Cx<'_> {
    fn toplevel_shape(&mut self, id: XdgId, change: impl FnOnce(&mut crate::shell::Shape)) {
        if let Some(Kind::Toplevel(t)) = self.resources.shell.get_mut(id).map(|x| &mut x.kind) {
            change(&mut t.shape);
        }
    }

    /// Shows or hides a window's surface and the popups on it.
    fn show(&mut self, id: XdgId, shown: bool) {
        let shell = &self.resources.shell;
        let Some(x) = shell.get(id) else {
            return;
        };
        if let Some(s) = self.resources.surfaces.get_mut(x.surface) {
            s.shown = shown;
        }
        self.show_popups(Parent::Xdg(id), shown);
    }

    /// Has a window's surface draw for the pinned preview of it, or no
    /// longer. While it does, its client is not told it is out of sight.
    fn pin(&mut self, id: XdgId, on: bool) {
        let surface = self.resources.shell.get(id).map(|x| x.surface);
        let Some(s) = surface.and_then(|s| self.resources.surfaces.get_mut(s)) else {
            return;
        };
        s.pinned = on;
        let suspended = !(on || s.shown || s.captured);
        self.toplevel_shape(id, |s| s.suspended = suspended);
    }

    /// The same for captures of the window alone.
    pub(super) fn draw_captured(&mut self, id: XdgId, on: bool) {
        let surface = self.resources.shell.get(id).map(|x| x.surface);
        let Some(s) = surface.and_then(|s| self.resources.surfaces.get_mut(s)) else {
            return;
        };
        s.captured = on;
        let suspended = !(on || s.shown || s.pinned);
        self.toplevel_shape(id, |s| s.suspended = suspended);
    }

    /// Whether a window draws though it is out of sight.
    fn draws_unseen(&self, id: XdgId) -> bool {
        let surface = self.resources.shell.get(id).map(|x| x.surface);
        let surface = surface.and_then(|s| self.resources.surfaces.get(s));
        surface.is_some_and(|s| s.pinned || s.captured)
    }

    /// Has a window's surface draw for a small picture of it, or no longer.
    fn peek(&mut self, id: XdgId, on: bool) {
        let surface = self.resources.shell.get(id).map(|x| x.surface);
        if let Some(s) = surface.and_then(|s| self.resources.surfaces.get_mut(s)) {
            s.peeked = on;
        }
    }

    /// Shows or hides the popups on something, and theirs.
    pub(super) fn show_popups(&mut self, parent: Parent, shown: bool) {
        for index in 0..self.resources.shell.capacity() {
            let popup = self.resources.shell.at(index).filter(|&c| {
                let x = self.resources.shell.get(c);
                x.is_some_and(|x| matches!(&x.kind, Kind::Popup(p) if p.parent == parent))
            });
            if let Some(popup) = popup {
                self.show(popup, shown);
            }
        }
    }

    /// Asks a window to close, and checks the client is still answering.
    fn close(&mut self, id: XdgId) -> Result<(), Fault> {
        let Some(x) = self.resources.shell.get(id) else {
            return Ok(());
        };
        let base = x.base;
        let Kind::Toplevel(t) = &x.kind else {
            return Ok(());
        };
        let toplevel = t.object;
        let hung = self
            .resources
            .ping
            .is_some_and(|(_, sent)| self.shared.now.saturating_sub(sent) >= PING_TIMEOUT);
        if hung {
            return Err(Fault::protocol(
                base,
                xdg_wm_base::error::UNRESPONSIVE,
                "no answer to ping",
            ));
        }
        self.ping_if_quiet()?;
        self.send(toplevel, |out| xdg_toplevel::ev::close(out, toplevel))
    }

    /// Sends `enter` or `leave` to every keyboard of this client.
    pub fn keyboard_focus(&mut self, surface: u32, entered: bool) -> Result<(), Fault> {
        let mut last = 0;
        while let Some(object) = self.resources.after(last) {
            last = object;
            if matches!(self.resources.data(object), Data::Keyboard) {
                self.tell_keyboard(object, surface, entered)?;
            }
        }
        Ok(())
    }

    /// Moves the keyboard between two surfaces of this client, which keeps
    /// it all along. A surface already destroyed is left without a word.
    pub(super) fn keyboard_within(&mut self, from: u32, to: u32) -> Result<(), Fault> {
        let mut last = 0;
        while let Some(object) = self.resources.after(last) {
            last = object;
            if !matches!(self.resources.data(object), Data::Keyboard) {
                continue;
            }
            if self.resources.surface(from).is_some() {
                self.send_leave(object, from)?;
            }
            if self.resources.surface(to).is_some() {
                self.send_enter(object, to)?;
            }
        }
        Ok(())
    }

    pub fn tell_keyboard(&mut self, object: u32, surface: u32, entered: bool) -> Result<(), Fault> {
        // A visit begins with its `enter` and is over with the `leave`.
        match entered {
            true => self.resources.visit.begin(),
            false => self.resources.visit.end(),
        }
        match entered {
            true => self.send_enter(object, surface),
            false => self.send_leave(object, surface),
        }
    }

    fn send_leave(&mut self, object: u32, surface: u32) -> Result<(), Fault> {
        let serial = self.input_serial();
        self.send(object, |out| {
            wl_keyboard::ev::leave(out, object, serial, surface)
        })
    }

    fn send_enter(&mut self, object: u32, surface: u32) -> Result<(), Fault> {
        let serial = self.input_serial();
        // The keys already held, so that their releases make sense.
        let mut keys = [0; 128];
        let mut used = 0;
        for (code, word) in self.shared.seat.keys.iter().zip(keys.chunks_mut(4)) {
            word.copy_from_slice(&code.to_ne_bytes());
            used += 4;
        }
        self.send(object, |out| {
            wl_keyboard::ev::enter(out, object, serial, surface, &keys[..used])
        })?;
        self.send_modifiers(object)
    }

    /// Asks the client whether it is still there, unless already waiting.
    pub fn ping_if_quiet(&mut self) -> Result<(), Fault> {
        if self.resources.ping.is_some() {
            return Ok(());
        }
        let base = self.resources.shell.iter().next().map(|(_, x)| x.base);
        let Some(base) = base else {
            return Ok(());
        };
        let serial = self.shared.next_serial();
        self.resources.ping = Some((serial, self.shared.now));
        self.send(base, |out| xdg_wm_base::ev::ping(out, base, serial))
    }
}

impl Cx<'_> {
    /// Where a window geometry starts among the monitors, and the monitor it
    /// is on: a toplevel's where it was arranged, a popup's from its parent.
    /// Chains are short.
    pub(super) fn corner(&self, mut id: XdgId) -> Option<((i32, i32), Rect)> {
        let (mut x, mut y) = (0_i32, 0_i32);
        for _ in 0..=crate::shell::MAX_SURFACES {
            match &self.resources.shell.get(id)?.kind {
                Kind::Toplevel(t) => {
                    let at = t.at?;
                    let (left, top, width, height) = t.screen;
                    let at = (x.saturating_add(at.0), y.saturating_add(at.1));
                    return Some((at, Rect::new(left, top, width, height)));
                }
                Kind::Popup(p) => {
                    (x, y) = (x.saturating_add(p.place.x), y.saturating_add(p.place.y));
                    match p.parent {
                        Parent::Xdg(parent) => id = parent,
                        Parent::Layer(object) => {
                            let (at, screen) = self.layer_corner(object)?;
                            let at = (x.saturating_add(at.0), y.saturating_add(at.1));
                            return Some((at, screen));
                        }
                        Parent::Awaited(_) => return None,
                    }
                }
                Kind::Bare => return None,
            }
        }
        None
    }

    /// Where a layer surface starts, and its monitor.
    fn layer_corner(&self, object: u32) -> Option<((i32, i32), Rect)> {
        let at = self.layer_origin_of(object)?;
        let output = self.layer_output_of(object)?;
        let bounds = self.shared.outputs.get(output)?.info.bounds();
        Some((at, bounds))
    }

    /// The monitor of a parent in the coordinates of its window geometry,
    /// which its popups are placed in.
    pub fn screen_around(&self, parent: Parent) -> Option<crate::surface::Rect> {
        let ((x, y), screen) = match parent {
            Parent::Xdg(id) => self.corner(id)?,
            Parent::Layer(object) => self.layer_corner(object)?,
            Parent::Awaited(_) => return None,
        };
        let size = screen.size;
        (size.w > 0).then(|| {
            let (left, top) = (screen.loc.x - x, screen.loc.y - y);
            crate::surface::Rect::new(left, top, size.w, size.h)
        })
    }
}

impl Server {
    /// Where a window has been arranged, on the monitor lying at `screen`.
    pub fn set_window_at(&mut self, window: WindowRef, at: (i32, i32), screen: Rect) {
        let client = self.clients.get_mut(window.client);
        let x = client.and_then(|c| c.resources.shell.get_mut(window.xdg));
        if let Some(Kind::Toplevel(t)) = x.map(|x| &mut x.kind) {
            t.at = Some(at);
            t.screen = (screen.loc.x, screen.loc.y, screen.size.w, screen.size.h);
        }
    }

    /// What a window opened now would get.
    pub fn set_new_window(&mut self, new: NewSizes) {
        let had = std::mem::replace(&mut self.shared.new_window, new);
        if had.titlebars != new.titlebars {
            self.each_client(crate::handlers::zxdg_decoration_manager_v1::say_anew);
        }
    }

    /// Runs `act` on a client, which a fault ends. Nothing for a gone one.
    pub(super) fn on_client(
        &mut self,
        id: ClientId,
        act: impl FnOnce(&mut Cx<'_>) -> Result<(), Fault>,
    ) {
        let Some(client) = self.clients.get_mut(id) else {
            return;
        };
        if let Err(fault) = client.with_cx(id, &mut self.shared, act) {
            self.fail(id, fault);
        }
    }

    /// The `wl_surface` object of a window.
    pub(super) fn surface_of(&self, window: WindowRef) -> Option<(u32, SurfaceId)> {
        let client = self.clients.get(window.client)?;
        let x = client.resources.shell.get(window.xdg)?;
        Some((x.wl_surface, x.surface))
    }

    pub(super) fn focus(&mut self, to: Option<WindowRef>) {
        let from = std::mem::replace(&mut self.shared.focus, to);
        if from == to {
            return;
        }
        let menu = self.shared.menu.take();
        if let Some(old) = from {
            let surface = menu.map(|m| m.1);
            let surface = surface.or_else(|| self.surface_of(old).map(|s| s.0));
            self.on_client(old.client, |cx| {
                // Also when its surface is gone and no `leave` can be sent.
                cx.resources.visit.end();
                cx.toplevel_shape(old.xdg, |s| s.activated = false);
                match surface.filter(|&s| cx.resources.surface(s).is_some()) {
                    Some(object) => cx.keyboard_focus(object, false),
                    None => Ok(()),
                }
            });
        }
        if let Some(new) = to {
            let surface = self.surface_of(new);
            self.on_client(new.client, |cx| {
                cx.toplevel_shape(new.xdg, |s| s.activated = true);
                cx.ping_if_quiet()?;
                match surface {
                    Some((object, _)) => cx.keyboard_focus(object, true),
                    None => Ok(()),
                }?;
                cx.offer_selections()
            });
        }
    }

    /// Takes in one order. Windows hear of their new shape at `tell`.
    pub fn obey(&mut self, order: Order) {
        match order {
            Order::Configure {
                window,
                size,
                fullscreen,
                floating,
            } => self.on_client(window.client, |cx| {
                cx.toplevel_shape(window.xdg, |s| {
                    s.size = size;
                    s.fullscreen = fullscreen;
                    s.floating = floating;
                });
                Ok(())
            }),
            Order::Visible { window, visible } => self.on_client(window.client, |cx| {
                let suspended = !visible && !cx.draws_unseen(window.xdg);
                cx.toplevel_shape(window.xdg, |s| s.suspended = suspended);
                cx.show(window.xdg, visible);
                Ok(())
            }),
            Order::Peek { window, on } => self.on_client(window.client, |cx| {
                cx.peek(window.xdg, on);
                Ok(())
            }),
            Order::Pin { window, on } => {
                (self.shared.pin.on, self.shared.pin.fresh) = (on, false);
                self.on_client(window.client, |cx| {
                    cx.pin(window.xdg, on);
                    Ok(())
                })
            }
            Order::Focus(window) => {
                if self.arranged != window {
                    self.shared.seat.turned_to(window.map(|w| w.client));
                    // Nobody turned to the one that is next as another closed.
                    let closed = |w| self.surface_of(w).is_none();
                    if window.is_some() && !self.arranged.is_some_and(closed) {
                        self.leave_panel();
                    }
                }
                self.arranged = window;
                if !self.locked() && self.shared.keyboard.is_none() {
                    self.focus(window);
                }
            }
            Order::Close(window) => self.on_client(window.client, |cx| cx.close(window.xdg)),
            Order::Forget(window) => self.forget(window),
            Order::Key { code, pressed } => self.key(code, pressed),
            Order::ReleaseKeys => self.release_keys(),
            Order::ReleaseButtons => self.release_buttons(),
            Order::ReleaseHolds => self.release_holds(),
            Order::Modifiers {
                depressed,
                latched,
                locked,
                group,
            } => self.modifiers([depressed, latched, locked, group]),
            Order::RepeatInfo { rate, delay } => self.repeat_info(rate, delay),
            Order::Gesture(gesture) => self.gesture(gesture),
            Order::Button { code, pressed } => self.button(code, pressed),
            Order::Axis {
                horizontal,
                value,
                v120,
                finger,
            } => self.axis(horizontal, value, v120, finger),
            Order::AxisStop => self.axis_stop(),
        }
    }

    /// Sends every window whose shape changed one configure, so that all of
    /// one layout step reaches a client at once.
    pub fn tell(&mut self) {
        for index in 0..self.clients.capacity() {
            let Some(id) = self.clients.handle_at(index) else {
                continue;
            };
            self.on_client(id, |cx| {
                for at in 0..cx.resources.shell.capacity() {
                    if let Some(xdg) = cx.resources.shell.at(at) {
                        cx.tell_toplevel(xdg)?;
                    }
                }
                Ok(())
            });
        }
    }

    /// When the next unanswered ping will have waited too long; `None` with
    /// nothing outstanding, so an idle server asks for no wake.
    pub fn ping_deadline(&self) -> Option<Duration> {
        let waiting = self.clients().filter(|(_, c)| !c.resources.hung);
        let due = waiting.filter_map(|(_, c)| Some(c.resources.ping?.1 + PING_TIMEOUT));
        due.min()
    }

    /// Marks the clients that have not answered in time as hung. Asked to
    /// close a window of theirs, they are dropped.
    pub fn check_pings(&mut self) {
        let now = self.shared.now;
        for index in 0..self.clients.capacity() {
            let found = self.clients.handle_at(index);
            let Some(client) = found.and_then(|id| self.clients.get_mut(id)) else {
                continue;
            };
            let late = client
                .resources
                .ping
                .is_some_and(|(_, sent)| now >= sent + PING_TIMEOUT);
            if late && !client.resources.hung {
                client.resources.hung = true;
                crate::log!(Level::Warn, "a client has stopped answering");
            }
        }
    }

    /// Whether the client has stopped answering pings.
    pub fn hung(&self, id: ClientId) -> bool {
        self.client(id).is_some_and(|c| c.resources.hung)
    }

    /// Whether a client the latest refresh of `monitor` told to draw has yet
    /// to commit.
    pub fn awaited(&self, monitor: Option<u32>) -> bool {
        self.clients()
            .any(|(_, c)| c.resources.surfaces.awaited(monitor))
    }

    /// Whether some visible surface waits to draw its next frame, of those a
    /// refresh of `monitor`, by registry name, would answer: its own and
    /// those on no monitor in particular. With `None`, of all.
    pub fn wants_frames(&self, monitor: Option<u32>) -> bool {
        self.clients().any(|(_, c)| {
            let surfaces = &c.resources.surfaces;
            surfaces.iter().any(|(id, s)| {
                let waiting = !s.current.frames.is_empty()
                    || !s.current.feedback.is_empty()
                    || s.current.barrier != Barrier::Clear;
                let own = !surfaces.apart(id) && surfaces.answered_by(id, monitor);
                waiting && surfaces.visible(id) && own
            })
        })
    }
}
