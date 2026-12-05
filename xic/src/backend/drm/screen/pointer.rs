//! The pointer on a screen's cursor plane: its picture in one of two small
//! buffers, told to the plane with whatever picture is committed next, or by
//! a commit of its own just before a refresh.

use std::io;
use std::time::Duration;

use super::{Gpu, Screen};
use crate::backend::drm::atomic::{OnPlane, Request};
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
const VARYING: Duration = Duration::from_millis(33);
/// And how soon one the kernel was not ready for is tried again.
const AGAIN: Duration = Duration::from_millis(1);

pub(super) struct Pointer {
    sprite: Sprite,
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
                    "{name}: the pointer is composed, no buffer for it: {error}"
                );
                None
            }
        }
    }

    pub fn remove(self, card: &Card) {
        self.buffers.into_iter().for_each(|b| b.remove(card));
    }
}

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
        pointer.cursor.arm(now, self.vblank, period, slow);
        true
    }

    /// Adds to `request` what the plane is to be told, and its picture to the
    /// buffer it is to be shown from; `setting` says all of it is to be said.
    pub(super) fn tell_cursor(&mut self, request: &mut Request, setting: bool) -> Option<Step> {
        let pipe = &self.plan.pipe;
        let pointer = self.pointer.as_mut()?;
        if setting {
            pointer.cursor.forget();
        }
        let step = pointer.cursor.step()?;
        let shows = step.shows.map(|(buffer, at)| {
            if step.write {
                pointer.buffers[buffer].write(pointer.sprite.pixels());
                pointer.cursor.wrote(step);
            }
            OnPlane {
                framebuffer: pointer.buffers[buffer].framebuffer,
                at,
                size: pointer.size,
            }
        });
        pipe.cursor(request, shows);
        Some(step)
    }

    pub(super) fn cursor_told(&mut self, step: Option<Step>) {
        if let Some((pointer, step)) = self.pointer.as_mut().zip(step) {
            pointer.cursor.committed(step);
        }
    }

    /// Whether the cursor in `request`, which the kernel refused with
    /// `flags`, is why: if so it is left to the picture from now on. The
    /// kernel is asked whether the rest would pass without it.
    pub(super) fn cursor_at_fault(
        &mut self,
        card: &Card,
        mut request: Request,
        step: Option<Step>,
        flags: u32,
        error: &io::Error,
    ) -> bool {
        let plane = self.plan.pipe.cursor_plane();
        let (Some(step), Some(plane)) = (step, plane) else {
            return false;
        };
        request.remove(plane);
        let test = uapi::ATOMIC_TEST_ONLY | flags & uapi::ATOMIC_ALLOW_MODESET;
        let rest = request.is_empty() || card.commit(&request, test, 0).is_ok();
        let way = self.way();
        let Some(pointer) = self.pointer.as_mut().filter(|_| rest) else {
            return false;
        };
        let what = if step.shows.is_some() {
            "shown"
        } else {
            "darkened"
        };
        crate::log!(
            Level::Warn,
            "{way}: the cursor plane was refused being {what}, the pointer is composed: {error}"
        );
        pointer.cursor.refused();
        (self.want, self.refused) = (true, true);
        true
    }

    /// When a commit of the cursor alone is to be made, if one can be then.
    pub fn cursor_due(&self) -> Option<Duration> {
        let due = self.pointer.as_ref()?.cursor.due()?;
        let can = self.flips.ready() && !self.flips.modeset_due() && self.flips.front().is_some();
        can.then_some(due)
    }

    /// A picture of ours or a client's was shown at the refresh at `at`.
    pub fn cursor_paced(&mut self, at: Duration) {
        if let Some(pointer) = &mut self.pointer {
            pointer.cursor.shown(at);
        }
    }

    /// Moves the cursor plane by a commit of its own, if it is time and no
    /// picture is due on the refresh that would take.
    pub fn move_cursor(&mut self, gpu: &mut Gpu, card: &Card, now: Duration) -> io::Result<()> {
        if self.cursor_due().is_none_or(|due| due > now) {
            return Ok(());
        }
        let period = Duration::from_nanos(choose::refresh_ns(&self.plan.mode).into());
        let (vblank, varying) = (self.vblank, self.vrr.on());
        let pointer = self.pointer.as_mut();
        if !pointer.is_some_and(|p| p.cursor.turn(now, vblank, period, varying)) {
            return Ok(());
        }
        let want = self.want;
        let commit = self.flips.picture(Source::Kept, false);
        self.commit(gpu, card, &[], commit, false)?;
        self.want |= want;
        if let Some(pointer) = &mut self.pointer {
            // Not taken just now.
            if pointer.cursor.due().is_some() {
                pointer.cursor.postpone(now + AGAIN);
            }
        }
        Ok(())
    }

    pub(super) fn cursor_framebuffers(&self) -> impl Iterator<Item = u32> {
        let pointer = self.pointer.iter();
        pointer.flat_map(|p| p.buffers.iter().map(|b| b.framebuffer))
    }

    pub(super) fn has_cursor(&self) -> bool {
        self.pointer.is_some()
    }

    /// The display is ours anew.
    pub fn resume_cursor(&mut self) {
        if let Some(pointer) = &mut self.pointer {
            pointer.cursor.resume();
        }
    }
}

/// The cursor plane's buffers for a screen, where xic is to use one and the
/// card has one for it.
pub(super) fn of(card: &Card, plan: &crate::backend::drm::plan::Plan) -> Option<Pointer> {
    let size = plan.cursor_size.filter(|_| config::CURSOR_PLANE)?;
    Pointer::new(card, size, &plan.name)
}
