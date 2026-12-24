//! The frame trace, with `XIC_DEBUG=frames`: one log line for each client
//! commit held back or taking effect, each picture made and the content of
//! every surface it shows, each refresh clients were told of, and when the
//! display showed a picture. `scripts/frames_report.py` turns it into frame
//! times;
//! off, it costs a load of one flag. Times are microseconds of
//! `CLOCK_MONOTONIC`; a surface is named `client.surface` by slot and
//! generation (`index:generation`), never the same for two surfaces in a run.
//!
//! ```text
//! held T C.S fence|barrier|time    a commit waits before taking effect
//! applied T C.S VERSION WxH        a commit took effect
//! composed T PICTURE MONITOR       a picture was made for the display
//! sent T PICTURE MONITOR           it went to the display or the host
//!                                  (`backend::cpu_time::trace_sent`)
//!   shows C.S VERSION WxH          after it, each surface it shows
//! frame T MONITOR                  clients were told a refresh passed
//! shown PICTURE MONITOR AT REFRESH_NS FLAGS
//! discarded PICTURE MONITOR
//! ```
//! `MONITOR` is the backend's number of it (0 nested). `FLAGS` are
//! `wp_presentation_feedback`'s kinds; `zero_copy` (8) says the
//! display showed a client's buffer itself, not a composed picture.

use std::time::Duration;

use super::Waits;
use super::{ClientId, Cx, Shown};
use crate::log;
use crate::surface::SurfaceId;

fn us(at: Duration) -> u128 {
    at.as_micros()
}

/// How a surface is named in the trace.
struct Named(ClientId, SurfaceId);

impl std::fmt::Display for Named {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (c, s) = (self.0, self.1);
        write!(
            f,
            "{}:{}.{}:{}",
            c.index(),
            c.generation(),
            s.index(),
            s.generation()
        )
    }
}

pub(crate) fn wait_name(wait: Waits) -> &'static str {
    match wait {
        Waits::Fence => "fence",
        Waits::Barrier => "barrier",
        Waits::Time => "time",
        Waits::Turn => "turn",
    }
}

impl Cx<'_> {
    pub(crate) fn trace_held(&self, surface: SurfaceId, why: &'static str) {
        if log::frame_trace() {
            let (at, name) = (us(self.shared.now), Named(self.client, surface));
            let surfaces = &self.resources.surfaces;
            let of = surfaces.get(surface).map(|s| &s.pending);
            let timed = of.and_then(|of| surfaces.timed(surface, of));
            let on = surfaces.output_of(surface);
            match timed.filter(|_| why == "time") {
                // What the client asked for, and when we mean to let go.
                Some(target) => {
                    let (asked, free) = (us(target), us(self.shared.clocks.release_at(on, target)));
                    log::frame(format_args!("held {at} {name} {why} {asked} {free}"));
                }
                None => log::frame(format_args!("held {at} {name} {why}")),
            }
        }
    }

    pub(crate) fn trace_applied(&self, surface: SurfaceId) {
        if !log::frame_trace() {
            return;
        }
        let Some(current) = self.resources.surfaces.get(surface).map(|s| &s.current) else {
            return;
        };
        let (w, h) = current.size().unwrap_or_default();
        let (at, name) = (us(self.shared.now), Named(self.client, surface));
        let version = current.version;
        log::frame(format_args!("applied {at} {name} {version} {w}x{h}"));
    }

    /// What of this client the picture just made holds.
    pub(super) fn trace_shows(&self) {
        if log::frame_trace() {
            let client = self.client;
            self.resources.surfaces.each_shown(|id, version, (w, h)| {
                let name = Named(client, id);
                log::frame(format_args!("shows {name} {version} {w}x{h}"));
            });
        }
    }
}

/// One turn of the loop that mattered to timing: it was to wake by `due` and
/// woke at `woke` after asking at `asked`; of the wait and of the turn up to
/// `done`, how long the thread waited for a processor (`queued`).
pub fn turn(
    asked: Duration,
    due: Option<Duration>,
    woke: Duration,
    done: Duration,
    queued: [Duration; 2],
    ran: Duration,
) {
    let late = due.map_or(Duration::ZERO, |due| woke.saturating_sub(due));
    let slow = Duration::from_millis(2);
    if late > slow || done.saturating_sub(woke) > slow || queued.iter().any(|q| *q > slow) {
        let due = due.map_or(0, us);
        let (asked, woke, done) = (us(asked), us(woke), us(done));
        let [waking, working] = queued.map(us);
        log::frame(format_args!(
            "turn {woke} asked {asked} due {due} late {} done {done} queued_waking {waking} queued_working {working} cpu {}",
            late.as_micros(),
            ran.as_micros()
        ));
    }
}

/// Picture `picture` of monitor `monitor` was made at `now`; called before
/// the server hears of it, whose `shows` lines follow.
pub fn composed(now: Duration, picture: u32, monitor: u32) {
    if log::frame_trace() {
        let at = us(now);
        log::frame(format_args!("composed {at} {picture} {monitor}"));
    }
}

/// Clients of monitor `monitor` are told at `now` that a refresh passed.
pub fn frame(now: Duration, monitor: u32) {
    if log::frame_trace() {
        let at = us(now);
        log::frame(format_args!("frame {at} {monitor}"));
    }
}

/// The display showed picture `picture` of `monitor`, or with `None` never.
pub fn answered(picture: u32, shown: Option<Shown>, monitor: u32) {
    if !log::frame_trace() {
        return;
    }
    match shown {
        Some(s) => {
            let (at, refresh, flags) = (us(s.at), s.refresh, s.flags);
            log::frame(format_args!(
                "shown {picture} {monitor} {at} {refresh} {flags}"
            ));
        }
        None => log::frame(format_args!("discarded {picture} {monitor}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handles::Slots;

    #[test]
    fn a_surface_is_named_by_slot_and_generation_of_it_and_its_client() {
        let named = Named(ClientId::made(2), SurfaceId::made(5));
        assert_eq!(named.to_string(), format!("2:{0}.5:{0}", u32::MAX));
    }

    #[test]
    fn a_slot_taken_again_has_another_generation() {
        let mut slots: Slots<()> = Slots::default();
        let first = slots.insert(());
        slots.remove(first);
        let again = slots.insert(());
        assert_eq!(first.index(), again.index());
        assert_ne!(first.generation(), again.generation());
    }

    #[test]
    fn names_what_a_held_commit_waits_for() {
        assert_eq!(wait_name(Waits::Barrier), "barrier");
        assert_eq!(wait_name(Waits::Time), "time");
    }
}
