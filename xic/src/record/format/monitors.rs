//! The records of monitors besides the backend's own.

use layout::{MonitorId, Point, Size};

use super::event::{MOST_PIXELS, event, put_event};
use super::{Bytes, Record, put_text, put32, text};
use crate::desktop::Plug;
use crate::modes::{self, Mode};
use crate::render::scale;

pub(super) fn put_event_of(out: &mut Vec<u8>, monitor: u32, of: crate::backend::Event) {
    out.push(20);
    put32(out, monitor);
    put_event(out, of);
}

pub(super) fn event_of<'a>(body: &mut Bytes<'_>) -> Option<Record<'a>> {
    Some(Record::Monitor {
        monitor: body.u32()?,
        event: event(body)?,
    })
}

pub(super) fn put_plug(out: &mut Vec<u8>, plug: &Plug) {
    out.push(21);
    put32(out, plug.number);
    for part in [
        &plug.connector,
        &plug.id.make,
        &plug.id.model,
        &plug.id.serial,
    ] {
        put_text(out, part);
    }
    let words = [plug.window.w, plug.window.h, plug.origin.x, plug.origin.y];
    words.iter().for_each(|w| put32(out, w.cast_unsigned()));
    put32(out, plug.scale);
    put32(out, plug.refresh.cast_unsigned());
}

/// A monitor a screen could be: sizes, place and scale within reason.
pub(super) fn plug<'a>(body: &mut Bytes<'_>) -> Option<Record<'a>> {
    let number = body.u32()?;
    let connector = text(body)?;
    let id = MonitorId::new(&text(body)?, &text(body)?, &text(body)?);
    let side = |v: i32| (1..=MOST_PIXELS).contains(&v).then_some(v);
    let place = |v: i32| (-MOST_PLACE..=MOST_PLACE).contains(&v).then_some(v);
    let window = Size {
        w: side(body.i32()?)?,
        h: side(body.i32()?)?,
    };
    let origin = Point {
        x: place(body.i32()?)?,
        y: place(body.i32()?)?,
    };
    Some(Record::Plug(Box::new(Plug {
        number,
        connector,
        id,
        window,
        origin,
        scale: body
            .u32()
            .filter(|s| (scale::ONE..=scale::MOST).contains(s))?,
        refresh: body.i32().filter(|&r| r > 0)?,
    })))
}

pub(super) fn put_modes(out: &mut Vec<u8>, monitor: u32, modes: &[Mode]) {
    out.push(28);
    put32(out, monitor);
    put32(out, modes.len() as u32);
    for mode in modes {
        put32(out, mode.size.w.cast_unsigned());
        put32(out, mode.size.h.cast_unsigned());
        put32(out, mode.refresh);
        put32(out, u32::from(mode.current) | u32::from(mode.usual) << 1);
    }
}

pub(super) fn modes<'a>(body: &mut Bytes<'_>) -> Option<Record<'a>> {
    let monitor = body.u32()?;
    let count = body.u32().filter(|&n| n as usize <= modes::MOST)?;
    let side = |v: i32| (1..=modes::MOST_SIDE).contains(&v).then_some(v);
    let mut all = Vec::new();
    for _ in 0..count {
        let size = Size {
            w: side(body.i32()?)?,
            h: side(body.i32()?)?,
        };
        let refresh = body.u32().filter(|r| (1..=MOST_RATE).contains(r))?;
        let marks = body.u32().filter(|&m| m <= 3)?;
        all.push(Mode {
            size,
            refresh,
            current: marks & 1 != 0,
            usual: marks & 2 != 0,
        });
    }
    Some(Record::Modes {
        monitor,
        modes: all,
    })
}

/// No display refreshes this often, in mHz.
const MOST_RATE: u32 = i32::MAX.cast_unsigned();
/// The farthest from the first monitor a recording may put one.
const MOST_PLACE: i32 = 1 << 20;
