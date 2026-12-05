//! Who has the keyboard: a locker's surface first, then a layer surface that
//! takes it, then the window the desktop chose; and on any but the first,
//! the topmost popup of a grab that hangs from it.

use super::grab::{Root, Standing};
use super::{ClientId, Server};

impl Server {
    /// Brings the seat in line with the lock, the layer surfaces and the
    /// popup grab: after anything that may have changed them.
    pub fn settle_seat(&mut self) {
        let covered = self.locked();
        self.settle_lock(covered);
        let own = match covered {
            true => self.lock_keyboard(),
            false => self.layer_keyboard(),
        };
        let grab = self.entitled_grab(covered);
        let popup = grab.and_then(|g| g.keyboard);
        let (wanted, menu) = match grab.map(|g| g.root) {
            Some(Root::Layer(..)) => (popup.or(own), None),
            Some(Root::Window(_)) => (own, popup),
            None => (own, None),
        };
        let held = self.shared.keyboard;
        if wanted != held {
            if let Some((client, _)) = wanted {
                self.shared.seat.turned_to(Some(client));
            }
            self.move_keyboard(held, false);
            self.shared.keyboard = None;
        }
        // A window has it only while no such surface does.
        let window = self.arranged.filter(|_| wanted.is_none() && !covered);
        self.focus(window);
        self.settle_menu(menu);
        if wanted != held {
            self.shared.keyboard = wanted;
            self.move_keyboard(wanted, true);
        }
    }

    /// The grab, ended first if what it hangs from lost its claim to the
    /// keyboard: the screen was covered, the window is no longer the chosen
    /// one or a layer surface keeps the keyboard to itself.
    fn entitled_grab(&mut self, covered: bool) -> Option<Standing> {
        let grab = self.standing_grab()?;
        let exclusive = self.exclusive_layer();
        let entitled = !covered
            && match grab.root {
                Root::Window(window) => self.arranged == Some(window) && exclusive.is_none(),
                Root::Layer(root, seen) => seen && exclusive.is_none_or(|e| e == root),
            };
        if !entitled {
            self.end_grab();
            return None;
        }
        Some(grab)
    }

    /// Puts the focused window's keyboard on the popup that grabbed it, or
    /// back on the window.
    fn settle_menu(&mut self, to: Option<(ClientId, u32)>) {
        let Some(window) = self.shared.focus else {
            self.shared.menu = None;
            return;
        };
        let to = to.filter(|m| m.0 == window.client);
        let from = std::mem::replace(&mut self.shared.menu, to);
        if from == to {
            return;
        }
        let Some(own) = self.surface_of(window).map(|s| s.0) else {
            return;
        };
        let surface = |m: Option<(ClientId, u32)>| m.map_or(own, |m| m.1);
        self.on_client(window.client, |cx| {
            cx.keyboard_within(surface(from), surface(to))
        });
    }

    /// Sends a surface of its own `enter` or `leave`.
    fn move_keyboard(&mut self, to: Option<(ClientId, u32)>, entered: bool) {
        let Some((id, surface)) = to else {
            return;
        };
        self.on_client(id, |cx| {
            if cx.resources.surface(surface).is_none() {
                return Ok(());
            }
            cx.keyboard_focus(surface, entered)?;
            match entered {
                true => cx.offer_selections(),
                false => Ok(()),
            }
        });
    }
}
