//! Scrolling, from the backend to the surface under the pointer: how far, and
//! what by. Toolkits let a page run on by itself when fingers leave the pad,
//! which they know by its source and its stop.

use wire::codec::Fixed;
use wire::proto::wl_pointer::{self, axis, axis_source};

use super::{Cx, Fault, Server};

/// The version of `wl_pointer` that first names sources and stops, and the
/// one that first counts a wheel's turns in 120ths.
const SOURCES: u32 = 5;
const COUNTS: u32 = 8;

const AXES: [u32; 2] = [axis::VERTICAL_SCROLL, axis::HORIZONTAL_SCROLL];

impl Cx<'_> {
    /// Says what by, in the frame of the scrolling itself.
    fn send_source(&mut self, object: u32, source: u32) -> Result<(), Fault> {
        match self.objects.get(object) {
            Some(o) if o.version >= SOURCES => self.send(object, |out| {
                wl_pointer::ev::axis_source(out, object, source)
            }),
            _ => Ok(()),
        }
    }
}

impl Server {
    /// `v120` is how far a wheel turned, 0 for what is none.
    pub(super) fn axis(&mut self, horizontal: bool, value: i32, v120: i32, finger: bool) {
        let Some(under) = self.shared.seat.pointer else {
            return;
        };
        let time = self.shared.stamp();
        let axis = AXES[usize::from(horizontal)];
        self.shared.seat.scrolled[usize::from(horizontal)] |= finger;
        let source = match v120 {
            _ if finger => Some(axis_source::FINGER),
            0 => None,
            _ => Some(axis_source::WHEEL),
        };
        self.on_client(under.hit.client, |cx| {
            cx.each_pointer(|cx, object| {
                if let Some(source) = source {
                    cx.send_source(object, source)?;
                }
                let counts = cx.objects.get(object).is_some_and(|o| o.version >= COUNTS);
                if v120 != 0 && counts {
                    cx.send(object, |out| {
                        wl_pointer::ev::axis_value120(out, object, axis, v120)
                    })?;
                }
                cx.send(object, |out| {
                    wl_pointer::ev::axis(out, object, time, axis, Fixed(value))
                })
            })
        });
    }

    /// The fingers no longer scroll. Both ways stop in one frame: Chromium
    /// takes a second stop for the end of the run the first one began.
    pub(super) fn axis_stop(&mut self) {
        let scrolled = std::mem::take(&mut self.shared.seat.scrolled);
        let under = self.shared.seat.pointer.filter(|_| scrolled != [false; 2]);
        let Some(under) = under else {
            return;
        };
        let time = self.shared.stamp();
        self.on_client(under.hit.client, |cx| {
            cx.each_pointer(|cx, object| {
                if cx.objects.get(object).is_none_or(|o| o.version < SOURCES) {
                    return Ok(());
                }
                cx.send_source(object, axis_source::FINGER)?;
                for (axis, _) in AXES.into_iter().zip(scrolled).filter(|a| a.1) {
                    cx.send(object, |out| {
                        wl_pointer::ev::axis_stop(out, object, time, axis)
                    })?;
                }
                Ok(())
            })
        });
    }
}
