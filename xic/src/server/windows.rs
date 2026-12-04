//! The server's side of arranging windows: carrying out orders, keyboard
//! focus, frame demand and the clients that stopped answering.

use std::time::Duration;

use wire::proto::{wl_keyboard, xdg_toplevel, xdg_wm_base};

use super::{ClientId, Cx, Data, Fault, Order, Server, WindowRef};
use crate::shell::{Kind, XdgId};
use crate::surface::SurfaceId;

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
        for index in 0..self.resources.shell.capacity() {
            let popup = self.resources.shell.at(index).filter(|&c| {
                let x = self.resources.shell.get(c);
                x.is_some_and(|x| matches!(&x.kind, Kind::Popup(p) if p.parent == id))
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
        match self.resources.ping {
            Some((_, sent)) if self.shared.now.saturating_sub(sent) >= PING_TIMEOUT => {
                return Err(Fault::protocol(
                    base,
                    xdg_wm_base::error::UNRESPONSIVE,
                    "no answer to ping",
                ));
            }
            Some(_) => {}
            None => {
                let serial = self.shared.next_serial();
                self.resources.ping = Some((serial, self.shared.now));
                self.send(base, |out| xdg_wm_base::ev::ping(out, base, serial))?;
            }
        }
        self.send(toplevel, |out| xdg_toplevel::ev::close(out, toplevel))
    }

    /// Sends `enter` or `leave` to every keyboard of this client.
    pub fn keyboard_focus(&mut self, surface: u32, entered: bool) -> Result<(), Fault> {
        for object in 0..self.resources.objects() {
            if matches!(self.resources.data(object), Data::Keyboard) {
                self.tell_keyboard(object, surface, entered)?;
            }
        }
        Ok(())
    }

    pub fn tell_keyboard(&mut self, object: u32, surface: u32, entered: bool) -> Result<(), Fault> {
        let serial = self.shared.next_serial();
        if !entered {
            return self.send(object, |out| {
                wl_keyboard::ev::leave(out, object, serial, surface)
            });
        }
        self.send(object, |out| {
            wl_keyboard::ev::enter(out, object, serial, surface, &[])?;
            wl_keyboard::ev::modifiers(out, object, serial, 0, 0, 0, 0)
        })
    }

    /// Dismisses the popups that asked to go when focus leaves.
    fn drop_grabs(&mut self) -> Result<(), Fault> {
        for index in 0..self.resources.shell.capacity() {
            let grabbed = self.resources.shell.at(index).filter(|&c| {
                let x = self.resources.shell.get(c);
                x.is_some_and(|x| matches!(&x.kind, Kind::Popup(p) if p.grabbed))
            });
            if let Some(popup) = grabbed {
                self.dismiss(popup)?;
            }
        }
        Ok(())
    }
}

impl Server {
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
    fn surface_of(&self, window: WindowRef) -> Option<(u32, SurfaceId)> {
        let client = self.clients.get(window.client)?;
        let x = client.resources.shell.get(window.xdg)?;
        Some((x.wl_surface, x.surface))
    }

    fn focus(&mut self, to: Option<WindowRef>) {
        let from = std::mem::replace(&mut self.shared.focus, to);
        if from == to {
            return;
        }
        if let Some(old) = from {
            let surface = self.surface_of(old);
            self.on_client(old.client, |cx| {
                cx.toplevel_shape(old.xdg, |s| s.activated = false);
                if let Some((object, _)) = surface {
                    cx.keyboard_focus(object, false)?;
                }
                cx.drop_grabs()
            });
        }
        if let Some(new) = to {
            let surface = self.surface_of(new);
            self.on_client(new.client, |cx| {
                cx.toplevel_shape(new.xdg, |s| s.activated = true);
                match surface {
                    Some((object, _)) => cx.keyboard_focus(object, true),
                    None => Ok(()),
                }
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
            } => self.on_client(window.client, |cx| {
                cx.toplevel_shape(window.xdg, |s| {
                    s.size = size;
                    s.fullscreen = fullscreen;
                });
                Ok(())
            }),
            Order::Visible { window, visible } => self.on_client(window.client, |cx| {
                cx.toplevel_shape(window.xdg, |s| s.suspended = !visible);
                cx.show(window.xdg, visible);
                Ok(())
            }),
            Order::Focus(window) => self.focus(window),
            Order::Close(window) => self.on_client(window.client, |cx| cx.close(window.xdg)),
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

    /// Whether some visible surface waits to draw its next frame.
    pub fn wants_frames(&self) -> bool {
        self.clients().any(|(_, c)| {
            let surfaces = &c.resources.surfaces;
            surfaces
                .iter()
                .any(|(id, s)| !s.current.frames.is_empty() && surfaces.visible(id))
        })
    }
}
