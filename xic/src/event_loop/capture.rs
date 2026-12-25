//! The captures programs wait for: a monitor's picture composed once more,
//! compared with what their session got last, drawn into their buffer and
//! told as ready. A session's first capture is made as soon as it is asked
//! for; a later one once the monitor was shown a picture since the last, so
//! that no more are made than the monitor has refreshes, however fast they
//! are asked for. A pointer that moved by itself counts too, once a refresh.
//! The GPU is never waited for: a capture starts when it is idle, and is told
//! of on the turn that hears it is done. One is under way at a time.

mod share;

use std::time::Duration;

use layout::{Point, Rect, Size, WindowId};

use super::frames::{Showed, blank};
use super::{Backend, EventLoop};
use crate::log::Level;
use crate::render::blur::Spread;
use crate::render::capture::{Picture, Progress};
use crate::render::cpu;
use crate::render::scene::{Element, Scene, intersection, shift};
use crate::server::capture::{Failure, Job, Seen, Target};
use crate::server::{Server, WindowRef};

/// What a session got.
#[derive(Default)]
struct Taken {
    key: u64,
    /// The monitor it captures, or that has the window it does.
    monitor: u32,
    /// It captures a window alone.
    alone: bool,
    /// The monitor was shown something since it was looked at, or what was
    /// drawn then never reached the program.
    due: bool,
    /// When its last capture was started.
    started: Duration,
    /// The picture in its last ready frame, once there is one.
    shown: Option<Scene>,
    /// Where the pointer was in it.
    pointer: Option<Point>,
}

/// A capture being drawn; its picture is in [`Capturing::scene`] and what of
/// it changed beside that.
#[derive(Clone, Copy)]
struct Drawing {
    job: Job,
    /// It goes into the program's shared memory.
    memory: bool,
    pointer: Option<Point>,
    /// When the picture was taken.
    at: Duration,
}

/// Reused from one capture to the next.
#[derive(Default)]
pub(super) struct Capturing {
    jobs: Vec<Job>,
    taken: Vec<Taken>,
    flight: Option<Drawing>,
    /// The picture being captured, and what changed in it and what is to be
    /// written: what changed and what is stale in the program's buffer.
    scene: Scene,
    changed: Vec<Rect>,
    areas: Vec<Rect>,
    stale: Vec<Rect>,
    /// The CPU's picture.
    canvas: Vec<u32>,
    spread: Spread,
    /// Whose windows are captured alone.
    windows: Vec<WindowRef>,
    /// When a pointer that moved on its own may be captured again.
    wake: Option<Duration>,
}

/// Whether another capture can be looked at now.
#[derive(PartialEq, Eq)]
enum Next {
    Look,
    Later,
}

impl Capturing {
    /// When a turn is wanted for a capture that waits for time alone.
    pub(super) fn deadline(&self) -> Option<Duration> {
        self.wake
    }

    /// Whether one is being drawn.
    pub(super) fn flying(&self) -> bool {
        self.flight.is_some()
    }

    /// What was drawn of session `key` never reached its program: it is to be
    /// looked at again.
    fn missed(&mut self, key: u64) {
        if let Some(taken) = self.taken.iter_mut().find(|t| t.key == key) {
            taken.due = true;
        }
    }

    /// Tells of the drawn capture: its picture is in `words` if it goes into
    /// shared memory. One nobody waits for any more is dropped.
    fn deliver(&mut self, server: &mut Server, drawing: Drawing, words: Option<&[u32]>) {
        let Drawing { job, .. } = drawing;
        if !server.capture_current(job.key, job.request) {
            self.missed(job.key);
            return;
        }
        let written = match drawing.memory {
            false => Ok(()),
            true => {
                let words = words.unwrap_or(&self.canvas);
                server.capture_write(job.key, &self.areas, words, self.scene.size)
            }
        };
        if let Err(error) = written {
            crate::log!(Level::Warn, "a capture could not be written: {error}");
            server.capture_failed(job.key, Failure::Unknown);
            self.missed(job.key);
            return;
        }
        server.capture_ready(job.key, &self.changed, drawing.at);
        if let Some(taken) = self.taken.iter_mut().find(|t| t.key == job.key) {
            taken.shown.get_or_insert_default().copy_from(&self.scene);
            taken.pointer = drawing.pointer;
        }
    }
}

