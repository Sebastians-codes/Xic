//! The fake host's display: it refreshes at a rate of its own, on its own
//! monotonic clock, and says when it showed each picture it was given.

use std::time::Duration;

use wire::codec::{Args, Error};
use wire::proto::{Iface, wl_display, wp_presentation, wp_presentation_feedback};
use xic::event_loop::EventLoop;

use super::{Host, Reply};

#[derive(Default)]
pub struct Display {
    /// Nanoseconds a refresh takes; the host offers `wp_presentation` only
    /// with one.
    pub refresh: Option<u32>,
    /// The clock it says its times are on; `None` is `CLOCK_MONOTONIC`.
    pub clock: Option<u32>,
    /// Frame callbacks are answered before the presentation, not after.
    pub callbacks_first: bool,
    /// The next feedback to be answered is forgotten instead.
    pub forget: bool,
    /// How many refreshes after the next a picture is shown, as a host that
    /// composes right after a refresh does.
    pub late: u32,
    /// Feedbacks asked for the next commit, and for commits not yet shown,
    /// with the refreshes each has still to wait.
    asked: Vec<u32>,
    committed: Vec<(u32, u32)>,
    /// How many feedbacks were ever asked for.
    pub feedbacks: usize,
    refreshes: u64,
}

impl Host {
    pub(super) fn bound_presentation(&mut self, id: u32) {
        let clock = self.display.clock.unwrap_or(1);
        self.send(|out| wp_presentation::ev::clock_id(out, id, clock));
    }

    pub(super) fn presentation_request(
        &mut self,
        opcode: u16,
        args: &mut Args<'_, '_>,
    ) -> Result<(), Error> {
        let request = wp_presentation::Request::parse(opcode, args)?;
        if let wp_presentation::Request::Feedback { callback, .. } = request {
            self.add(callback, Iface::WpPresentationFeedback);
            self.display.asked.push(callback);
            self.display.feedbacks += 1;
        }
        Ok(())
    }

    pub(super) fn committed(&mut self) {
        let late = self.display.late;
        let asked = std::mem::take(&mut self.display.asked);
        self.display
            .committed
            .extend(asked.into_iter().map(|feedback| (feedback, late)));
    }

    /// The time of the latest refresh.
    pub fn shown_at(&self) -> Duration {
        let nanoseconds = u64::from(self.display.refresh.expect("a display"));
        Duration::from_nanos(nanoseconds * self.display.refreshes)
    }

    /// The next refresh: its time comes, what was committed is shown and the
    /// waiting frame callbacks fire.
    pub fn refresh(&mut self, server: &mut EventLoop) {
        let refresh = self.display.refresh.expect("a display");
        // Halfway there time has passed too, and what was due then is done.
        let step = Duration::from_nanos(refresh.into());
        server.advance(step / 2);
        self.exchange(server);
        server.advance(step - step / 2);
        self.display.refreshes += 1;
        if self.display.callbacks_first {
            self.answer_callbacks();
            self.present(refresh);
        } else {
            self.present(refresh);
            self.answer_callbacks();
        }
    }

    pub(super) fn answer_callbacks(&mut self) {
        for callback in std::mem::take(&mut self.seen.callbacks) {
            self.answer(Reply::Done(callback));
        }
    }

    fn present(&mut self, refresh: u32) {
        let (at, sequence) = (self.shown_at(), self.display.refreshes);
        let mut due = Vec::new();
        self.display.committed.retain_mut(|(feedback, wait)| {
            let now = *wait == 0;
            if now {
                due.push(*feedback);
            }
            *wait = wait.saturating_sub(1);
            !now
        });
        for feedback in due {
            if std::mem::take(&mut self.display.forget) {
                continue;
            }
            let (seconds, nanoseconds) = (at.as_secs() as u32, at.subsec_nanos());
            self.send(|out| {
                wp_presentation_feedback::ev::presented(
                    out,
                    feedback,
                    0,
                    seconds,
                    nanoseconds,
                    refresh,
                    0,
                    sequence as u32,
                    0xf,
                )
            });
            if self.rules.destroy(feedback) {
                self.send(|out| wl_display::ev::delete_id(out, 1, feedback));
            }
        }
    }

    /// Serves both sides until neither has anything to say, without a
    /// refresh.
    pub fn exchange(&mut self, server: &mut EventLoop) {
        let start = std::time::Instant::now();
        loop {
            self.flush();
            let mut busy = false;
            while server.turn(Some(Duration::ZERO)).unwrap() > 0 {
                busy = true;
                assert!(start.elapsed() < super::LIMIT, "xic never became idle");
            }
            if !(self.read() || busy) {
                return;
            }
            assert!(start.elapsed() < super::LIMIT, "the exchange never ended");
        }
    }
}
