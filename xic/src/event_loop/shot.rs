//! Screenshots: the pictures frozen for the user to pick from, taken by the
//! renderer's one capture slot ahead of what programs ask for, kept while the
//! picker is open, and handed to a program of xic's own that saves what was
//! picked and puts it on the clipboard (`save.rs`). Nothing is encoded here.
//! A GPU that draws keeps the pictures itself: showing one then copies
//! nothing, and only the part that was picked is read back.

use std::time::Duration;

use layout::{Point, Rect, Size, WindowId};

use super::frames::{compose, output_of};
use super::{Backend, EventLoop};
use crate::backend::shm::Mapping;
use crate::desktop::picker::Taken;
use crate::desktop::{Shot, on_monitor};
use crate::log::Level;
use crate::render::capture::{Picture, Progress, clear_through};
use crate::render::glyphs::{GLYPHS, glyphs};
use crate::render::scale::physical;
use crate::render::scene::picking::{DIGIT, Digits, Frozen};
use crate::render::scene::{Content, Element, Plane, Scene, Shown, intersection};
use crate::server::Server;

/// What a picture is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Subject {
    Monitor(u32),
    /// By the picker's number, on monitor `on`.
    Window {
        number: u32,
        window: WindowId,
        on: u32,
    },
}

/// What the renderer's slot has of ours.
#[derive(Clone, Copy, Debug)]
enum Flight {
    /// A picture, to be read back or, under a name already, kept by the GPU.
    Picture(Subject, Option<Shown>),
    /// What was picked of one the GPU keeps.
    Cut,
    /// Nobody waits for it any more.
    Stale,
}

/// A picture that was taken.
struct Got {
    of: Subject,
    frozen: Frozen,
    /// Of the monitor, when it was taken.
    origin: Point,
    scale: u32,
}

#[derive(Default)]
pub(super) struct Shooting {
    shots: Vec<Shot>,
    /// Still to be taken, the next one last.
    queue: Vec<Subject>,
    flight: Option<Flight>,
    got: Vec<Got>,
    /// What the user chose, once they did.
    wanted: Option<Taken>,
    /// The digits, for each scale that needed them.
    digits: Vec<(u32, Digits)>,
    scene: Scene,
    canvas: Vec<u32>,
    /// When the key or button went down.
    since: Duration,
}

impl Shooting {
    /// Whether the renderer's slot has one of ours in it.
    pub(super) fn flying(&self) -> bool {
        self.flight.is_some()
    }

    fn idle(&self) -> bool {
        self.queue.is_empty() && self.flight.is_none() && self.wanted.is_none()
    }

    fn monitor(&self, number: u32) -> Option<&Got> {
        self.got.iter().find(|g| g.of == Subject::Monitor(number))
    }

    /// The picture of the window the picker calls `wanted`.
    fn window(&self, wanted: u32) -> Option<&Got> {
        let is = |g: &&Got| matches!(g.of, Subject::Window { number, .. } if number == wanted);
        self.got.iter().find(is)
    }

    fn digits(&self, scale: u32) -> Option<&Digits> {
        let mut digits = self.digits.iter();
        digits.find(|(of, _)| *of == scale).map(|(_, d)| d)
    }

    /// The picture that has what was chosen, and which part of it that is.
    fn found(&self, taken: Taken) -> Option<(&Got, Rect)> {
        let whole = |got: &Got| {
            let Size { w, h } = got.frozen.size;
            Rect::new(0, 0, w, h)
        };
        match taken {
            Taken::Monitor(number) => self.monitor(number).map(|g| (g, whole(g))),
            Taken::Region { monitor, rect } => self.monitor(monitor).map(|got| {
                let part = on_monitor(rect, got.origin, got.scale);
                (got, intersection(part, whole(got)))
            }),
            Taken::Window(wanted) => self.window(wanted).map(|g| (g, whole(g))),
        }
    }

    /// Whether `of` is needed for what was chosen.
    fn needed(&self, of: Subject) -> bool {
        match (self.wanted, of) {
            (None, _) => true,
            (Some(Taken::Window(wanted)), Subject::Window { number, .. }) => wanted == number,
            (
                Some(
                    Taken::Monitor(wanted)
                    | Taken::Region {
                        monitor: wanted, ..
                    },
                ),
                Subject::Monitor(number),
            ) => wanted == number,
            _ => false,
        }
    }
}