impl EventLoop {
    /// Goes on with the captures waited for, `showed` saying which monitors
    /// were just shown something.
    pub(super) fn capture(&mut self, showed: &[Showed]) {
        let idle = self.capturing.taken.is_empty() && self.capturing.flight.is_none();
        if idle && !self.server.capturing() {
            return;
        }
        for shown in showed.iter().filter(|s| s.current) {
            let on = self.capturing.taken.iter_mut();
            on.filter(|t| t.monitor == shown.monitor)
                .for_each(|t| t.due = true);
        }
        // One out of sight is on no monitor.
        if self.server.take_drawn_apart() {
            let alone = self.capturing.taken.iter_mut().filter(|t| t.alone);
            alone.for_each(|t| t.due = true);
        }
        // The renderer's one slot has a screenshot's picture in it.
        if self.shooting.flying() {
            return;
        }
        let mut capturing = std::mem::take(&mut self.capturing);
        capturing.wake = None;
        if self.land(&mut capturing) == Next::Look {
            self.size_captured();
            self.server.capture_jobs(&mut capturing.jobs);
            capturing.taken.retain(|t| self.server.captured(t.key));
            for at in 0..capturing.jobs.len() {
                let job = capturing.jobs[at];
                if self.capture_one(&mut capturing, job) == Next::Later {
                    break;
                }
            }
        }
        self.capturing = capturing;
    }

    /// Sees whether the capture being drawn is done.
    fn land(&mut self, capturing: &mut Capturing) -> Next {
        let Some(drawing) = capturing.flight else {
            return Next::Look;
        };
        match self.backend.captured() {
            Some(Progress::Pending) => return Next::Later,
            Some(Progress::Done(words)) => capturing.deliver(&mut self.server, drawing, words),
            Some(Progress::Lost) | None => {
                self.server
                    .capture_failed(drawing.job.key, Failure::Unknown);
                capturing.missed(drawing.job.key);
            }
        }
        capturing.flight = None;
        Next::Look
    }

    /// The monitor that is captured, or that has the window that is.
    fn captured_monitor(&self, job: &Job) -> Option<u32> {
        if let Some(Seen::Window(window)) = job.seen {
            // It may have gone to another.
            return self.desktop.monitor_of(window);
        }
        let mut monitors = self.desktop.monitors();
        let named = |connector| self.server.output_global(connector);
        let found = monitors.find(|m| job.output.is_some() && named(m.connector()) == job.output);
        found.map(|m| m.number())
    }

    /// Starts the capture `job` asks for, if it is due and can be.
    fn capture_one(&mut self, capturing: &mut Capturing, job: Job) -> Next {
        let Some(number) = self.captured_monitor(&job) else {
            return Next::Look;
        };
        let at = match capturing.taken.iter().position(|t| t.key == job.key) {
            Some(at) => at,
            None => {
                capturing.taken.push(Taken {
                    key: job.key,
                    ..Taken::default()
                });
                capturing.taken.len() - 1
            }
        };
        let taken = &mut capturing.taken[at];
        taken.monitor = number;
        taken.alone = matches!(job.seen, Some(Seen::Window(_)));
        let pointer = self.desktop.pointer().filter(|_| job.cursors && !self.hid);
        // A pointer a host draws damages nothing of ours.
        let moved = taken.pointer != pointer;
        if !taken.due && taken.shown.is_some() {
            if !moved {
                return Next::Look;
            }
            let next = taken.started + self.refresh(number);
            if self.now() < next {
                let wake = capturing.wake.map_or(next, |w| w.min(next));
                capturing.wake = Some(wake);
                return Next::Look;
            }
        }
        let free = self
            .backend
            .free_to_capture(self.server.releases_deferred());
        self.tell_reading();
        if !free {
            return Next::Later;
        }
        let there = self.compose_job(number, &job, &mut capturing.scene);
        let (scene, changed) = (&capturing.scene, &mut capturing.changed);
        // Until the session has heard of a new size.
        let (w, h) = job.size;
        if !there || scene.size != (Size { w, h }) {
            return Next::Look;
        }
        let now = self.now();
        let taken = &mut capturing.taken[at];
        taken.due = false;
        cpu::damage(taken.shown.as_ref(), scene, changed);
        capturing
            .spread
            .spread(taken.shown.as_ref(), scene, changed);
        if changed.is_empty() {
            // A pointer elsewhere changes nothing here.
            taken.pointer = pointer;
            return Next::Look;
        }
        taken.started = now;
        capturing.stale.clear();
        let Some(target) = self.server.capture_target(job.key, &mut capturing.stale) else {
            self.server.capture_failed(job.key, Failure::Unknown);
            capturing.missed(job.key);
            return Next::Look;
        };
        let whole = Rect::new(0, 0, w, h);
        capturing.areas.clear();
        for rect in capturing.stale.iter().chain(changed.iter()) {
            cpu::add(&mut capturing.areas, intersection(*rect, whole));
        }
        let drawing = Drawing {
            job,
            memory: matches!(target, Target::Memory),
            pointer,
            at: self.now(),
        };
        self.start_capture(capturing, drawing, number, &target)
    }

    /// How long monitor `number` shows one picture.
    fn refresh(&self, number: u32) -> Duration {
        const USUAL: u64 = 60_000;
        let monitor = self.desktop.monitor(number);
        let told = monitor.and_then(|m| self.server.shared.outputs.named(m.connector()));
        let millihertz = told.and_then(|o| u64::try_from(o.info.refresh).ok());
        let millihertz = millihertz.filter(|&m| m > 0).unwrap_or(USUAL);
        Duration::from_nanos(1_000_000_000_000 / millihertz)
    }

