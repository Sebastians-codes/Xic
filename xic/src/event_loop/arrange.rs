//! The turn between the server and the desktop after every input.

use super::{EventLoop, Input};

impl EventLoop {
    /// Says whether what draws the monitor can blur, as a backend does.
    pub fn renderer_blurs(&mut self, can: bool) {
        self.input(Input::RendererBlurs(can));
    }

    /// Passes what clients' windows asked on to the desktop, and its answers
    /// back, until neither has more to say.
    pub(super) fn arrange(&mut self) {
        let now = self.server.shared.now;
        loop {
            // A locker hears of its lock once every monitor shows the cover.
            let monitors = self.desktop.monitors().map(|m| m.number());
            self.server.lock_confirm(monitors);
            // First: what was asked is judged by whether the screen is locked
            // now, also when the lock came in the same read.
            self.desktop.set_locked(self.server.locked());
            // Windows closing from now on are kept to fade out.
            self.server.shared.remains.keep = self.desktop.animations();
            std::mem::swap(&mut self.wishes, &mut self.server.shared.wishes);
            for wish in self.wishes.drain(..) {
                self.desktop.wish(wish, now);
            }
            for asked in self.server.shared.ipc.take_sets() {
                if let Err(why) = self.desktop.shell_set(&asked.name, &asked.value) {
                    self.server.refuse_set(&asked, &why);
                }
            }
            self.tell_monitors();
            let desktop = &self.desktop;
            if self.server.arrange_layers(|name| desktop.covers_top(name)) {
                for (name, work) in self.server.work_areas() {
                    self.desktop.set_work_area(name, work);
                }
            }
            self.desktop.take_orders(&mut self.orders);
            for order in self.orders.drain(..) {
                self.server.obey(order);
            }
            self.server.shared.new_window_size = self.desktop.new_window_size();
            self.server.set_blur(self.desktop.blurs());
            for (window, rect, screen) in self.desktop.client_windows() {
                let at = (rect.loc.x, rect.loc.y);
                self.server.set_window_at(window, at, screen);
            }
            self.server.settle_places();
            self.server.settle_seat();
            self.desktop.set_locked(self.server.locked());
            self.desktop.set_grabbed(self.server.grabbed());
            self.server.settle_idle();
            self.server.serve_clipboard();
            self.settle_pointer();
            self.server.tell();
            // A refresh, a window leaving sight or time passing may free
            // held commits.
            self.server.release_waits();
            // Telling a client can fail it, and its windows then leave.
            if self.server.shared.wishes.is_empty() {
                break;
            }
        }
        // Nested, the host switches terminals and layouts: nobody else would
        // take what the keys asked of the session.
        if self.hardware.is_none() {
            self.desktop.take_session_asks(&mut Vec::new());
        }
        self.tell_shell();
        self.end_deaf_lockers();
        self.start_programs();
        self.tell_host();
        self.heed_pointer();
    }

    /// Tells the clients of the monitors as they are now, and which has the
    /// focus.
    fn tell_monitors(&mut self) {
        let version = self.desktop.monitors_version();
        if version != self.told_monitors {
            self.told_monitors = version;
            let desktop = &self.desktop;
            self.server
                .retain_outputs(|name| desktop.monitors().any(|m| m.connector() == name));
            for monitor in self.desktop.monitors() {
                self.server.set_output(monitor.output());
            }
        }
        let focused = self.desktop.focused_monitor();
        self.server.focus_output(focused.map(|m| m.connector()));
    }
}
