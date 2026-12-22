//! The pointer on a screen's cursor plane: its picture in one of two small
//! buffers, told to the plane with whatever picture is committed next, or by
//! a commit of its own just before a refresh. What lies over a game goes on
//! the overlay plane the same way (`above.rs`).

use std::io;
use std::time::Duration;

use super::{Gpu, Screen};
use crate::backend::drm::atomic::{OnPlane, Overlay, Pipe, Request};
use crate::backend::drm::card::Card;
use crate::backend::drm::cursor::{Cursor, Sprite, Step};
use crate::backend::drm::dumb::{ARGB8888, Dumb};
use crate::backend::drm::flips::Source;
use crate::backend::drm::{choose, uapi};
use crate::config;
use crate::log::Level;
use crate::render::cpu::Pixels;
use crate::render::scene::Element;

/// How long a commit of the cursor alone waits after the last picture where
/// the refresh rate varies.
pub(super) const VARYING: Duration = Duration::from_millis(33);
/// And how soon one the kernel was not ready for is tried again.
const AGAIN: Duration = Duration::from_millis(1);

pub(super) struct Pointer {
    pub sprite: Sprite,
    buffers: [Dumb; 2],
    pub cursor: Cursor,
    size: (u32, u32),
}

impl Pointer {
    /// For a plane of `size`; `None` where its buffers cannot be had.
    pub fn new(card: &Card, size: (u32, u32), name: &str) -> Option<Self> {
        let make = || Dumb::new(card, size, ARGB8888);
        let buffers = make().and_then(|first| match make() {
            Ok(second) => Ok([first, second]),
            Err(error) => {
                first.remove(card);
                Err(error)
            }
        });
        match buffers {
            Ok(buffers) => Some(Pointer {
                sprite: Sprite::new(size),
                buffers,
                cursor: Cursor::default(),
                size,
            }),
            Err(error) => {
                crate::log!(
                    Level::Warn,
                    "{name}: no buffers for a small plane, it is composed: {error}"
                );
                None
            }
        }
    }

    pub fn remove(self, card: &Card) {
        self.buffers.into_iter().for_each(|b| b.remove(card));
    }

    pub fn framebuffers(&self) -> impl Iterator<Item = u32> {
        self.buffers.iter().map(|b| b.framebuffer)
    }

    /// Adds to `request` what the plane `on` is to be told, and its picture
    /// to the buffer it is to be shown from; `setting` says all of it is to
    /// be said.
    fn tell(
        &mut self,
        (pipe, on): (&Pipe, Option<Overlay>),
        request: &mut Request,
        setting: bool,
    ) -> Option<Step> {
        if setting {
            self.cursor.forget();
        }
        let step = self.cursor.step()?;
        let shows = step.shows.map(|(buffer, at)| {
            if step.write {
                self.buffers[buffer].write(self.sprite.pixels());
                self.cursor.wrote(step);
            }
            OnPlane {
                framebuffer: self.buffers[buffer].framebuffer,
                at,
                size: self.size,
            }
        });
        pipe.small(on, request, shows);
        Some(step)
    }
}

/// What a commit tells the cursor plane and the overlay plane.
pub(super) type Steps = [Option<Step>; 2];

impl Screen {
    /// Takes `elements`, this monitor's pointer, onto the cursor plane; false
    /// if they are to be composed into the picture instead.
    pub fn point(&mut self, elements: &[Element], pixels: &mut impl Pixels, now: Duration) -> bool {
        let Some(pointer) = &mut self.pointer else {
            return false;
        };
        if elements.is_empty() {
            pointer.cursor.want(None, false);
        } else {
            let works = pointer.cursor.works();
            let placed = works
                .then(|| pointer.sprite.draw(elements, pixels))
                .flatten();
            let Some(placed) = placed else {
                // The picture takes it, and darkens the plane with it.
                pointer.cursor.want(None, false);
                return false;
            };
            pointer.cursor.want(Some(placed.at), placed.redrawn);
        }
        let period = Duration::from_nanos(choose::refresh_ns(&self.plan.mode).into());
        let slow = self.vrr.on().then_some(VARYING);
        pointer.cursor.arm(now, self.vblank, period, slow, false);
        true
    }

    /// Adds to `request` what the small planes are to be told; `setting` says
    /// all of it is to be said.
    pub(super) fn tell_small(&mut self, request: &mut Request, setting: bool) -> Steps {
        let pipe = &self.plan.pipe;
        let pointer = self.pointer.as_mut();
        let above = self.above.as_mut();
        [
            pointer.and_then(|p| p.tell((pipe, pipe.pointer), request, setting)),
            above.and_then(|p| p.tell((pipe, pipe.above), request, setting)),
        ]
    }

