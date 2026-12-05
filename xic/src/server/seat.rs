//! Who has the keyboard: a locker's surface first, then a layer surface that
//! takes it, then the window the desktop chose.

use super::Server;

impl Server {
    /// Brings the seat in line with the lock and the layer surfaces: after
    /// anything that may have changed them.
    pub fn settle_seat(&mut self) {
        let covered = self.locked();
        self.settle_lock(covered);
        let wanted = match covered {
            true => self.lock_keyboard(),
            false => self.layer_keyboard(),
        };
        let held = self.shared.keyboard;
        if wanted != held {
            self.move_keyboard(held, false);
            self.shared.keyboard = None;
        }
        // A window has it only while no such surface does.
        let window = self.arranged.filter(|_| wanted.is_none() && !covered);
        self.focus(window);
        if wanted != held {
            self.shared.keyboard = wanted;
            self.move_keyboard(wanted, true);
        }
    }

    /// Sends a surface of its own `enter` or `leave`.
    fn move_keyboard(&mut self, to: Option<(super::ClientId, u32)>, entered: bool) {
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
