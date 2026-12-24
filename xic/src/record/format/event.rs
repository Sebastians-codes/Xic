//! The events a backend reports, as records hold them.

use layout::Size;

use super::gesture::{gesture, put_gesture};
use super::{Bytes, put_time, put32};
use crate::backend::Event;
use crate::server::Motion;

/// The widest or highest monitor a recording may claim.
pub(super) const MOST_PIXELS: i32 = 1 << 16;

pub(super) fn put_event(out: &mut Vec<u8>, event: Event) {
    let mut tagged = |tag: u8, words: &[u32]| {
        out.push(tag);
        words.iter().for_each(|&w| put32(out, w));
    };
    match event {
        Event::Resized(s) => tagged(0, &[s.w.cast_unsigned(), s.h.cast_unsigned()]),
        Event::Modifiers(mask) => tagged(1, &[mask]),
        Event::FocusLost => tagged(2, &[]),
        Event::Key { code, pressed } => tagged(3, &[code, pressed.into()]),
        Event::Wheel { down } => tagged(4, &[down.into()]),
        Event::Frame => tagged(5, &[]),
        Event::Flipped { at } => {
            tagged(23, &[]);
            put_time(out, at);
        }
        Event::Gesture(g) => {
            tagged(22, &[]);
            put_gesture(out, g);
        }
        Event::Closed => tagged(6, &[]),
        Event::Pointer { x, y } => tagged(7, &[x.cast_unsigned(), y.cast_unsigned()]),
        Event::PointerLeft => tagged(8, &[]),
        Event::RepeatInfo { rate, delay } => {
            tagged(9, &[rate]);
            put_time(out, delay);
        }
        Event::ModifierState {
            depressed,
            latched,
            locked,
            group,
        } => tagged(10, &[depressed, latched, locked, group]),
        Event::Button { code, pressed } => tagged(11, &[code, pressed.into()]),
        // Fingers have no wheel to turn.
        Event::Axis {
            horizontal,
            value,
            finger: true,
            ..
        } => tagged(24, &[horizontal.into(), value.cast_unsigned()]),
        Event::AxisStop => tagged(25, &[]),
        Event::At(at) => {
            tagged(26, &[]);
            put_time(out, at);
        }
        // A scroll of neither is held as before wheels were told apart.
        Event::Axis {
            horizontal,
            value,
            v120: 0,
            ..
        } => tagged(12, &[horizontal.into(), value.cast_unsigned()]),
        Event::Axis {
            horizontal,
            value,
            v120,
            ..
        } => tagged(
            20,
            &[
                horizontal.into(),
                value.cast_unsigned(),
                v120.cast_unsigned(),
            ],
        ),
        Event::Composed { picture } => tagged(13, &[picture]),
        Event::Presented {
            picture,
            at,
            refresh,
            sequence,
            flags,
        } => {
            let (high, low) = ((sequence >> 32) as u32, sequence as u32);
            tagged(14, &[picture, refresh, flags, high, low]);
            put_time(out, at);
        }
        Event::Discarded { picture } => tagged(15, &[picture]),
        Event::Covered => tagged(17, &[]),
        Event::Darkened => tagged(21, &[]),
        Event::Dark => tagged(27, &[]),
        Event::Reading => tagged(18, &[]),
        Event::Drawn => tagged(19, &[]),
        Event::Relative(m) => {
            let [x, y] = m.by.map(i32::cast_unsigned);
            let [rx, ry] = m.raw.map(i32::cast_unsigned);
            let (high, low) = ((m.time >> 32) as u32, m.time as u32);
            tagged(16, &[high, low, x, y, rx, ry]);
        }
    }
}

pub(super) fn event(body: &mut Bytes<'_>) -> Option<Event> {
    let side = |v: i32| (1..=MOST_PIXELS).contains(&v).then_some(v);
    Some(match body.u8()? {
        0 => Event::Resized(Size {
            w: side(body.i32()?)?,
            h: side(body.i32()?)?,
        }),
        1 => Event::Modifiers(body.u32()?),
        2 => Event::FocusLost,
        3 => Event::Key {
            code: body.u32()?,
            pressed: body.flag()?,
        },
        4 => Event::Wheel { down: body.flag()? },
        5 => Event::Frame,
        23 => Event::Flipped { at: body.time()? },
        6 => Event::Closed,
        7 => Event::Pointer {
            x: body.i32()?,
            y: body.i32()?,
        },
        8 => Event::PointerLeft,
        9 => Event::RepeatInfo {
            rate: body.u32()?,
            delay: body.time()?,
        },
        10 => Event::ModifierState {
            depressed: body.u32()?,
            latched: body.u32()?,
            locked: body.u32()?,
            group: body.u32()?,
        },
        11 => Event::Button {
            code: body.u32()?,
            pressed: body.flag()?,
        },
        tag @ (12 | 20 | 24) => Event::Axis {
            horizontal: body.flag()?,
            value: body.i32()?,
            v120: if tag == 20 { body.i32()? } else { 0 },
            finger: tag == 24,
        },
        25 => Event::AxisStop,
        26 => Event::At(body.time()?),
        13 => Event::Composed {
            picture: body.u32()?,
        },
        14 => presented(body)?,
        15 => Event::Discarded {
            picture: body.u32()?,
        },
        17 => Event::Covered,
        21 => Event::Darkened,
        27 => Event::Dark,
        22 => Event::Gesture(gesture(body)?),
        18 => Event::Reading,
        19 => Event::Drawn,
        16 => Event::Relative(Motion {
            time: u64::from(body.u32()?) << 32 | u64::from(body.u32()?),
            by: [body.i32()?, body.i32()?],
            raw: [body.i32()?, body.i32()?],
        }),
        _ => return None,
    })
}

fn presented(body: &mut Bytes<'_>) -> Option<Event> {
    let (picture, refresh, flags) = (body.u32()?, body.u32()?, body.u32()?);
    let sequence = u64::from(body.u32()?) << 32 | u64::from(body.u32()?);
    Some(Event::Presented {
        picture,
        at: body.time()?,
        refresh,
        sequence,
        flags,
    })
}
