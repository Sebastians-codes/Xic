//! When clients hear that a frame is wanted and when their content was shown.
//! Where the display says when it shows our pictures, its times and refresh
//! are passed on; otherwise content counts as shown with the frame.

use std::time::Duration;

use wire::proto::wp_presentation_feedback::{self, ev, kind};

use super::{Cx, Fault, Server};
use crate::handlers;

/// What the nested window is taken to refresh at until a display says.
const REFRESH_NANOSECONDS: u32 = 16_666_667;

/// How a picture was shown.
#[derive(Clone, Copy, Debug)]
pub struct Shown {
    /// On `CLOCK_MONOTONIC`.
    pub at: Duration,
    pub refresh: u32,
    pub sequence: u64,
    pub flags: u32,
}

impl Cx<'_> {
    /// Fires the frame callbacks of everything visible.
    pub fn fire_frames(&mut self) -> Result<(), Fault> {
        let resources = &mut *self.resources;
        // A display that tells answers for feedback itself.
        let untold = self.shared.composed == 0;
        let shown = untold.then_some(&mut resources.shown);
        resources.surfaces.take_frames(&mut resources.due, shown);
        let mut due = std::mem::take(&mut resources.due);
        let mut shown = std::mem::take(&mut resources.shown);
        // Truncated on purpose: the protocol's milliseconds wrap.
        let time = self.shared.now.as_millis() as u32;
        let now = Shown {
            at: self.shared.now,
            refresh: REFRESH_NANOSECONDS,
            sequence: self.shared.frames,
            flags: 0,
        };
        let result = due
            .drain(..)
            .try_for_each(|callback| handlers::wl_callback::done(self, callback, time));
        let result = result.and_then(|()| {
            shown
                .drain(..)
                .try_for_each(|feedback| self.presented(feedback, now))
        });
        self.resources.due = due;
        self.resources.shown = shown;
        result
    }

    /// A picture was made of what is visible: its feedback waits with it.
    fn composed(&mut self) {
        let number = self.shared.composed;
        let resources = &mut *self.resources;
        let awaiting = &mut resources.awaiting;
        resources
            .surfaces
            .take_feedback(|feedback| awaiting.push_back((number, feedback)));
    }

    /// Answers the feedbacks of every picture the display has answered for.
    fn answer(&mut self, shown: Option<Shown>) -> Result<(), Fault> {
        while let Some(&(number, feedback)) = self.resources.awaiting.front() {
            if number > self.shared.answered {
                break;
            }
            self.resources.awaiting.pop_front();
            match shown {
                Some(shown) => self.presented(feedback, shown)?,
                None => {
                    self.send(feedback, |out| ev::discarded(out, feedback))?;
                    self.destroy(feedback)?;
                }
            }
        }
        Ok(())
    }

    /// Tells a client its content has been shown.
    fn presented(&mut self, feedback: u32, shown: Shown) -> Result<(), Fault> {
        let (seconds, nanoseconds) = (shown.at.as_secs(), shown.at.subsec_nanos());
        // Whether our picture was scanned out says nothing of their buffer.
        let flags = shown.flags & !kind::ZERO_COPY;
        let sequence = shown.sequence;
        self.send(feedback, |out| {
            wp_presentation_feedback::ev::presented(
                out,
                feedback,
                (seconds >> 32) as u32,
                seconds as u32,
                nanoseconds,
                shown.refresh,
                (sequence >> 32) as u32,
                sequence as u32,
                flags,
            )
        })?;
        self.destroy(feedback)
    }
}

impl Server {
    /// A frame was shown: callbacks that waited for it fire.
    pub fn frame(&mut self) {
        let told = self.shared.lock.frame();
        self.tell_locked(told);
        self.shared.frames += 1;
        self.every_client(|cx| cx.fire_frames());
    }

    /// A picture of what is visible went to a display that will say when it
    /// shows it.
    pub fn composed(&mut self) {
        self.shared.composed += 1;
        self.every_client(|cx| {
            cx.composed();
            Ok(())
        });
    }

    /// The display showed, or with `None` never showed, the oldest picture
    /// it had not answered for.
    pub fn answered(&mut self, shown: Option<Shown>) {
        self.shared.answered += 1;
        let number = self.shared.answered;
        let told = self.shared.lock.answered(number, shown.is_some());
        // Never shown: the cover has to be drawn again.
        self.shared.changed |= self.shared.lock.undrawn();
        self.tell_locked(told);
        self.every_client(|cx| cx.answer(shown));
    }

    fn every_client(&mut self, mut act: impl FnMut(&mut Cx<'_>) -> Result<(), Fault>) {
        for index in 0..self.clients.capacity() {
            let Some(id) = self.clients.handle_at(index) else {
                continue;
            };
            let Some(client) = self.clients.get_mut(id) else {
                continue;
            };
            if let Err(fault) = client.with_cx(id, &mut self.shared, &mut act) {
                self.fail(id, fault);
            }
        }
    }
}
