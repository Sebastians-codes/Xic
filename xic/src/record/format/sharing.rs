//! The records of what a GPU client needs: the offer, and the system's
//! answers.

use super::{Bytes, Record, put32, put64};
use crate::server::Answer;
use crate::surface::dmabuf::{MOST_PLANES, Offered};

/// As many formats as a tranche can name.
const MOST_FORMATS: usize = u16::MAX as usize;

pub(super) fn put_offer(out: &mut Vec<u8>, device: u64, formats: &[Offered]) {
    out.push(15);
    put64(out, device);
    put32(out, formats.len() as u32);
    for format in formats {
        put32(out, format.fourcc);
        put64(out, format.modifier);
        put32(out, format.planes | u32::from(format.drawable) << 31);
    }
}

pub(super) fn offer<'a>(body: &mut Bytes<'_>) -> Option<Record<'a>> {
    let device = body.u64()?;
    let count = body.u32()? as usize;
    if count > MOST_FORMATS {
        return None;
    }
    let format = |_| {
        let (fourcc, modifier, planes) = (body.u32()?, body.u64()?, body.u32()?);
        let drawable = planes >> 31 != 0;
        Some(Offered {
            fourcc,
            modifier,
            planes: Some(planes & !(1 << 31)).filter(|&p| p as usize <= MOST_PLANES)?,
            drawable,
        })
    };
    let formats = (0..count).map(format).collect::<Option<_>>()?;
    Some(Record::Offer { device, formats })
}

pub(super) fn put_answer(out: &mut Vec<u8>, answer: Answer) {
    out.push(17);
    match answer {
        Answer::Length(None) => out.push(0),
        Answer::Length(Some(length)) => {
            out.push(1);
            put64(out, length);
        }
        Answer::Busy(false) => out.push(2),
        Answer::Busy(true) => out.push(3),
        Answer::Descends(false) => out.push(4),
        Answer::Descends(true) => out.push(5),
    }
}

pub(super) fn answer(body: &mut Bytes<'_>) -> Option<Answer> {
    Some(match body.u8()? {
        0 => Answer::Length(None),
        1 => Answer::Length(Some(body.u64()?)),
        2 => Answer::Busy(false),
        3 => Answer::Busy(true),
        4 => Answer::Descends(false),
        5 => Answer::Descends(true),
        _ => return None,
    })
}