/// How a step went.
#[derive(PartialEq, Eq)]
enum Step {
    /// The next can be taken.
    On,
    /// There is something to show, or to wait for, first.
    Wait,
}

impl EventLoop {
    /// Goes on with the pictures a screenshot needs.
    pub(super) fn shoot(&mut self) {
        self.desktop.take_shots(&mut self.shooting.shots);
        if self.shooting.idle() && self.shooting.shots.is_empty() {
            return;
        }
        let mut shooting = std::mem::take(&mut self.shooting);
        for at in 0..shooting.shots.len() {
            let shot = shooting.shots[at];
            self.heed_shot(&mut shooting, shot);
        }
        shooting.shots.clear();
        while self.step(&mut shooting) == Step::On {}
        self.finish_shot(&mut shooting);
        if shooting.idle() && !self.desktop.picking() {
            self.backend.forget_captures();
            self.backend.forget_kept();
        }
        self.shooting = shooting;
    }

    fn heed_shot(&mut self, shooting: &mut Shooting, shot: Shot) {
        // The pointer looks otherwise while picking.
        self.server.shared.cursor_changed = true;
        self.desktop.redraw();
        match shot {
            Shot::Freeze => {
                self.let_go(shooting);
                shooting.since = self.now();
                let targets = self.desktop.targets().iter().rev();
                let windows = targets.filter_map(|t| {
                    let window = self.desktop.target(t.window)?;
                    Some(Subject::Window {
                        number: t.window,
                        window,
                        on: t.monitor,
                    })
                });
                shooting.queue.extend(windows);
                let first = self.desktop.pointer();
                let first = first.and_then(|p| self.desktop.monitor_at(p));
                let first = first.map(|m| m.number());
                let monitors = self.desktop.monitors().map(|m| m.number());
                let others = monitors.filter(|&n| Some(n) != first);
                shooting.queue.extend(others.map(Subject::Monitor));
                shooting.queue.extend(first.map(Subject::Monitor));
            }
            Shot::Take(taken) => {
                shooting.wanted = Some(taken);
                shooting.since = self.now();
                if let (Taken::Monitor(number), None) = (taken, shooting.found(taken)) {
                    let of = Subject::Monitor(number);
                    let flying = matches!(shooting.flight, Some(Flight::Picture(f, _)) if f == of);
                    if !shooting.queue.contains(&of) && !flying {
                        shooting.queue.push(of);
                    }
                }
                let mut queue = std::mem::take(&mut shooting.queue);
                queue.retain(|&of| shooting.needed(of));
                shooting.queue = queue;
            }
            Shot::Drop => self.let_go(shooting),
        }
    }

    /// Lets every picture go, and what was wanted of them.
    fn let_go(&mut self, shooting: &mut Shooting) {
        shooting.queue = Vec::new();
        shooting.got = Vec::new();
        shooting.digits = Vec::new();
        shooting.wanted = None;
        shooting.canvas = Vec::new();
        shooting.flight = shooting.flight.map(|_| Flight::Stale);
        self.server.shared.kept_pictures.clear();
    }

    /// Takes the next picture, or sees whether the last is done.
    fn step(&mut self, shooting: &mut Shooting) -> Step {
        if let Some(flight) = shooting.flight {
            return self.arrived(shooting, flight);
        }
        if shooting.queue.is_empty() && self.uncut(shooting).is_none() {
            return Step::Wait;
        }
        if self.capturing.flying() {
            return Step::Wait;
        }
        let deferred = self.server.releases_deferred();
        let free = self.backend.free_to_capture(deferred);
        self.tell_reading();
        if !free {
            return Step::Wait;
        }
        match shooting.queue.pop() {
            Some(of) => self.take_picture(shooting, of),
            None => self.cut(shooting),
        }
    }

