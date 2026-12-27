//! Pictures: what is on a monitor now, showing the nested window's, and
//! what the backend says of the ones shown.

mod power;

use std::io;

use layout::Rect;

use super::{Backend, EventLoop, Input};
use crate::backend::nested::Presented;
use crate::backend::{Event, cpu_time};
use crate::desktop::{Desktop, OWN};
use crate::render::scene::{Content, Element, Own, Piece, Plane, Scene};
use crate::server::{self, Server, frame_trace};

/// Writes what monitor `number` should show into `scene`; a `capture` sees
/// black in place of the windows hidden from it, no titles and none of the
/// shell's previews while those may have one of theirs, and a lock as if it
/// took no time.
pub(super) fn compose(
    desktop: &mut Desktop,
    server: &Server,
    number: u32,
    scene: &mut Scene,
    capture: bool,
) {
    let output = output_of(desktop, server, number);
    let changes = server.shared.layers.titles_changes;
    desktop.note_hidden_titles(changes, |window| server.hidden_from_shares(window));
    let untitled = capture && desktop.titles_kept();
    let changes = server.shared.layers.pictures.changes;
    desktop.note_hidden_previews(changes, |window| server.hidden_from_shares(window));
    let unpictured = capture && desktop.previews_kept();
    let fading = server.cover_fading().filter(|_| !capture);
    let through = fading.is_some() && server.shared.lock.over_desktop();
    match server.locked() && !through {
        true => desktop.compose_locked(number, scene, fading.unwrap_or(1.0), |_, bounds, out| {
            server.compose_lock(output, bounds, out);
        }),
        false => desktop.compose_with(
            number,
            scene,
            |window, rect, popups, out| match capture && server.hidden_from_shares(window) {
                true => blank(rect, popups, out),
                false => server.compose(window, rect, popups, out),
            },
            |plane, out| match plane {
                Plane::Titles if untitled => {}
                Plane::Piece(Piece::Title(window))
                    if capture && server.hidden_from_shares(window) => {}
                _ if unpictured => server.compose_unpictured(plane, output, out),
                _ => server.compose_layers(plane, output, out),
            },
            // Solid where it is blanked, however see-through it is.
            |window| match capture && server.hidden_from_shares(window) {
                true => Own {
                    opacity: Some(1.0),
                    see_through: false,
                },
                false => server.own(window),
            },
            |window, rect, out| match capture && server.hidden_from_shares(window) {
                true => blank(rect, false, out),
                false => server.compose_kept(window, rect, out),
            },
        ),
    }
    if let Some(strength) = fading.filter(|_| through || !server.locked()) {
        desktop.compose_cover(number, scene, strength, |bounds, out| {
            server.compose_cover(output, bounds, out);
        });
    }
}

/// The registry name of monitor `number`. They start above 0: a monitor
/// clients were not told of has nothing of theirs on it.
pub(super) fn output_of(desktop: &Desktop, server: &Server, number: u32) -> u32 {
    let connector = desktop.monitor(number).map(|m| m.connector());
    connector.and_then(|c| server.output_global(c)).unwrap_or(0)
}

/// A window kept from captures: black where it is, its popups nowhere.
pub(super) fn blank(rect: Rect, popups: bool, out: &mut Vec<Element>) {
    if !popups {
        out.push(Element::new(Content::Fill, rect, 0));
    }
}

/// What came of looking whether to show a monitor's picture.
#[derive(Debug, Clone, Copy)]
pub(super) struct Showed {
    pub(super) monitor: u32,
    /// What the monitor should show now went out.
    pub(super) current: bool,
    /// The number of a picture made that the display will say it shows.
    timed: Option<u32>,
}

/// The frame trace's line of what a backend says of monitor `number`.
fn trace(now: std::time::Duration, number: u32, event: &Event) {
    if !crate::log::frame_trace() {
        return;
    }
    match *event {
        Event::Frame => frame_trace::frame(now, number),
        Event::Composed { picture } => frame_trace::composed(now, picture, number),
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
            frame_trace::answered(picture, Some(shown), number);
        }
        Event::Discarded { picture } => frame_trace::answered(picture, None, number),
        _ => {}
    }
}

