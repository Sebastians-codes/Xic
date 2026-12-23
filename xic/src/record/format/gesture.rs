//! A touchpad gesture, as records hold it.

use super::{Bytes, put32};
use crate::input::touchpad::Gesture;

pub(super) fn put_gesture(out: &mut Vec<u8>, gesture: Gesture) {
    let mut tagged = |kind: u8, whole: u32, numbers: &[f64]| {
        out.push(kind);
        put32(out, whole);
        for number in numbers {
            let bits = number.to_bits();
            put32(out, (bits >> 32) as u32);
            put32(out, bits as u32);
        }
    };
    match gesture {
        Gesture::SwipeBegin {
            fingers,
            toward: [x, y],
        } => tagged(0, fingers, &[x, y]),
        Gesture::SwipeUpdate([x, y]) => tagged(1, 0, &[x, y]),
        Gesture::SwipeEnd {
            velocity: [x, y],
            cancelled,
        } => tagged(2, cancelled.into(), &[x, y]),
        Gesture::PinchBegin => tagged(3, 0, &[]),
        Gesture::PinchUpdate {
            delta: [x, y],
            scale,
            rotation,
        } => tagged(4, 0, &[x, y, scale, rotation]),
        Gesture::PinchEnd { cancelled } => tagged(5, cancelled.into(), &[]),
    }
}

/// A number no pad or finger goes beyond.
const MOST: f64 = 1e6;

fn number(body: &mut Bytes<'_>) -> Option<f64> {
    let bits = u64::from(body.u32()?) << 32 | u64::from(body.u32()?);
    Some(f64::from_bits(bits)).filter(|n| n.abs() <= MOST)
}

fn pair(body: &mut Bytes<'_>) -> Option<[f64; 2]> {
    Some([number(body)?, number(body)?])
}

pub(super) fn gesture(body: &mut Bytes<'_>) -> Option<Gesture> {
    let (kind, whole) = (body.u8()?, body.u32()?);
    let cancelled = whole != 0;
    Some(match kind {
        0 => Gesture::SwipeBegin {
            fingers: whole,
            toward: pair(body)?,
        },
        1 => Gesture::SwipeUpdate(pair(body)?),
        2 => Gesture::SwipeEnd {
            velocity: pair(body)?,
            cancelled,
        },
        3 => Gesture::PinchBegin,
        4 => Gesture::PinchUpdate {
            delta: pair(body)?,
            scale: number(body)?,
            rotation: number(body)?,
        },
        5 => Gesture::PinchEnd { cancelled },
        _ => return None,
    })
}