    /// Takes in what the GPU was drawing, if it is done.
    fn arrived(&mut self, shooting: &mut Shooting, flight: Flight) -> Step {
        let drawn = match self.backend.captured() {
            Some(Progress::Pending) => return Step::Wait,
            Some(Progress::Done(words)) => Some(words),
            _ => None,
        };
        shooting.flight = None;
        let (of, landed) = match flight {
            Flight::Stale => return Step::On,
            Flight::Cut => {
                let words = drawn.flatten().map(Mapping::holding);
                self.cut_done(shooting, words);
                return Step::On;
            }
            Flight::Picture(of, Some(named)) => (of, drawn.map(|_| named)),
            Flight::Picture(of, None) => {
                let server = &mut self.server;
                let size = shooting.scene.size;
                let words = drawn.flatten();
                (of, words.and_then(|w| keep(server, size, of, w)))
            }
        };
        self.landed(shooting, of, landed)
    }

    /// Writes what `of` shows into the shooting's scene; whether it can. As in
    /// any capture, windows hidden from shares are black: what the user sees
    /// while picking is what is saved, and what a share may have.
    fn compose_subject(&mut self, scene: &mut Scene, of: Subject) -> bool {
        match of {
            Subject::Monitor(number) => {
                let kept = self.desktop.look_aside();
                compose(&mut self.desktop, &self.server, number, scene, true);
                self.desktop.look_back(kept);
            }
            Subject::Window { window, .. } => {
                if !self.compose_window(window, None, scene) {
                    return false;
                }
            }
        }
        scene.size.w > 0 && scene.size.h > 0
    }

    fn take_picture(&mut self, shooting: &mut Shooting, of: Subject) -> Step {
        if self.server.locked() || !self.compose_subject(&mut shooting.scene, of) {
            return self.landed(shooting, of, None);
        }
        let size = shooting.scene.size;
        let whole = [Rect::new(0, 0, size.w, size.h)];
        let alone = matches!(of, Subject::Window { .. });
        shooting.canvas.clear();
        let (Subject::Monitor(on) | Subject::Window { on, .. }) = of;
        let gpu = self.backend.draws_on_gpu();
        // Nobody will look at one of which it is known what is wanted.
        let named =
            (gpu && shooting.wanted.is_none()).then(|| self.server.shared.kept_pictures.name(size));
        let mut pixels = self.server.pixels();
        let backend = &mut self.backend;
        let twice = alone && !gpu;
        let mut draw = |scene: &Scene, into: &mut Vec<u32>| {
            let areas = &whole;
            let picture = match named {
                Some(Shown { key, .. }) => Picture::Kept {
                    key,
                    opaque: !alone,
                },
                None => Picture::Memory { into, areas },
            };
            backend.capture(on, scene, picture, &mut pixels)
        };
        let mut drawn = draw(&shooting.scene, &mut shooting.canvas);
        if twice && drawn.is_ok() {
            let white = Element::new(Content::Fill, whole[0], 0x00ff_ffff);
            shooting.scene.elements.insert(0, white);
            let mut over_white = Vec::new();
            drawn = draw(&shooting.scene, &mut over_white);
            clear_through(&mut shooting.canvas, &over_white);
        }
        pixels.finish();
        if let Some(fence) = self.backend.capture_fence() {
            self.server.read_by(&shooting.scene, fence);
        }
        if !matches!(self.backend, Backend::Headless(_)) && !self.backend.reads_clients() {
            self.server.release_pins();
        }
        self.tell_reading();
        if let Err(why) = drawn {
            crate::log!(Level::Warn, "a screenshot failed: {why}");
            return self.landed(shooting, of, None);
        }
        if gpu {
            shooting.flight = Some(Flight::Picture(of, named));
            return Step::On;
        }
        let landed = keep(&mut self.server, size, of, &shooting.canvas);
        self.landed(shooting, of, landed)
    }