    /// A commit telling them `steps` went through; `again` says it tells of
    /// the next refresh.
    pub(super) fn small_told(&mut self, steps: Steps, again: bool) {
        self.awaited &= !again;
        for (small, step) in [&mut self.pointer, &mut self.above].into_iter().zip(steps) {
            match (small, step) {
                (Some(small), Some(step)) => small.cursor.committed(step),
                (Some(small), None) if again => small.cursor.told_nothing(),
                _ => {}
            }
        }
    }

    /// Whether a small plane in `request`, which the kernel refused with
    /// `flags`, is why: if so what it shows is left to the picture from now
    /// on. The kernel is asked whether the rest would pass without it.
    pub(super) fn small_at_fault(
        &mut self,
        card: &Card,
        request: &Request,
        steps: Steps,
        flags: u32,
        error: &io::Error,
    ) -> bool {
        let way = self.way();
        let (pipe, test) = (
            self.plan.pipe,
            uapi::ATOMIC_TEST_ONLY | flags & uapi::ATOMIC_ALLOW_MODESET,
        );
        let planes = [
            ("cursor", pipe.pointer, &mut self.pointer),
            ("overlay", pipe.above, &mut self.above),
        ];
        for ((name, on, small), step) in planes.into_iter().zip(steps) {
            let (Some(on), Some(small), Some(step)) = (on, small, step) else {
                continue;
            };
            let mut rest = request.clone();
            rest.remove(on.plane);
            if !rest.is_empty() && card.commit(&rest, test, 0).is_err() {
                continue;
            }
            let what = if step.shows.is_some() {
                "shown"
            } else {
                "darkened"
            };
            crate::log!(
                Level::Warn,
                "{way}: the {name} plane was refused being {what}, it is composed: {error}"
            );
            small.cursor.refused();
            (self.want, self.refused) = (true, true);
            return true;
        }
        false
    }

    /// When a commit of the small planes alone is to be made, if one can be
    /// then.
    pub fn small_due(&self) -> Option<Duration> {
        let small = self.pointer.iter().chain(&self.above);
        let due = small.filter_map(|p| p.cursor.due()).min()?;
        let can = self.flips.ready() && !self.flips.modeset_due() && self.flips.front().is_some();
        can.then_some(due)
    }

    /// A picture of ours or a client's was shown at the refresh at `at`.
    pub fn small_paced(&mut self, at: Duration) {
        for small in self.pointer.iter_mut().chain(&mut self.above) {
            small.cursor.shown(at);
        }
    }

    /// Tells the small planes by a commit of their own, if it is time and no
    /// picture is due on the refresh that would take.
    pub fn move_small(&mut self, gpu: &mut Gpu, card: &Card, now: Duration) -> io::Result<()> {
        if self.small_due().is_none_or(|due| due > now) {
            return Ok(());
        }
        let period = Duration::from_nanos(choose::refresh_ns(&self.plan.mode).into());
        let (vblank, varying) = (self.vblank, self.vrr.on());
        let mut turn = false;
        for small in self.pointer.iter_mut().chain(&mut self.above) {
            let due = small.cursor.due().is_some_and(|due| due <= now);
            turn |= due && small.cursor.turn(now, vblank, period, varying);
        }
        if !turn {
            return Ok(());
        }
        let (want, again) = (self.want, self.awaited);
        if let Some(above) = self.above.as_mut().filter(|_| again) {
            // A commit has to name some plane to tell of a refresh.
            above.cursor.forget();
        }
        let commit = self.flips.picture(Source::Kept, again);
        self.commit(gpu, card, &[], commit, false)?;
        self.want |= want;
        for small in self.pointer.iter_mut().chain(&mut self.above) {
            // Not taken just now.
            if small.cursor.due().is_some_and(|due| due <= now) {
                small.cursor.postpone(now + AGAIN);
            }
        }
        Ok(())
    }

    pub(super) fn small_framebuffers(&self) -> impl Iterator<Item = u32> {
        let small = self.pointer.iter().chain(&self.above);
        small.flat_map(Pointer::framebuffers)
    }

    /// The display is ours anew.
    pub fn resume_small(&mut self) {
        for small in self.pointer.iter_mut().chain(&mut self.above) {
            small.cursor.resume();
        }
    }
}

/// The cursor plane's buffers for a screen, where xic is to use one and the
/// card has one for it.
pub(super) fn of(card: &Card, plan: &crate::backend::drm::plan::Plan) -> Option<Pointer> {
    let size = plan.cursor_size.filter(|_| config::CURSOR_PLANE)?;
    Pointer::new(card, size, &plan.name)
}
