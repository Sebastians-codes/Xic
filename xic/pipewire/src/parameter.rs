//! The parameters of a video port: the formats offered, the one agreed on,
//! and what its buffers are to be like. Pictures are 32 bits a pixel, blue
//! first, without alpha: as a monitor shows them.

use crate::Malformed;
use crate::pod::{Value, Writer, choice};

const FORMAT: u32 = 0x40003;
const BUFFERS: u32 = 0x40004;
const META: u32 = 0x40005;
const IO: u32 = 0x40006;

/// Which parameter an object is.
pub mod id {
    pub const OFFERED: u32 = 3;
    pub const FORMAT: u32 = 4;
    pub const BUFFERS: u32 = 5;
    pub const META: u32 = 6;
    pub const IO: u32 = 7;
}

const MEDIA_TYPE: u32 = 1;
const MEDIA_SUBTYPE: u32 = 2;
const VIDEO_FORMAT: u32 = 0x20001;
const VIDEO_MODIFIER: u32 = 0x20002;
const VIDEO_SIZE: u32 = 0x20003;
const VIDEO_RATE: u32 = 0x20004;
const VIDEO_MOST_RATE: u32 = 0x20005;

const VIDEO: u32 = 2;
const RAW: u32 = 1;
const BGRX: u32 = 8;

const MANDATORY: u32 = 1 << 3;
/// The choice of modifiers is ours to make, among those both know.
const OPEN: u32 = 1 << 4;

/// What the memory of a plane is; a buffer's parameter has a bit for each.
pub mod memory {
    /// In the buffer's own area.
    pub const HERE: u32 = 1;
    pub const FILE: u32 = 2;
    pub const DMABUF: u32 = 3;
    /// In memory the server shared.
    pub const NAMED: u32 = 4;
}

/// The metadata with a picture's time and number, and its size.
pub const HEADER: (u32, u32) = (1, 32);
/// The areas a viewer hands pictures back in, by the number they go by.
pub const EXCHANGE: u32 = 1;
pub const ASYNC_EXCHANGE: u32 = 10;
/// The driver's record, from its clock on: whose turns we follow.
pub const POSITION: u32 = 7;

/// What is shared: a picture's size and how many a second there can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rate: u32,
}

/// The modifiers an offer is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layouts<'a> {
    /// Shared memory, row after row.
    Plain,
    /// A dmabuf in any of these.
    Any(&'a [u64]),
    /// A dmabuf in the one we settled on.
    One(u64),
}

/// The format agreed on with a viewer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agreed {
    pub width: u32,
    pub height: u32,
    /// The most pictures a second the viewer wants; `None` when it does not
    /// say.
    pub rate: Option<(u32, u32)>,
    pub memory: Memory,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Memory {
    Plain,
    /// These both know: we are to choose one and offer it.
    Open(Vec<u64>),
    Dmabuf(u64),
}

/// An offer of `picture`, laid out as `layouts` says.
pub fn offer(w: &mut Writer, picture: Picture, layouts: Layouts<'_>) {
    w.object(FORMAT, id::OFFERED, |w| {
        for (key, value) in [
            (MEDIA_TYPE, VIDEO),
            (MEDIA_SUBTYPE, RAW),
            (VIDEO_FORMAT, BGRX),
        ] {
            w.property(key, 0);
            w.id(value);
        }
        match layouts {
            Layouts::Plain => {}
            Layouts::Any(modifiers) => {
                w.property(VIDEO_MODIFIER, MANDATORY | OPEN);
                let first = modifiers.first().copied();
                let all = first.into_iter().chain(modifiers.iter().copied());
                let all: Vec<i64> = all.map(|m| m as i64).collect();
                w.choice_long(choice::ENUM, &all);
            }
            Layouts::One(modifier) => {
                w.property(VIDEO_MODIFIER, MANDATORY);
                w.long(modifier as i64);
            }
        }
        w.property(VIDEO_SIZE, 0);
        w.rectangle(picture.width, picture.height);
        // No fixed rate: a picture is sent when there is a new one.
        w.property(VIDEO_RATE, 0);
        w.fraction(0, 1);
        let most = (picture.rate.max(1), 1);
        w.property(VIDEO_MOST_RATE, 0);
        w.choice_fraction(choice::RANGE, &[most, (1, 1), most]);
    });
}

/// Reads the format a viewer agreed to.
pub fn agreed(value: Value<'_>) -> Result<Agreed, Malformed> {
    let object = value.object()?;
    let need = |key| {
        let found = object.property(key)?;
        found.ok_or(Malformed("a format that lacks something"))
    };
    if object.of != FORMAT || need(VIDEO_FORMAT)?.1.number()? != BGRX {
        return Err(Malformed("a format we did not offer"));
    }
    let (width, height) = need(VIDEO_SIZE)?.1.pair()?;
    let rate = object.property(VIDEO_MOST_RATE)?;
    let rate = rate.map(|(_, value)| value.pair()).transpose()?;
    let memory = match object.property(VIDEO_MODIFIER)? {
        None => Memory::Plain,
        Some((flags, value)) if flags & OPEN != 0 => {
            let mut known = value.longs()?;
            // Of a choice the first is the default, and there again.
            if known.len() > 1 {
                known.remove(0);
            }
            Memory::Open(known.into_iter().map(|m| m as u64).collect())
        }
        Some((_, value)) => Memory::Dmabuf(value.long()? as u64),
    };
    Ok(Agreed {
        width,
        height,
        rate: rate.filter(|&(over, under)| over > 0 && under > 0),
        memory,
    })
}

