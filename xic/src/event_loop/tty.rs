//! xic on a terminal of its own, showing on the machine's display: what the
//! card and the terminal say, as inputs.

use std::io;
use std::os::fd::OwnedFd;
use std::time::Duration;

use layout::MonitorName;

use super::sources::Source;
use super::{Backend, EventLoop, Input};
use crate::backend::drm::looks::Why;
use crate::backend::drm::{Drm, Hotplug, Shown};
use crate::backend::fence::Timelines;
use crate::backend::syncobj;
use crate::backend::tty::open;
use crate::config;
use crate::desktop::{self, OWN, Plug};
use crate::log::Level;
use crate::render::scale;
use crate::server::Settings;
use crate::session::Device;

/// The card's flips, the terminal's switches, and what came of either.
pub(super) const DISPLAY: Source = Source {
    inputs_only: false,
    closes: false,
    watch: |event_loop| {
        if let Backend::Tty(drm) = &event_loop.backend {
            event_loop.polled.watch(drm.card(), false);
            event_loop.polled.watch(drm.probed(), false);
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
        let later = [event_loop.panic_at, drm.due()];
        now.or(later.into_iter().flatten().min())
    },
    ready: |event_loop, entries| {
        let card = !entries.is_empty() && event_loop.polled.readable(entries.start);
        let probed = entries.len() > 1 && event_loop.polled.readable(entries.start + 1);
        let terminal = entries.len() > 2 && event_loop.polled.readable(entries.start + 2);
        event_loop.hear_display(card, probed, terminal);
    },
};

impl EventLoop {
    /// Runs on the machine's display, which `drm` holds.
    pub fn tty(settings: Settings, drm: Drm, options: desktop::Options) -> Self {
        Self::new(settings, Backend::Tty(Box::new(drm)), options)
    }

    /// Tells of the monitors and of what clients may share with their GPU.
    /// Call once recording, if at all, has begun.
    pub fn start_output(&mut self) {
        let Backend::Tty(drm) = &self.backend else {
            return;
        };
        let (shown, offer): (Vec<Shown>, _) = (drm.shown().collect(), drm.offer());
        if let Some((node, formats)) = offer {
            self.offer_dmabuf(node, formats);
            if let Some(renderer) = self.backend.renderer() {
                let importer = renderer.importer();
                self.use_importer(importer);
            }
            match syncobj::Device::open(node) {
                Ok(device) => self.use_timelines(Timelines::Kernel(device)),
                Err(error) => crate::log!(Level::Info, "no explicit sync for clients: {error}"),
            }
        }
        // Here the GPU draws or nothing does, and it can blur.
        self.input(Input::RendererBlurs(true));
        for monitor in &shown {
            self.plug_display(monitor);
        }
    }

    /// A monitor of the display's: put where the config has it, else where it
    /// is if it only changed, or to the right of what there is.
    fn plug_display(&mut self, shown: &Shown) {
        self.input(Input::Modes(shown.number, shown.modes.clone()));
        let name = MonitorName {
            id: shown.id.clone(),
            connector: shown.connector.clone(),
        };
        let origin = config::place(&shown.id)
            .or_else(|| self.desktop.given_place(shown.number, &name))
            .unwrap_or_else(|| self.desktop.free_place(shown.number));
        self.plug_monitor(Plug {
            number: shown.number,
            connector: name.connector,
            id: name.id,
            window: shown.size,
            origin,
            scale: config::scale(&shown.id).unwrap_or(scale::ONE),
            refresh: i32::try_from(shown.refresh).unwrap_or(i32::MAX),
        });
    }

    /// A monitor may have come or gone with no device message read since:
    /// as xic starts, one may between the first look and the watching.
    pub fn displays_unsure(&mut self) {
        if let Backend::Tty(drm) = &mut self.backend {
            drm.message();
        }
    }

    /// The card's connectors are to be looked at again.
    pub(super) fn displays_changed(&mut self, why: Why) {
        let Backend::Tty(drm) = &mut self.backend else {
            return;
        };
        let changed = drm.look(why);
        self.rest.disturb();
        self.rest.closed();
        self.follow_displays(changed);
    }

    /// Has the displays show in the modes the user chose, if they are others
    /// now.
    pub(super) fn follow_modes(&mut self) {
        let Some(wishes) = self.desktop.take_wishes() else {
            return;
        };
        let Backend::Tty(drm) = &mut self.backend else {
            return;
        };
        let changed = drm.want_modes(wishes);
        self.rest.disturb();
        self.follow_displays(changed);
    }

    fn follow_displays(&mut self, changed: io::Result<Vec<Hotplug>>) {
        let Backend::Tty(drm) = &self.backend else {
            return;
        };
        let changed = match changed {
            Ok(changed) => changed,
            Err(error) => {
                let said = format!("the displays cannot be read: {error}");
                // With none left showing there is no going on.
                let showing = drm.numbers().next().is_some();
                match showing {
                    true => crate::log!(Level::Error, "{said}"),
                    false => self.fail(io::Error::other(said)),
                }
                return;
            }
        };
        for change in changed {
            match change {
                // The backend's own monitor goes only for another to take its
                // number; with none, it stays and shows nothing, and a
                // waiting lock is not confirmed.
                Hotplug::Gone(OWN) => {}
                Hotplug::Gone(number) => {
                    self.input(Input::Unplug(number));
                }
                Hotplug::Here(shown) => self.plug_display(&shown),
            }
        }
        self.desktop.redraw();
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
            // Whatever was on screen is another's picture now, and what is
            // connected may have changed while we were away.
            Ok(()) => self.displays_changed(Why::Back),
            Err(error) => {
                let said = format!("the display was not given back: {error}");
                self.fail(io::Error::other(said));
            }
        }
    }

    fn hear_display(&mut self, card: bool, probed: bool, terminal: bool) {
        let due = self.panic_at.is_some_and(|at| at <= self.now());
        assert!(!due, "XIC_PANIC_TEST asked for this panic");
        let Backend::Tty(drm) = &mut self.backend else {
            return;
        };
        drm.retried();
        let test = drm.take_owed();
        let probed = probed && drm.take_probe();
        let replug = drm.take_replug();
        let mut heard = std::mem::take(&mut self.displayed);
        let mut anew = Ok(false);
        let read = if card { drm.read() } else { Ok(()) };
        if terminal {
            anew = drm.switch();
        }
        drm.take_events(&mut heard);
        let anew = read.and(anew);
        for (number, event) in heard.drain(..) {
            self.report(number, event);
        }
        self.displayed = heard;
        match anew {
            // Whatever was on screen is another's picture now, or a display
            // was given up.
            Ok(true) => self.displays_changed(Why::Back),
            Ok(false) if replug => self.displays_changed(Why::Wanted),
            Ok(_) => {}
            Err(error) => return self.fail(error),
        }
        if probed {
            self.displays_changed(Why::Message);
        }
        if test {
            self.displays_changed(Why::Later);
        }
    }
}
