//! What was picked: read back where the GPU keeps its picture, and handed to
//! the program that saves it.

use std::io;
use std::os::fd::OwnedFd;
use std::process::Stdio;

use layout::{Point, Rect, Size};

use super::{Flight, Shooting, Step, Subject};
use crate::backend::shm::Mapping;
use crate::backend::spawn::Spawner;
use crate::backend::trusted;
use crate::config;
use crate::event_loop::EventLoop;
use crate::log::Level;
use crate::render::capture::Picture;
use crate::render::scene::{Content, Element};

/// What the log calls the program that saves a screenshot.
const SAVER: &str = "the screenshot's program";

/// Rows of `size` in memory, the `part` of them to save, and whether anything
/// is seen through them.
struct Picked {
    memory: OwnedFd,
    size: Size,
    part: Rect,
    clear: bool,
}

/// Only a window alone has anything clear.
fn clear(of: Subject) -> bool {
    matches!(of, Subject::Window { .. })
}

impl EventLoop {
    /// The picture the GPU keeps that has what was chosen, and which part of
    /// it is to be read back.
    pub(super) fn uncut(&self, shooting: &Shooting) -> Option<(Element, Rect, Subject)> {
        let (got, part) = shooting.found(shooting.wanted?)?;
        let shown = got.frozen.shown;
        let there = self.server.shared.kept_pictures.of(shown.key).is_some();
        if there || part.size.w <= 0 || part.size.h <= 0 {
            return None;
        }
        let Size { w, h } = got.frozen.size;
        let place = Rect::new(-part.loc.x, -part.loc.y, w, h);
        let element = Element::new(Content::Surface(shown), place, 0);
        Some((element, part, got.of))
    }

    /// Starts reading back what was chosen.
    pub(super) fn cut(&mut self, shooting: &mut Shooting) -> Step {
        let Some((element, part, of)) = self.uncut(shooting) else {
            return Step::Wait;
        };
        let Content::Surface(shown) = element.content else {
            return Step::Wait;
        };
        if !self.backend.keeps(shown.key) {
            self.failed(shooting, "its picture is gone");
            return Step::Wait;
        }
        let scene = &mut shooting.scene;
        (scene.size, scene.fullscreen) = (part.size, false);
        scene.elements.clear();
        scene.elements.push(element);
        let areas = &[Rect {
            loc: Point::default(),
            size: part.size,
        }];
        let into = &mut shooting.canvas;
        let picture = Picture::Memory { into, areas };
        let (Subject::Monitor(on) | Subject::Window { on, .. }) = of;
        let mut pixels = self.server.pixels();
        let drawn = self.backend.capture(on, scene, picture, &mut pixels);
        pixels.finish();
        self.tell_reading();
        match drawn {
            Ok(()) => shooting.flight = Some(Flight::Cut),
            Err(why) => self.failed(shooting, &why),
        }
        Step::On
    }

    /// Hands over what was read back.
    pub(super) fn cut_done(
        &mut self,
        shooting: &mut Shooting,
        memory: Option<io::Result<Mapping>>,
    ) {
        let of = self.uncut(shooting).map(|(_, _, of)| of);
        let size = shooting.scene.size;
        match (of, memory.map(|m| m.and_then(|m| m.share()))) {
            (Some(of), Some(Ok(memory))) => {
                let part = Rect::new(0, 0, size.w, size.h);
                self.hand_over(
                    shooting,
                    Picked {
                        memory,
                        size,
                        part,
                        clear: clear(of),
                    },
                );
            }
            (_, Some(Err(error))) => self.failed(shooting, &error.to_string()),
            _ => self.failed(shooting, "it could not be read back"),
        }
    }

    fn failed(&mut self, shooting: &mut Shooting, why: &str) {
        crate::log!(Level::Warn, "no screenshot: {why}");
        self.let_go(shooting);
    }

    fn hand_over(&mut self, shooting: &mut Shooting, picked: Picked) {
        self.save(picked);
        let took = self.now().saturating_sub(shooting.since);
        crate::log!(Level::Debug, "screenshot: handed over after {took:?}");
        self.let_go(shooting);
    }

    /// Hands over what was chosen once its picture is there, or gives up on
    /// one that will not come.
    pub(super) fn finish_shot(&mut self, shooting: &mut Shooting) {
        let Some(taken) = shooting.wanted else {
            return;
        };
        let coming = shooting.flight.is_some() || !shooting.queue.is_empty();
        let Some((got, part)) = shooting.found(taken) else {
            if !coming {
                self.failed(shooting, &format!("{taken:?} has no picture"));
            }
            return;
        };
        if part.size.w <= 0 || part.size.h <= 0 {
            return self.failed(shooting, "there is nothing in it");
        }
        let kept = self.server.shared.kept_pictures.of(got.frozen.shown.key);
        // One the GPU keeps is read back first.
        let Some(kept) = kept else {
            return;
        };
        match kept.memory.share() {
            Ok(memory) => {
                let picked = Picked {
                    memory,
                    size: kept.size,
                    part,
                    clear: clear(got.of),
                };
                self.hand_over(shooting, picked);
            }
            Err(error) => self.failed(shooting, &error.to_string()),
        }
    }

    /// Starts the program that saves what was picked.
    fn save(&mut self, picked: Picked) {
        let Picked {
            memory, size, part, ..
        } = picked;
        let numbers = [
            size.w,
            size.h,
            part.loc.x,
            part.loc.y,
            part.size.w,
            part.size.h,
        ];
        let numbers = numbers.map(|n| n.to_string());
        let mut argv = config::SHOT.to_vec();
        argv.extend(numbers.iter().map(String::as_str));
        if picked.clear {
            argv.push("clear");
        }
        if matches!(self.spawner, Spawner::Keep(_)) {
            // Headless: only noted.
            let noted = self.spawner.start(&argv, |command| {
                command.stdin(Stdio::from(memory));
            });
            debug_assert!(matches!(noted, Ok(None)));
            return;
        }
        let around = self.surroundings();
        let started = trusted::start(&argv, |command| {
            around(command);
            command.stdin(Stdio::from(memory));
        });
        drop(around);
        let (child, socket) = match started {
            Ok(started) => started,
            Err(error) => {
                crate::log!(Level::Warn, "no screenshot: {error}");
                return;
            }
        };
        match self.connect_trusted(socket) {
            Ok(_) => self.leave(SAVER, child),
            Err(error) => {
                crate::log!(Level::Warn, "no screenshot: {error}");
                self.end(SAVER, child);
            }
        }
    }
}
