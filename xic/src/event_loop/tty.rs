//! xic on a terminal of its own, showing on the machine's display: what the
//! card and the terminal say, as inputs.

use std::os::fd::OwnedFd;
use std::time::Duration;

use super::sources::Source;
use super::{Backend, EventLoop, Input};
use crate::backend::Event;
use crate::backend::drm::Drm;
use crate::backend::fence::Timelines;
use crate::backend::syncobj;
use crate::backend::tty::open;
use crate::desktop;
use crate::log::Level;
use crate::server::Settings;
use crate::session::Device;

/// The card's flips, the terminal's switches, and what came of either.
pub(super) const DISPLAY: Source = Source {
    watch: |event_loop| {
        if let Backend::Tty(drm) = &event_loop.backend {
            event_loop.polled.watch(drm.card(), false);
            if let Some(terminal) = drm.terminal() {
                event_loop.polled.watch(terminal, false);
            }
        }
    },
    due: |event_loop| {
        let Backend::Tty(drm) = &event_loop.backend else {
            return None;
        };
        let now = drm.has_events().then_some(Duration::ZERO);
        now.or(event_loop.panic_at)
    },
    ready: |event_loop, entries| {
        let card = !entries.is_empty() && event_loop.polled.readable(entries.start);
        let terminal = entries.len() > 1 && event_loop.polled.readable(entries.start + 1);
        event_loop.hear_display(card, terminal);
    },
};

impl EventLoop {
    /// Runs on the machine's display, which `drm` holds.
    pub fn tty(settings: Settings, drm: Drm, options: desktop::Options) -> Self {
        Self::new(settings, Backend::Tty(Box::new(drm)), options)
    }

    /// Tells of the monitor and of what clients may share with its GPU. Call
    /// once recording, if at all, has begun.
    pub fn start_output(&mut self) {
        let Backend::Tty(drm) = &self.backend else {
            return;
        };
        let (size, offer) = (drm.size(), drm.offer());
        if let Some((node, formats)) = offer {
            self.offer_dmabuf(node, formats);
            match syncobj::Device::open(node) {
                Ok(device) => self.use_timelines(Timelines::Kernel(device)),
                Err(error) => crate::log!(Level::Info, "no explicit sync for clients: {error}"),
            }
        }
        self.input(Input::Backend(Event::Resized(size)));
    }

    /// Panics `after` this long, to prove that a crash gives the terminal
    /// back.
    pub fn panic_after(&mut self, after: Duration) {
        self.panic_at = Some(self.now().saturating_add(after));
    }

    /// logind wants `device` left alone.
    pub(super) fn display_lost(&mut self, device: Device) {
        if let Backend::Tty(drm) = &mut self.backend
            && open::device(drm.node()) == device
        {
            drm.pause();
        }
    }

    /// `device` is ours again.
    pub(super) fn display_regained(&mut self, device: Device, descriptor: OwnedFd) {
        let Backend::Tty(drm) = &mut self.backend else {
            return;
        };
        if open::device(drm.node()) != device {
            return;
        }
        match drm.regained(descriptor) {
            // Whatever was on screen is another's picture now.
            Ok(()) => self.desktop.redraw(),
            Err(error) => {
                crate::log!(Level::Error, "the display was not given back: {error}");
                self.input(Input::Backend(Event::Closed));
            }
        }
    }

    fn hear_display(&mut self, card: bool, terminal: bool) {
        let due = self.panic_at.is_some_and(|at| at <= self.now());
        assert!(!due, "XIC_PANIC_TEST asked for this panic");
        let Backend::Tty(drm) = &mut self.backend else {
            return;
        };
        let mut heard = std::mem::take(&mut self.heard);
        let mut anew = Ok(false);
        let read = if card { drm.read() } else { Ok(()) };
        if terminal {
            anew = drm.switch();
        }
        drm.take_events(&mut heard);
        match read.and(anew) {
            // Whatever was on screen is another's picture now.
            Ok(true) => self.desktop.redraw(),
            Ok(false) => {}
            Err(error) => {
                crate::log!(Level::Error, "{error}");
                heard.push(Event::Closed);
            }
        }
        for event in heard.drain(..) {
            self.input(Input::Backend(event));
        }
        self.heard = heard;
    }
}
