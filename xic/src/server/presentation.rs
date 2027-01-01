//! When clients hear that a frame is wanted and when their content was shown.
//! Where the display says when it shows our pictures, its times and refresh
//! are passed on; otherwise content counts as shown with the frame.

use std::time::Duration;

use wire::proto::wp_presentation_feedback::{self, ev, kind};

use super::{Cx, Fault, Server};
use crate::handlers;

/// How a picture was shown.
#[derive(Clone, Copy, Debug)]
pub struct Shown {
    /// On `CLOCK_MONOTONIC`.
    pub at: Duration,
    pub refresh: u32,
    pub sequence: u64,
    pub flags: u32,
}

/// The nanoseconds from a picture shown to the refresh after, as ours are to
/// be timed by; 0 where there are none to aim at.
fn apart(shown: Shown) -> u32 {
    let aligned = shown.flags & (kind::VSYNC | kind::VARIABLE_RATE) == kind::VSYNC;
    if aligned { shown.refresh } else { 0 }
}

impl Cx<'_> {
    /// Fires the frame callbacks of everything visible.
    pub fn fire_frames(&mut self) -> Result<(), Fault> {
        // A display that tells answers for feedback itself.
        self.fire(self.shared.composed == 0)
    }

    /// The same, with `untold` where nobody else will answer for feedback.
    pub(super) fn fire(&mut self, untold: bool) -> Result<(), Fault> {
        let resources = &mut *self.resources;
        let shown = untold.then_some(&mut resources.shown);
        resources.surfaces.take_frames(&mut resources.due, shown);
        let mut due = std::mem::take(&mut resources.due);
        let mut shown = std::mem::take(&mut resources.shown);
        // Truncated on purpose: the protocol's milliseconds wrap.
        let time = self.shared.now.as_millis() as u32;
        let now = Shown {
            at: self.shared.now,
            // Nobody says: unknown.
            refresh: 0,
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
        self.resources.surfaces.refreshed(untold);
        result
    }

    /// A picture was made of what is visible: its feedback waits with it.
    fn composed(&mut self, picture: u32, on: u32) {
        self.resources.surfaces.latch();
        self.trace_shows();
        let resources = &mut *self.resources;
        let awaiting = &mut resources.awaiting;
        resources
            .surfaces
            .take_feedback(|feedback| awaiting.push_back((picture, feedback, on)));
    }

    /// Answers the feedbacks of `picture`. Once a later picture is shown,
    /// one nothing was said of never will be.
    fn answer(&mut self, picture: u32, shown: Option<Shown>, on: u32) -> Result<(), Fault> {
        let mut at = 0;
        while let Some(&(number, feedback, of)) = self.resources.awaiting.get(at) {
            // Another monitor's pictures are answered for by its own.
            if of != on {
                at += 1;
                continue;
            }
            // Numbers wrap round: later is less than half of them ahead.
            if number.wrapping_sub(picture).cast_signed() > 0 {
                break;
            }
            let of_it = number == picture;
            if !of_it && shown.is_none() {
                at += 1;
                continue;
            }
            self.resources.awaiting.remove(at);
            match shown.filter(|_| of_it) {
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
        // Whether our picture was scanned out says nothing of their buffer;
        // and the flags of version 3 are none of ours to send.
        let flags = shown.flags & !(kind::ZERO_COPY | kind::VARIABLE_RATE);
        // A rate that varies names its fastest from version 2; before, none.
        let variable = shown.flags & kind::VARIABLE_RATE != 0;
        let object = self.objects.get(feedback);
        let told = object.is_some_and(|o| o.version >= 2);
        let refresh = if variable && !told { 0 } else { shown.refresh };
        let sequence = shown.sequence;
        self.send(feedback, |out| {
            wp_presentation_feedback::ev::presented(
                out,
                feedback,
                (seconds >> 32) as u32,
                seconds as u32,
                nanoseconds,
                refresh,
                (sequence >> 32) as u32,
                sequence as u32,
                flags,
            )
        })?;
        self.destroy(feedback)
    }
}

impl Server {
    /// A frame was shown on every monitor: callbacks that waited for it fire.
    pub fn frame(&mut self) {
        self.lock_frame(None);
        self.frame_on(None);
    }

    /// The same of one monitor, by registry name, or of all.
    pub fn frame_on(&mut self, monitor: Option<u32>) {
        self.shared.frames += 1;
        self.on_beat(monitor, |cx| cx.fire_frames());
    }

    /// A picture of what is visible, on `monitor` or on all, was made for a
    /// display that will say when it shows it. Pictures' numbers are not
    /// shared between monitors.
    pub fn composed(&mut self, picture: u32, monitor: Option<u32>) {
        self.shared.composed = picture.into();
        let now = self.shared.now;
        self.shared.clocks.made(monitor.unwrap_or(0), picture, now);
        self.note_frames(picture, monitor);
        self.on_beat(monitor, |cx| {
            cx.composed(picture, monitor.unwrap_or(0));
            Ok(())
        });
    }

    /// The display showed, or with `None` never showed, picture `picture` of
    /// `monitor`.
    pub fn answered(&mut self, picture: u32, shown: Option<Shown>, monitor: Option<u32>) {
        let at = shown.map(|s| (s.at, s.refresh));
        let on = monitor.unwrap_or(0);
        self.shared.paces.answered(on, picture, at);
        if let Some(shown) = shown {
            // A rate that varies, or a picture shown without waiting for a
            // refresh, leaves none to aim at: one is shown once it is made.
            let clocks = &mut self.shared.clocks;
            clocks.shown(on, picture, shown.at, shown.refresh, apart(shown));
        }
        self.every_client(|cx| cx.answer(picture, shown, on));
    }

    /// Runs `act` on every client with only the surfaces of `monitor` taking
    /// part in refreshes; with `None`, all.
    fn on_beat(
        &mut self,
        monitor: Option<u32>,
        mut act: impl FnMut(&mut Cx<'_>) -> Result<(), Fault>,
    ) {
        self.every_client(|cx| {
            cx.resources.surfaces.beat = monitor;
            let done = act(cx);
            cx.resources.surfaces.beat = None;
            done
        });
    }

    pub(super) fn every_client(&mut self, mut act: impl FnMut(&mut Cx<'_>) -> Result<(), Fault>) {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(flags: u32) -> Shown {
        Shown {
            at: Duration::ZERO,
            refresh: 6_000_000,
            sequence: 0,
            flags,
        }
    }

    #[test]
    fn accepts_refreshes_to_aim_at_only_from_a_picture_shown_at_one_of_a_fixed_rate() {
        assert_eq!(apart(shown(kind::VSYNC | kind::HW_CLOCK)), 6_000_000);
        // One that tore, and one at a rate that varies.
        assert_eq!(apart(shown(kind::HW_COMPLETION)), 0);
        assert_eq!(apart(shown(kind::VSYNC | kind::VARIABLE_RATE)), 0);
    }
}
