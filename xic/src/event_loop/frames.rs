//! Pictures: what is on a monitor now, showing the nested window's, and
//! what the backend says of the ones shown.

use std::io;

use super::{EventLoop, Input};
use crate::backend::nested::Presented;
use crate::backend::{Event, cpu_time};
use crate::desktop::{Desktop, OWN};
use crate::render::scene::Scene;
use crate::server::{self, Server};

/// Writes what monitor `number` should show into `scene`.
pub(super) fn compose(desktop: &mut Desktop, server: &Server, number: u32, scene: &mut Scene) {
    // Registry names start above 0: a monitor clients were not told of has
    // nothing of theirs on it.
    let connector = desktop.monitor(number).map(|m| m.connector());
    let output = connector.and_then(|c| server.output_global(c)).unwrap_or(0);
    match server.locked() {
        true => desktop.compose_locked(number, scene, |_, bounds, out| {
            server.compose_lock(output, bounds, out);
        }),
        false => desktop.compose_with(
            number,
            scene,
            |window, rect, popups, out| server.compose(window, rect, popups, out),
            |plane, out| server.compose_layers(plane, output, out),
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
    pub(super) fn tell_of_frames(&mut self, number: u32, event: Event) {
        // With one monitor there is nothing to tell apart.
        let monitor = self.desktop.monitor(number).filter(|_| self.several());
        let on = monitor.and_then(|m| self.server.output_global(m.connector()));
        match event {
            Event::Frame => self.server.frame_on(on),
            Event::Reading => self.server.set_reading(true),
            Event::Drawn => self.server.set_reading(false),
            Event::Composed { picture } => self.server.composed(picture, on),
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
                self.server.answered(picture, Some(shown), on);
            }
            Event::Discarded { picture } => self.server.answered(picture, None, on),
            _ => {}
        }
    }

    fn several(&self) -> bool {
        self.desktop.monitors().nth(1).is_some()
    }

    /// Tells the server, if it has not heard, whether a frame is reading
    /// clients' dmabufs with nothing to tell them when it is done.
    pub(super) fn tell_reading(&mut self) {
        let Some(reading) = self.backend.reading() else {
            return;
        };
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
        self.backend.flush()
    }

    fn show(&mut self) -> io::Result<Showed> {
        let Some(ready) = self.backend.ready() else {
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
        if (new || waiting) && !held && ready {
            // The clock is only read for the overlay.
            let started = self.desktop.overlay_shown().then(cpu_time::thread);
            let mut scene = std::mem::take(&mut self.scene);
            compose(&mut self.desktop, &self.server, OWN, &mut scene);
            self.add_pointer(OWN, &mut scene);
            self.scene = scene;
            // And the host's next frame is asked for while a locker waits.
            let again =
                self.desktop.animating() || waiting || self.server.shared.lock.unconfirmed();
            let mut pixels = self.server.pixels();
            let presented = self.backend.present(&self.scene, again, &mut pixels)?;
            pixels.finish();
            if let Some(fence) = self.backend.take_read_fence() {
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
            if !self.backend.reads_clients() {
                // Waited for, or never begun: the clients' buffers are free.
                self.server.release_pins();
            }
        }
        Ok(Showed {
            current,
            timed: self.backend.take_composed(),
        })
    }
}