impl EventLoop {
    /// What a backend says of frames, for the clients.
    pub(super) fn tell_of_frames(&mut self, number: u32, event: Event) {
        let on = self.beat(number);
        trace(self.server.shared.now, number, &event);
        match event {
            Event::Flipped { at } => self.told.flipped(number, at),
            Event::Frame => {
                self.server.lock_frame(Some(number));
                self.server.frame_on(on);
                self.await_told(number);
            }
            Event::Reading => self.server.set_reading(true),
            Event::Drawn => self.server.set_reading(false),
            Event::Composed { picture } => {
                self.latency
                    .mark("composed", format_args!("{picture} {number}"));
                self.server.composed(picture, on);
                self.picture_made(number, picture);
            }
            Event::Covered => self.server.lock_drawn(number),
            // A cover it showed has to be shown again.
            Event::Darkened => self.server.lock_left(number),
            Event::Dark => self.server.lock_dark(number),
            Event::Presented {
                picture,
                at,
                refresh,
                sequence,
                flags,
            } => {
                let (ns, kind) = (at.as_nanos(), flags);
                let fields = format_args!("{picture} {number} {ns} {refresh} {kind}");
                self.latency.mark("shown", fields);
                let shown = server::Shown {
                    at,
                    refresh,
                    sequence,
                    flags,
                };
                self.picture_shown(number, picture, shown);
                self.server.lock_answered(number, picture, true);
                self.server.answered(picture, Some(shown), on);
            }
            Event::Discarded { picture } => {
                self.latency
                    .mark("discarded", format_args!("{picture} {number}"));
                self.server.lock_answered(number, picture, false);
                self.server.answered(picture, None, on);
            }
            _ => {}
        }
    }

    /// Whose surfaces a refresh of monitor `number` is, by registry name;
    /// `None` for all, as with one monitor there is nothing to tell apart.
    pub(super) fn beat(&self, number: u32) -> Option<u32> {
        let several = self.desktop.monitors().nth(1).is_some();
        let monitor = self.desktop.monitor(number).filter(|_| several);
        monitor.and_then(|m| self.server.output_global(m.connector()))
    }

