//! When the host showed our pictures: asked for with every one, and passed on
//! with the host's times and refresh. Only a host that tells them on
//! `CLOCK_MONOTONIC`, the clock our clients are told, is asked.

use std::io;
use std::time::Duration;

use wire::codec::{Args, Error};
use wire::proto::{wp_presentation, wp_presentation_feedback};

use super::Nested;
use super::events::Heard;
use super::objects::Role;
use crate::backend::Event;

/// `CLOCK_MONOTONIC`.
const MONOTONIC: u32 = 1;

impl Nested {
    /// Asks when the commit about to be sent is shown.
    pub(super) fn ask_timing(&mut self) -> io::Result<()> {
        let (presentation, surface) = (self.setup.presentation, self.setup.surface);
        if presentation == 0 {
            return Ok(());
        }
        let timing = self.objects.add(Role::Timing)?;
        self.composed = true;
        self.send(|out| wp_presentation::req::feedback(out, presentation, surface, timing))
    }

    /// Whether a picture was sent since the last call whose showing the host
    /// will answer for.
    pub fn take_composed(&mut self) -> bool {
        std::mem::take(&mut self.composed)
    }

    pub(super) fn host_clock(&mut self, clock: u32) {
        if clock != MONOTONIC {
            self.setup.presentation = 0;
        }
    }
}

pub(super) fn presentation(opcode: u16, args: &mut Args<'_, '_>) -> Result<Heard, Error> {
    let wp_presentation::Event::ClockId { clk_id } = wp_presentation::Event::parse(opcode, args)?;
    Ok(Heard::Clock(clk_id))
}

pub(super) fn timing(opcode: u16, args: &mut Args<'_, '_>) -> Result<Heard, Error> {
    use wp_presentation_feedback::Event as Said;
    let joined = |high: u32, low: u32| u64::from(high) << 32 | u64::from(low);
    Ok(match Said::parse(opcode, args)? {
        Said::SyncOutput { .. } => Heard::Nothing,
        Said::Presented {
            tv_sec_hi,
            tv_sec_lo,
            tv_nsec,
            refresh,
            seq_hi,
            seq_lo,
            flags,
        } => Heard::Event(Event::Presented {
            at: Duration::new(joined(tv_sec_hi, tv_sec_lo), 0)
                .saturating_add(Duration::from_nanos(tv_nsec.into())),
            refresh,
            sequence: joined(seq_hi, seq_lo),
            flags,
        }),
        Said::Discarded => Heard::Event(Event::Discarded),
    })
}