    /// Composes monitor `number`'s picture with nothing of the desktop taken
    /// as shown by it.
    fn compose_aside(&mut self, number: u32, cursors: bool, scene: &mut Scene) {
        let kept = self.desktop.look_aside();
        self.compose_shown(number, scene, true);
        self.desktop.look_back(kept);
        if cursors {
            self.add_pointer(number, scene);
        }
    }

    /// Composes what `job` is to be shown; whether there is anything.
    fn compose_job(&mut self, number: u32, job: &Job, scene: &mut Scene) -> bool {
        let (w, h) = job.size;
        match job.seen {
            None => self.compose_aside(number, job.cursors, scene),
            Some(Seen::Region(part)) => {
                self.compose_aside(number, job.cursors, scene);
                keep_part(scene, part);
            }
            // Under the lock it is there, and not to be seen.
            Some(Seen::Window(_)) if self.server.locked() => return false,
            Some(Seen::Window(window)) => {
                if !self.compose_window(window, Some(Size { w, h }), scene) {
                    return false;
                }
                if job.cursors {
                    self.add_pointer_over(number, window, scene);
                }
            }
        }
        true
    }

    /// Composes `window` alone into `scene`, black if it is hidden from
    /// shares; whether it is there.
    pub(super) fn compose_window(
        &mut self,
        window: WindowId,
        within: Option<Size>,
        scene: &mut Scene,
    ) -> bool {
        let server = &self.server;
        self.desktop
            .compose_alone(window, within, scene, |at, rect, out| {
                match server.hidden_from_shares(at) {
                    true => blank(rect, false, out),
                    false => server.compose(at, rect, false, out),
                }
            })
    }

    /// The pointer over a window that is shown alone, unless it is elsewhere
    /// or the window is drawn at another size than it has.
    fn add_pointer_over(&mut self, number: u32, window: WindowId, scene: &mut Scene) {
        let Some(at) = self.desktop.window_pixels(window) else {
            return;
        };
        let near = |a: i32, b: i32| (a - b).abs() <= 1;
        let size = scene.size;
        if !near(at.size.w, size.w)
            || !near(at.size.h, size.h)
            || !self.desktop.pointer_over(window)
        {
            return;
        }
        // It is placed on the monitor, so the window goes there for it.
        shift(&mut scene.elements, minus(at.loc));
        let from = scene.elements.len();
        scene.size = Size {
            w: at.right(),
            h: at.bottom(),
        };
        self.add_pointer(number, scene);
        debug_assert!(scene.elements.len() >= from);
        shift(&mut scene.elements, at.loc);
        scene.size = size;
    }

    fn start_capture(
        &mut self,
        capturing: &mut Capturing,
        drawing: Drawing,
        number: u32,
        target: &Target,
    ) -> Next {
        let picture = match target {
            Target::Memory => Picture::Memory {
                into: &mut capturing.canvas,
                areas: &capturing.areas,
            },
            Target::Dmabuf(dmabuf) => Picture::Dmabuf(dmabuf),
        };
        let mut pixels = self.server.pixels();
        let drawn = self
            .backend
            .capture(number, &capturing.scene, picture, &mut pixels);
        pixels.finish();
        // What it reads of clients' dmabufs is theirs again once it is done.
        if let Some(fence) = self.backend.capture_fence() {
            self.server.read_by(&capturing.scene, fence);
        }
        if !matches!(self.backend, Backend::Headless(_)) && !self.backend.reads_clients() {
            self.server.release_pins();
        }
        self.tell_reading();
        if let Err(why) = drawn {
            crate::log!(Level::Warn, "a capture failed: {why}");
            self.server
                .capture_failed(drawing.job.key, Failure::Unknown);
            capturing.missed(drawing.job.key);
            return Next::Look;
        }
        if !self.backend.draws_on_gpu() {
            // The CPU's: drawn already.
            capturing.deliver(&mut self.server, drawing, None);
            return Next::Look;
        }
        capturing.flight = Some(drawing);
        self.land(capturing)
    }
}

fn minus(p: Point) -> Point {
    Point { x: -p.x, y: -p.y }
}

/// Leaves of a monitor's picture only `part`.
fn keep_part(scene: &mut Scene, part: Rect) {
    shift(&mut scene.elements, part.loc);
    (scene.size, scene.fullscreen) = (part.size, false);
    let whole = Rect::new(0, 0, part.size.w, part.size.h);
    let seen = |e: &Element| e.rect.intersects(&whole);
    let wallpaper = scene.elements.iter().take(scene.wallpaper);
    scene.wallpaper = wallpaper.filter(|e| seen(e)).count();
    scene.elements.retain(seen);
}
