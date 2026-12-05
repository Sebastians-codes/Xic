//! What the host said of drags, as records hold it.

use super::{Bytes, Record, put_text, put32, text};
use crate::server::{HostDrag, MOST_TYPES};

pub(super) fn put(out: &mut Vec<u8>, said: &HostDrag<()>) {
    out.push(19);
    let tagged = |out: &mut Vec<u8>, tag: u8, words: &[u32]| {
        out.push(tag);
        words.iter().for_each(|&w| put32(out, w));
    };
    match said {
        HostDrag::Entered {
            x,
            y,
            types,
            actions,
        } => {
            let words = [x.cast_unsigned(), y.cast_unsigned(), *actions];
            tagged(out, 0, &words);
            put32(out, types.len() as u32);
            types.iter().for_each(|t| put_text(out, t));
        }
        HostDrag::Moved { x, y } => tagged(out, 1, &[x.cast_unsigned(), y.cast_unsigned()]),
        HostDrag::Allowed(actions) => tagged(out, 2, &[*actions]),
        HostDrag::Left => tagged(out, 3, &[]),
        HostDrag::Dropped => tagged(out, 4, &[]),
        HostDrag::Agreed(action) => tagged(out, 5, &[*action]),
        HostDrag::Target(None) => tagged(out, 6, &[]),
        HostDrag::Target(Some(kind)) => {
            tagged(out, 7, &[]);
            put_text(out, kind);
        }
        HostDrag::Action(action) => tagged(out, 8, &[*action]),
        HostDrag::Send { kind, into: () } => {
            tagged(out, 9, &[]);
            put_text(out, kind);
        }
        HostDrag::Cancelled => tagged(out, 10, &[]),
        HostDrag::Performed => tagged(out, 11, &[]),
        HostDrag::Finished => tagged(out, 12, &[]),
    }
}

pub(super) fn drag<'a>(body: &mut Bytes<'_>) -> Option<Record<'a>> {
    let said = match body.u8()? {
        0 => entered(body)?,
        1 => HostDrag::Moved {
            x: body.i32()?,
            y: body.i32()?,
        },
        2 => HostDrag::Allowed(body.u32()?),
        3 => HostDrag::Left,
        4 => HostDrag::Dropped,
        5 => HostDrag::Agreed(body.u32()?),
        6 => HostDrag::Target(None),
        7 => HostDrag::Target(Some(text(body)?)),
        8 => HostDrag::Action(body.u32()?),
        9 => HostDrag::Send {
            kind: text(body)?,
            into: (),
        },
        10 => HostDrag::Cancelled,
        11 => HostDrag::Performed,
        12 => HostDrag::Finished,
        _ => return None,
    };
    Some(Record::HostDrag(said))
}

fn entered(body: &mut Bytes<'_>) -> Option<HostDrag<()>> {
    let (x, y, actions) = (body.i32()?, body.i32()?, body.u32()?);
    let count = body.u32().filter(|&c| c as usize <= MOST_TYPES)?;
    let types = (0..count).map(|_| text(body)).collect::<Option<_>>()?;
    Some(HostDrag::Entered {
        x,
        y,
        types,
        actions,
    })
}