/// How many buffers a viewer is offered: `usual`, at least `least`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Count {
    pub usual: i32,
    pub least: i32,
    pub most: i32,
}

/// What the buffers of a stream are like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buffers {
    pub count: Count,
    pub planes: i32,
    /// For shared memory its size and stride; none for dmabufs.
    pub plain: Option<(i32, i32)>,
}

/// What the buffers are: how many, of how many planes, in what memory.
pub fn buffers(w: &mut Writer, like: Buffers) {
    let Buffers {
        count,
        planes,
        plain,
    } = like;
    let kind = match plain {
        Some(_) => memory::FILE,
        None => memory::DMABUF,
    };
    w.object(BUFFERS, id::BUFFERS, |w| {
        w.property(1, 0);
        w.choice_int(choice::RANGE, &[count.usual, count.least, count.most]);
        w.property(2, 0);
        w.int(planes);
        if let Some((size, stride)) = plain {
            w.property(3, 0);
            w.int(size);
            w.property(4, 0);
            w.int(stride);
        }
        w.property(6, 0);
        w.choice_int(choice::FLAGS, &[1 << kind]);
    });
}

/// Asks for room for metadata of this type and size with each buffer.
pub fn meta(w: &mut Writer, meta: (u32, u32)) {
    pair(w, META, id::META, meta);
}

/// An area for handing pictures over, of the kind `area` and its size.
pub fn exchange(w: &mut Writer, area: (u32, u32)) {
    pair(w, IO, id::IO, area);
}

fn pair(w: &mut Writer, of: u32, parameter: u32, (kind, size): (u32, u32)) {
    w.object(of, parameter, |w| {
        w.property(1, 0);
        w.id(kind);
        w.property(2, 0);
        w.int(size as i32);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pod::Reader;

    const SCREEN: Picture = Picture {
        width: 2560,
        height: 1600,
        rate: 60,
    };

    fn read_back(layouts: Layouts<'_>) -> Agreed {
        let mut writer = Writer::default();
        offer(&mut writer, SCREEN, layouts);
        agreed(Reader::new(writer.bytes()).value().unwrap()).unwrap()
    }

    #[test]
    fn an_offer_taken_as_it_is_says_what_was_offered() {
        let plain = read_back(Layouts::Plain);
        assert_eq!((plain.width, plain.height), (2560, 1600));
        assert_eq!(plain.rate, Some((60, 1)));
        assert_eq!(plain.memory, Memory::Plain);
        // Beyond what a signed number holds: NVIDIA's are, and "none" is.
        let tiled = [0x0300_0000_0060_6014, u64::MAX];
        let open = read_back(Layouts::Any(&tiled));
        assert_eq!(open.memory, Memory::Open(tiled.to_vec()));
        let one = read_back(Layouts::One(tiled[0]));
        assert_eq!(one.memory, Memory::Dmabuf(tiled[0]));
    }

    #[test]
    fn rejects_a_format_that_was_not_offered() {
        let mut writer = Writer::default();
        writer.object(FORMAT, id::FORMAT, |w| {
            w.property(VIDEO_FORMAT, 0);
            w.id(12);
        });
        let value = Reader::new(writer.bytes()).value().unwrap();
        assert!(agreed(value).is_err());
        let mut writer = Writer::default();
        meta(&mut writer, HEADER);
        let value = Reader::new(writer.bytes()).value().unwrap();
        assert!(agreed(value).is_err());
    }

    #[test]
    fn buffers_are_of_one_memory_and_a_least_number() {
        let count = Count {
            usual: 4,
            least: 3,
            most: 8,
        };
        let read = |plain, planes| {
            let mut writer = Writer::default();
            let like = Buffers {
                count,
                planes,
                plain,
            };
            buffers(&mut writer, like);
            let bytes = writer.into_bytes();
            let object = Reader::new(&bytes).value().unwrap().object().unwrap();
            let number = |key| {
                let found = object.property(key).unwrap();
                found.map(|(_, value)| value.number().unwrap())
            };
            [1, 2, 3, 4, 6].map(number)
        };
        assert_eq!(read(None, 2), [Some(4), Some(2), None, None, Some(8)]);
        let plain = read(Some((4096, 64)), 1);
        assert_eq!(plain, [Some(4), Some(1), Some(4096), Some(64), Some(4)]);
    }
}
