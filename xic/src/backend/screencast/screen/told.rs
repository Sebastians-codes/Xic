//! What xic says to a capturing client, taken in.

use std::io;
use std::time::Duration;

use wire::codec::{Args, Error};
use wire::proto::{
    Iface, ext_image_copy_capture_frame_v1 as frames,
    ext_image_copy_capture_session_v1 as sessions, wl_callback, wl_display, wl_output, wl_registry,
    xic_pick_v1, xic_picker_v1, zxdg_output_v1,
};

use super::{Heard, Monitor, Picked, Shape, WANTED, broken};
use crate::surface::dmabuf::XRGB;

fn malformed(_: Error) -> io::Error {
    broken("malformed event")
}

pub(super) enum Told {
    Nothing,
    Deleted(u32),
    Synced,
    News(Heard),
}

/// What a message may be for, and what it changes.
pub(super) struct Objects<'a> {
    pub registry: u32,
    pub synced: u32,
    pub pick: u32,
    pub session: u32,
    pub frame: u32,
    pub monitors: &'a mut Vec<Monitor>,
    pub shape: &'a mut Shape,
    pub offered: &'a mut [Option<(u32, u32)>; WANTED.len()],
    pub outputs: &'a mut Vec<(u32, u32)>,
    pub shown: &'a mut Duration,
}

impl Objects<'_> {
    pub(super) fn told(self, id: u32, opcode: u16, args: &mut Args<'_, '_>) -> io::Result<Told> {
        // An object that is gone has no number, and none is told of 0.
        if id == 1 {
            return display(opcode, args);
        } else if id == self.registry {
            self.global(wl_registry::Event::parse(opcode, args).map_err(malformed)?);
        } else if id == self.synced {
            wl_callback::Event::parse(opcode, args).map_err(malformed)?;
            return Ok(Told::Synced);
        } else if id == self.session {
            return self.constraint(sessions::Event::parse(opcode, args).map_err(malformed)?);
        } else if id == self.frame {
            return Ok(self.frame(frames::Event::parse(opcode, args).map_err(malformed)?));
        } else if id == self.pick {
            let event = xic_pick_v1::Event::parse(opcode, args).map_err(malformed)?;
            return Ok(Told::News(picked(event)));
        } else if let Some(m) = self.monitors.iter_mut().find(|m| m.output == id) {
            match wl_output::Event::parse(opcode, args).map_err(malformed)? {
                wl_output::Event::Mode {
                    flags,
                    width,
                    height,
                    refresh,
                } if flags & wl_output::mode::CURRENT != 0 => {
                    (m.pixels, m.refresh) = ((width, height), refresh);
                }
                wl_output::Event::Name { name } => m.name = name.to_owned(),
                _ => {}
            }
        } else if let Some(m) = self.monitors.iter_mut().find(|m| m.logical == id) {
            match zxdg_output_v1::Event::parse(opcode, args).map_err(malformed)? {
                zxdg_output_v1::Event::LogicalPosition { x, y } => m.position = (x, y),
                zxdg_output_v1::Event::LogicalSize { width, height } => m.size = (width, height),
                _ => {}
            }
        }
        // What is left is said to globals and buffers, or late to a frame.
        Ok(Told::Nothing)
    }

    fn global(self, event: wl_registry::Event<'_>) {
        let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        else {
            return;
        };
        if interface == Iface::WlOutput.name() {
            self.outputs.push((name, version));
        } else if let Some(at) = WANTED.iter().position(|w| w.0.name() == interface) {
            self.offered[at].get_or_insert((name, version));
        }
    }

    fn constraint(self, event: sessions::Event<'_>) -> io::Result<Told> {
        match event {
            sessions::Event::BufferSize { width, height } => {
                // The first of each telling.
                let size = (i32::try_from(width), i32::try_from(height));
                let (Ok(w), Ok(h)) = size else {
                    return Err(broken("pictures of no size"));
                };
                *self.shape = Shape {
                    size: (w, h),
                    ..Shape::default()
                };
            }
            sessions::Event::DmabufDevice { device } => {
                let device = device.try_into().map(u64::from_ne_bytes);
                self.shape.device = device.ok();
            }
            sessions::Event::DmabufFormat { format, modifiers } if format == XRGB => {
                let (each, _) = modifiers.as_chunks();
                self.shape.modifiers = each.iter().map(|&m| u64::from_ne_bytes(m)).collect();
            }
            sessions::Event::Done => return Ok(Told::News(Heard::Shape(self.shape.clone()))),
            sessions::Event::Stopped => return Ok(Told::News(Heard::Stopped)),
            _ => {}
        }
        Ok(Told::Nothing)
    }

    fn frame(self, event: frames::Event) -> Told {
        match event {
            frames::Event::PresentationTime {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
            } => {
                let seconds = u64::from(tv_sec_hi) << 32 | u64::from(tv_sec_lo);
                let nanoseconds = Duration::from_nanos(tv_nsec.into());
                *self.shown = Duration::from_secs(seconds).saturating_add(nanoseconds);
                Told::Nothing
            }
            frames::Event::Ready => Told::News(Heard::Ready(*self.shown)),
            frames::Event::Failed { .. } => Told::News(Heard::Failed),
            _ => Told::Nothing,
        }
    }
}

fn picked(event: xic_pick_v1::Event<'_>) -> Heard {
    match event {
        xic_pick_v1::Event::Cancelled => Heard::Cancelled,
        xic_pick_v1::Event::Picked {
            kind,
            name,
            x,
            y,
            width,
            height,
            refresh,
        } => Heard::Picked(Picked {
            window: kind == xic_picker_v1::kind::WINDOW,
            name: name.to_owned(),
            position: (x, y),
            size: (width, height),
            refresh: i32::try_from(refresh).unwrap_or(0),
        }),
    }
}

fn display(opcode: u16, args: &mut Args<'_, '_>) -> io::Result<Told> {
    match wl_display::Event::parse(opcode, args).map_err(malformed)? {
        wl_display::Event::Error { message, .. } => Err(broken(message)),
        wl_display::Event::DeleteId { id } => Ok(Told::Deleted(id)),
    }
}
