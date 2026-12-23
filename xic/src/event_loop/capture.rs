//! The captures programs wait for: a monitor's picture composed once more,
//! compared with what their session got last, drawn into their buffer and
//! told as ready. A session's first capture is made as soon as it is asked
//! for; a later one once the monitor was shown a picture since the last, so
//! that no more are made than the monitor has refreshes, however fast they
//! are asked for. A pointer that moved by itself counts too, once a refresh.
//! The GPU is never waited for: a capture starts when it is idle, and is told
//! of on the turn that hears it is done. One is under way at a time.

use std::time::Duration;

use layout::{Point, Rect, Size};

use super::frames::Showed;
use super::{Backend, EventLoop};
use crate::log::Level;
use crate::render::blur::Spread;
use crate::render::capture::{Picture, Progress};
use crate::render::cpu;
use crate::render::scene::{Scene, intersection};
use crate::server::Server;
use crate::server::capture::{Failure, Job, Target};

/// What a session got.
#[derive(Default)]
struct Taken {
    key: u64,
    /// The monitor it captures.
    monitor: u32,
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
        // The renderer's one slot has a screenshot's picture in it.
        if self.shooting.flying() {
            return;
        }
        let mut capturing = std::mem::take(&mut self.capturing);
        capturing.wake = None;
        if self.land(&mut capturing) == Next::Look {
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

    /// Starts the capture `job` asks for, if it is due and can be.
    fn capture_one(&mut self, capturing: &mut Capturing, job: Job) -> Next {
        let found = self.desktop.monitors().map(|m| (m.number(), m.connector()));
        let number = found
            .into_iter()
            .find(|(_, c)| self.server.output_global(c) == Some(job.output))
            .map(|(number, _)| number);
        let Some(number) = number else {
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
        let pointer = self.desktop.pointer().filter(|_| job.cursors && !self.hid);
        // A pointer a host draws damages nothing of ours.
        let moved = taken.pointer != pointer;
        if !taken.due && taken.shown.is_some() {
            if !moved {
                return Next::Look;
            }
            let next = taken.started + self.refresh(job.output);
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
        self.compose_aside(number, job.cursors, &mut capturing.scene);
        let (scene, changed) = (&capturing.scene, &mut capturing.changed);
        // Until the session has heard of a new size.
        let (w, h) = job.size;
        if scene.size != (Size { w, h }) {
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

    /// How long the monitor of registry name `output` shows one picture.
    fn refresh(&self, output: u32) -> Duration {
        const USUAL: u64 = 60_000;
        let told = self.server.shared.outputs.get(output);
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