    /// Takes in the picture of `of`, or that there is none.
    fn landed(&mut self, shooting: &mut Shooting, of: Subject, shown: Option<Shown>) -> Step {
        let Some(shown) = shown else {
            // Without a monitor's picture there is nothing to pick from; a
            // window's is only missed if it is chosen.
            let monitor = matches!(of, Subject::Monitor(_));
            if monitor && self.desktop.picking() {
                crate::log!(Level::Warn, "no screenshot: {of:?} could not be captured");
                self.desktop.cancel_picking();
                self.let_go(shooting);
            }
            return Step::On;
        };
        let on = match of {
            Subject::Monitor(number) => self.desktop.monitor(number),
            Subject::Window { .. } => None,
        };
        let (origin, scale) = on.map_or((Point::default(), 120), |m| (m.origin(), m.scale()));
        let frozen = Frozen {
            shown,
            size: shooting.scene.size,
            fullscreen: shooting.scene.fullscreen,
        };
        shooting.got.push(Got {
            of,
            frozen,
            origin,
            scale,
        });
        if !self.desktop.picking() || matches!(of, Subject::Window { .. }) {
            return Step::On;
        }
        if shooting.digits(scale).is_none() {
            let digits = self.digits(scale);
            shooting.digits.extend(digits.map(|d| (scale, d)));
        }
        let took = self.now().saturating_sub(shooting.since);
        crate::log!(Level::Debug, "screenshot: {of:?} frozen after {took:?}");
        self.desktop.redraw();
        // It is shown before the GPU gets anything else to do.
        match self.backend.draws_on_gpu() {
            true => Step::Wait,
            false => Step::On,
        }
    }

    fn digits(&mut self, scale: u32) -> Option<Digits> {
        let drawn = glyphs(physical(DIGIT, scale));
        let size = Size {
            w: drawn.width * GLYPHS as i32,
            h: drawn.height,
        };
        let kept = &mut self.server.shared.kept_pictures;
        let shown = kept.keep(size, false, &drawn.pixels).ok()?;
        Some(Digits {
            shown,
            cell: (drawn.width, drawn.height),
        })
    }

    /// Writes what monitor `number` should show into `scene`, for a `capture`
    /// without the windows hidden from it.
    pub(super) fn compose_shown(&mut self, number: u32, scene: &mut Scene, capture: bool) {
        let picking = self.desktop.picking() && !self.server.locked();
        let got = self.shooting.monitor(number).filter(|_| picking);
        match got {
            Some(got) => {
                let digits = self.shooting.digits(got.scale);
                let own = |window| self.shooting.window(window).map(|g| g.frozen);
                let server = &self.server;
                let output = output_of(&self.desktop, server, number);
                let layers = |plane, out: &mut Vec<Element>| {
                    if !capture {
                        server.compose_layers(plane, output, out);
                    }
                };
                self.desktop
                    .compose_picking(number, scene, &got.frozen, digits, own, layers);
            }
            None => compose(&mut self.desktop, &self.server, number, scene, capture),
        }
        if self.desktop.choosing_on(number) && !capture {
            self.compose_choice(number, scene);
        }
        self.desktop.compose_flash(number, scene);
    }
}

impl EventLoop {
    /// Adds the panel that asks what to record to the picture of monitor
    /// `number`: with all monitors on it, small.
    fn compose_choice(&mut self, number: u32, scene: &mut Scene) {
        let monitors: Vec<_> = self.desktop.monitors().map(|m| m.number()).collect();
        let aside = self.desktop.look_aside();
        let screens = monitors.into_iter().map(|of| {
            let mut screen = Scene::default();
            compose(&mut self.desktop, &self.server, of, &mut screen, false);
            (of, screen)
        });
        let screens: Vec<_> = screens.collect();
        self.desktop.look_back(aside);
        let server = &self.server;
        let output = output_of(&self.desktop, server, number);
        self.desktop.draw_choice(
            scene,
            &screens,
            |window, rect, popups, out| server.compose(window, rect, popups, out),
            |out| server.compose_layers(Plane::Titles, output, out),
        );
    }
}

/// Keeps a picture just drawn.
fn keep(server: &mut Server, size: Size, of: Subject, words: &[u32]) -> Option<Shown> {
    let opaque = matches!(of, Subject::Monitor(_));
    let kept = server.shared.kept_pictures.keep(size, opaque, words);
    if let Err(error) = &kept {
        crate::log!(Level::Warn, "a screenshot could not be kept: {error}");
    }
    kept.ok()
}

mod save;
#[cfg(test)]
mod tests;
