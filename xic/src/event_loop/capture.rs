//! The captures programs wait for: a monitor's picture composed once more,
//! compared with what their session got last, drawn into their buffer and
//! told as ready. A session's first capture is made as soon as it is asked
//! for; a later one once the monitor shows something else.

use layout::{Point, Rect, Size};

use super::frames::{Showed, compose};
use super::{Backend, EventLoop};
use crate::log::Level;
use crate::render::blur::Spread;
use crate::render::capture::Picture;
use crate::render::cpu;
use crate::render::scene::Scene;
use crate::server::capture::{Failure, Job, Target};

/// What a session got.
#[derive(Default)]
struct Taken {
    key: u64,
    /// The last of its requests looked at.
    request: u64,
    /// The picture in its last ready frame, once there is one.
    shown: Option<Scene>,
    /// Where the pointer was in it.
    pointer: Option<Point>,
}

/// Reused from one capture to the next.
#[derive(Default)]
pub(super) struct Capturing {
    jobs: Vec<Job>,
    taken: Vec<Taken>,
    scene: Scene,
    canvas: Vec<u32>,
    changed: Vec<Rect>,
    areas: Vec<Rect>,
    spread: Spread,
    /// The monitors shown something since captures were last looked at, a
    /// bit each.
    drawn: u32,
}

/// Monitors past the last bit share it: they are looked at the more often.
fn bit(monitor: u32) -> u32 {
    1 << monitor.min(31)
}

impl EventLoop {
    /// Makes the captures waited for that can be made now, `showed` saying
    /// which monitors were just shown something.
    pub(super) fn capture(&mut self, showed: &[Showed]) {
        if !self.server.capturing() && self.capturing.taken.is_empty() {
            return;
        }
        for shown in showed.iter().filter(|s| s.current) {
            self.capturing.drawn |= bit(shown.monitor);
        }
        // Someone waits to hear that the GPU is done: drawing now would take
        // that news from them, and a frame held for it would never go out.
        // That news brings a turn, and captures are looked at again.
        if self.backend.gpu_wait().is_some() {
            return;
        }
        let mut capturing = std::mem::take(&mut self.capturing);
        self.server.capture_jobs(&mut capturing.jobs);
        capturing.taken.retain(|t| self.server.captured(t.key));
        let mut drew = false;
        for at in 0..capturing.jobs.len() {
            let job = capturing.jobs[at];
            drew |= self.capture_one(&mut capturing, job);
        }
        capturing.drawn = 0;
        self.capturing = capturing;
        // The renderer may have waited for a monitor's frame on the way.
        if drew {
            self.tell_reading();
        }
    }

    /// Whether the renderer was used.
    fn capture_one(&mut self, capturing: &mut Capturing, job: Job) -> bool {
        let found = self.desktop.monitors().map(|m| (m.number(), m.connector()));
        let number = found
            .into_iter()
            .find(|(_, c)| self.server.output_global(c) == Some(job.output))
            .map(|(number, _)| number);
        let Some(number) = number else {
            return false;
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
        let pointer = self.desktop.pointer().filter(|_| job.cursors);
        // A pointer a host draws damages nothing of ours.
        let moved = taken.pointer != pointer;
        let drawn = capturing.drawn & bit(number) != 0;
        if taken.request == job.request && !drawn && !moved {
            return false;
        }
        taken.request = job.request;
        self.compose_aside(number, job.cursors, &mut capturing.scene);
        let scene = &capturing.scene;
        // Until the session has heard of a new size.
        if scene.size
            != (Size {
                w: job.size.0,
                h: job.size.1,
            })
        {
            return false;
        }
        let changed = &mut capturing.changed;
        cpu::damage(taken.shown.as_ref(), scene, changed);
        capturing
            .spread
            .spread(taken.shown.as_ref(), scene, changed);
        if changed.is_empty() {
            return false;
        }
        let areas = &mut capturing.areas;
        areas.clear();
        let Some(target) = self.server.capture_target(job.key, areas) else {
            self.server.capture_failed(job.key, Failure::Unknown);
            return false;
        };
        let whole = Rect::new(0, 0, scene.size.w, scene.size.h);
        let stale = std::mem::take(areas);
        for rect in stale.iter().chain(changed.iter()) {
            cpu::add(areas, crate::render::scene::intersection(*rect, whole));
        }
        match self.take_picture(number, scene, target, job.key, &mut capturing.canvas, areas) {
            Ok(()) => {
                let at = self.now();
                self.server.capture_ready(job.key, changed, at);
                taken.shown.get_or_insert_default().copy_from(scene);
                taken.pointer = pointer;
            }
            Err(why) => {
                crate::log!(Level::Warn, "a capture failed: {why}");
                self.server.capture_failed(job.key, Failure::Unknown);
            }
        }
        true
    }

    /// Composes monitor `number`'s picture with nothing of the desktop taken
    /// as shown by it.
    fn compose_aside(&mut self, number: u32, cursors: bool, scene: &mut Scene) {
        let server = &self.server;
        self.desktop
            .aside(|desktop| compose(desktop, server, number, scene));
        if cursors {
            self.add_pointer(number, scene);
        }
    }

    fn take_picture(
        &mut self,
        number: u32,
        scene: &Scene,
        target: Target,
        key: u64,
        canvas: &mut Vec<u32>,
        areas: &[Rect],
    ) -> Result<(), String> {
        let mut pixels = self.server.pixels();
        let drawn = match &target {
            Target::Memory => {
                let picture = Picture::Memory {
                    into: canvas,
                    areas,
                };
                self.backend.capture(number, scene, picture, &mut pixels)
            }
            Target::Dmabuf(dmabuf) => {
                let picture = Picture::Dmabuf(dmabuf);
                self.backend.capture(number, scene, picture, &mut pixels)
            }
        };
        pixels.finish();
        if !matches!(self.backend, Backend::Headless(_)) && !self.backend.reads_clients() {
            self.server.release_pins();
        }
        drawn?;
        match target {
            Target::Memory => self
                .server
                .capture_write(key, areas, canvas, scene.size)
                .map_err(|e| format!("writing the buffer: {e}")),
            Target::Dmabuf(_) => Ok(()),
        }
    }
}