    /// Whether clients wait for the next refresh of monitor `number`: only
    /// for them is it shown again with nothing new. Another monitor's wait
    /// for its own.
    pub fn wants_frames(&self, number: u32) -> bool {
        self.server.wants_frames(self.beat(number))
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

    /// What a backend says of monitor `number`, as an input.
    pub(super) fn report(&mut self, number: u32, event: Event) {
        self.input(match number {
            OWN => Input::Backend(event),
            _ => Input::Monitor(number, event),
        });
    }

    /// Shows what changed on each monitor whose backend can take a frame,
    /// and writes out what that gave clients.
    pub(super) fn present(&mut self) -> io::Result<()> {
        let start = self.latency.start();
        self.give_back();
        let mut showed = std::mem::take(&mut self.showed);
        showed.clear();
        // A capture that is due goes ahead of the next frame, which would
        // otherwise leave the GPU no moment for it.
        self.shoot();
        self.capture(&[]);
        self.latency.slow("present", 0, start);
        let start = self.latency.start();
        self.follow_modes();
        self.follow_keymap();
        self.follow_power();
        // Ahead of the pictures, which take the displays' colours along.
        self.follow_night();
        let done = self.show(&mut showed);
        self.latency.slow("present", 1, start);
        let start = self.latency.start();
        // After the pictures, which take the pointers along.
        let done = done.and_then(|()| self.backend.move_pointers());
        let done = done.and_then(|()| self.backend.move_colours());
        // First, so that nothing a frame reads is given back meanwhile.
        self.tell_reading();
        self.hear_renderer();
        self.latency.slow("present", 2, start);
        for one in &showed {
            if let Some(picture) = one.timed {
                self.report(one.monitor, Event::Composed { picture });
            }
            // A locker waits to hear that the cover is up.
            if one.current && self.server.lock_undrawn(one.monitor) {
                self.report(one.monitor, Event::Covered);
            }
        }
        if done.is_ok() {
            self.shoot();
            self.capture(&showed);
        }
        self.showed = showed;
        // What showing gave clients (buffers let go once a frame is drawn,
        // captures, presentation) goes out now: the loop may sleep next, and
        // a client waiting for it would wait with it.
        let done = done.map(|()| self.give_back());
        // Only now: a picture's submit would wait for them.
        if let Some(importer) = &self.server.shared.importer {
            importer.send();
        }
        self.server.flush_all();
        done?;
        let start = self.latency.start();
        let flushed = self.backend.flush();
        self.latency.slow("present", 3, start);
        flushed
    }

    /// Gives clients back the buffers the display reads no more.
    fn give_back(&mut self) {
        let mut returned = std::mem::take(&mut self.returned);
        self.backend.take_returned(&mut returned);
        let any = !returned.is_empty();
        for lent in returned.drain(..) {
            self.server.take_back(lent);
        }
        self.returned = returned;
        if any {
            self.flush_clients();
        }
    }

    fn show(&mut self, showed: &mut Vec<Showed>) -> io::Result<()> {
        self.numbers.clear();
        match &self.backend {
            // Nothing is drawn: what there is counts as shown.
            Backend::Headless(_) => {
                showed.extend(self.lit().map(|monitor| Showed {
                    monitor,
                    current: true,
                    timed: None,
                }));
                return Ok(());
            }
            Backend::Nested(_) => self.numbers.push(OWN),
            Backend::Tty(drm) => self.numbers.extend(drm.numbers()),
        }
        let server = &self.server;
        self.numbers.retain(|&number| !server.dark(number));
        let waiting = self.server.wants_frames(None);
        let covering = self
            .numbers
            .iter()
            .any(|&number| self.server.lock_undrawn(number));
        if waiting {
            self.desktop.clients_drew();
        }
        let new = self.desktop.dirty() || self.server.shared.changed || covering;
        // Clients told to draw are waited for until they commit or time is up.
        if self.desktop.frame_held() && !self.server.shared.changed {
            return Ok(());
        }
        if new {
            self.backend.changed();
        }
        self.told.look();
        for at in 0..self.numbers.len() {
            let number = self.numbers[at];
            let waiting = waiting && self.wants_frames(number);
            let due = self.backend.wanted(number, new) || waiting;
            let go = due && self.backend.ready(number) && !self.holds_back(number);
            let (current, drawn) = match go {
                true => (self.draw(number, waiting)?, true),
                false => (false, false),
            };
            if drawn {
                self.server.shared.changed = false;
            }
            showed.push(Showed {
                monitor: number,
                current,
                timed: self.backend.take_composed(number),
            });
        }
        Ok(())
    }

    /// Takes monitor `number`'s picture and hands it to the backend; whether
    /// it went out. `waiting` says clients wait for the next refresh.
    fn draw(&mut self, number: u32, waiting: bool) -> io::Result<bool> {
        let began = self.now();
        // This clock is only read for the overlay.
        let started = self.desktop.overlay_shown().then(cpu_time::thread);
        let mut scene = std::mem::take(&mut self.scene);
        self.compose_shown(number, &mut scene, false);
        // Taken out of the picture where a cursor plane shows the pointer.
        self.add_pointer_apart(number, &mut scene, |backend, pointer, pixels| {
            backend.point(number, pointer, pixels)
        });
        self.scene = scene;
        // And the next refresh is asked to be told while a locker waits.
        let moving = self.desktop.animating() || self.desktop.holds_fingers();
        let again = moving || waiting || self.server.shared.lock.unconfirmed();
        let direct = self.desktop.may_scan_out(number);
        let mut pixels = self.server.pixels();
        let presented = self
            .backend
            .present(number, &self.scene, (again, direct), &mut pixels)?;
        pixels.finish();
        if let Some(fence) = self.backend.take_read_fence() {
            self.server.read_by(&self.scene, fence);
        }
        if let Some(started) = started {
            let cost = cpu_time::thread().saturating_sub(started);
            self.desktop.frame_cost(cost);
        }
        let cpu = self.now().saturating_sub(began);
        let gpu = self.backend.take_drawn();
        self.drew(cpu, gpu);
        if presented == Presented::Later {
            self.backend.later(&mut self.desktop);
        }
        if !self.backend.reads_clients() {
            // Waited for, or never begun: the clients' buffers are free.
            self.server.release_pins();
        }
        Ok(presented != Presented::Later)
    }
}
