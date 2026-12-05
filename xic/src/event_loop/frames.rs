//! Pictures: what is on the monitor now, showing it, and what the backend
//! says of the ones shown.

use std::io;

use super::{Backend, EventLoop, Input};
use crate::backend::nested::Presented;
use crate::backend::{Event, cpu_time};
use crate::desktop::Desktop;
use crate::render::scene::Scene;
use crate::server::{self, Server};

/// Writes what the monitor should show into `scene`.
pub(super) fn compose(desktop: &mut Desktop, server: &Server, scene: &mut Scene) {
    match server.locked() {
        true => desktop.compose_locked(scene, |whole, out| server.compose_lock(whole, out)),
        false => desktop.compose_with(
            scene,
            |window, rect, popups, out| server.compose(window, rect, popups, out),
            |plane, out| server.compose_layers(plane, out),
            |window| server.always_opaque(window),
            |window, rect, out| server.compose_kept(window, rect, out),
        ),
    }
}

/// What came of looking whether to show a picture.
#[derive(Default)]
struct Showed {
    /// What the monitor should show now went out.
    current: bool,
    /// The number of a picture made that the host will say it shows.
    timed: Option<u32>,
}

impl EventLoop {
    /// What a backend says of frames, for the clients.
    pub(super) fn tell_of_frames(&mut self, event: Event) {
        match event {
            Event::Frame => self.server.frame(),
            Event::Reading => self.server.set_reading(true),
            Event::Drawn => self.server.set_reading(false),
            Event::Composed { picture } => self.server.composed(picture),
            Event::Covered => self.server.lock_drawn(),
            Event::Presented {
                picture,
                at,
                refresh,
                sequence,
                flags,
            } => {
                let shown = server::Shown {
                    at,
                    refresh,
                    sequence,
                    flags,
                };
                self.server.answered(picture, Some(shown));
            }
            Event::Discarded { picture } => self.server.answered(picture, None),
            _ => {}
        }
    }

    /// Tells the server, if it has not heard, whether a frame is reading
    /// clients' dmabufs with nothing to tell them when it is done.
    pub(super) fn tell_reading(&mut self) {
        let Backend::Nested(nested) = &self.backend else {
            return;
        };
        let reading = nested.reading();
        if reading != self.server.reading() {
            let event = if reading {
                Event::Reading
            } else {
                Event::Drawn
            };
            self.input(Input::Backend(event));
        }
    }

    /// Shows the desktop if it changed and the backend can take a frame.
    pub(super) fn present(&mut self) -> io::Result<()> {
        let showed = self.show()?;
        // First, so that nothing the frame reads is given back meanwhile.
        self.tell_reading();
        self.hear_renderer();
        if let Some(picture) = showed.timed {
            self.input(Input::Backend(Event::Composed { picture }));
        }
        // A locker waits to hear that the cover is up.
        if showed.current && self.server.shared.lock.undrawn() {
            self.input(Input::Backend(Event::Covered));
        }
        match &mut self.backend {
            Backend::Nested(nested) => nested.flush(),
            Backend::Headless(_) => Ok(()),
        }
    }

    fn show(&mut self) -> io::Result<Showed> {
        let Backend::Nested(nested) = &mut self.backend else {
            // Nothing is drawn: what there is counts as shown.
            return Ok(Showed {
                current: true,
                timed: None,
            });
        };
        let waiting = self.server.wants_frames();
        let covering = self.server.shared.lock.undrawn();
        if waiting {
            self.desktop.clients_drew();
        }
        let new = self.desktop.dirty() || self.server.shared.changed || covering;
        // Clients told to draw are waited for until they commit or time is up.
        let held = self.desktop.frame_held() && !self.server.shared.changed;
        let mut current = false;
        if (new || waiting) && !held && nested.ready() {
            // The clock is only read for the overlay.
            let started = self.desktop.overlay_shown().then(cpu_time::thread);
            compose(&mut self.desktop, &self.server, &mut self.scene);
            // And the host's next frame is asked for while a locker waits.
            let again =
                self.desktop.animating() || waiting || self.server.shared.lock.unconfirmed();
            let mut pixels = self.server.pixels();
            let presented = nested.present(&self.scene, again, &mut pixels)?;
            pixels.finish();
            if let Some(fence) = nested.take_read_fence() {
                self.server.read_by(&self.scene, fence);
            }
            self.server.shared.changed = false;
            if let Some(started) = started {
                let cost = cpu_time::thread().saturating_sub(started);
                self.desktop.frame_cost(cost);
            }
            if presented == Presented::Later {
                self.desktop.redraw();
            }
            current = presented != Presented::Later;
            if !nested.reads_clients() {
                // Waited for, or never begun: the clients' buffers are free.
                self.server.release_pins();
            }
        }
        Ok(Showed {
            current,
            timed: nested.take_composed(),
        })
    }
}
