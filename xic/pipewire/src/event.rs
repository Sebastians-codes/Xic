//! What the server says to a program with one stream: the core's messages,
//! the registry's and those of the stream's node. A descriptor stays its index among those
//! that came with the message.

use crate::Malformed;
use crate::pod::{Reader, Value};

/// "No memory", "no such id".
pub const NOTHING: u32 = u32::MAX;
/// The most buffers taken for a port, as PipeWire's own client.
pub const MOST_BUFFERS: usize = 64;
/// The most planes or pieces of metadata of a buffer.
const MOST_PARTS: usize = 16;

/// A piece of the memory the server shared as `memory`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub memory: u32,
    pub offset: u32,
    pub size: u32,
}

impl Area {
    /// `None` where the server takes one away.
    fn read(from: &mut Reader<'_>) -> Result<Option<Self>, Malformed> {
        let mut number = || from.int().map(|n| n as u32);
        let (memory, offset, size) = (number()?, number()?, number()?);
        Ok((memory != NOTHING).then_some(Area {
            memory,
            offset,
            size,
        }))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Core<'a> {
    Ping {
        id: i32,
        sequence: i32,
    },
    Error {
        id: u32,
        result: i32,
        text: &'a str,
    },
    Done {
        sequence: i32,
    },
    /// The id others know our object `id` by.
    Bound {
        id: u32,
        global: u32,
    },
    AddMemory {
        id: u32,
        kind: u32,
        descriptor: usize,
    },
    RemoveMemory {
        id: u32,
    },
    /// Our object `id` is no more, and its number free.
    Gone {
        id: u32,
    },
    /// Nothing a stream acts on.
    Other,
}

impl<'a> Core<'a> {
    pub fn parse(opcode: u8, mut from: Reader<'a>) -> Result<Self, Malformed> {
        let from = &mut from;
        Ok(match opcode {
            1 => {
                from.int()?;
                Core::Done {
                    sequence: from.int()?,
                }
            }
            2 => Core::Ping {
                id: from.int()?,
                sequence: from.int()?,
            },
            3 => {
                let id = from.int()? as u32;
                from.int()?;
                Core::Error {
                    id,
                    result: from.int()?,
                    text: from.string()?.unwrap_or(""),
                }
            }
            4 => Core::Gone {
                id: from.int()? as u32,
            },
            // With the properties, or as older servers say it.
            5 | 8 => Core::Bound {
                id: from.int()? as u32,
                global: from.int()? as u32,
            },
            6 => Core::AddMemory {
                id: from.int()? as u32,
                kind: from.id()?,
                descriptor: descriptor(from)?,
            },
            7 => Core::RemoveMemory {
                id: from.int()? as u32,
            },
            _ => Core::Other,
        })
    }
}

fn descriptor(from: &mut Reader<'_>) -> Result<usize, Malformed> {
    let index = from.descriptor()?;
    index.ok_or(Malformed("a descriptor that is none"))
}

/// One buffer the server made room for: `area` begins with the metadata,
/// then has a chunk for each plane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Buffer {
    pub area: Area,
    /// Each piece of metadata: its type and size.
    pub metas: Vec<(u32, u32)>,
    pub planes: Vec<Held>,
}

/// Where a plane is, if the server has memory for it: `at` is in the
/// buffer's own area or names memory it shared, as `kind` says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    /// See [`crate::parameter::memory`].
    pub kind: u32,
    pub at: u32,
    pub offset: u32,
    pub size: u32,
}

/// The ports a node of ours has: all go one way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ports {
    /// 0 in, 1 out.
    pub way: i32,
    pub count: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node<'a> {
    /// Our activation record, the eventfd that starts us, and the one that
    /// says we are through.
    Transport {
        start: usize,
        done: usize,
        area: Option<Area>,
    },
    /// A place the server and we both use, of the kind `id`.
    Area {
        id: u32,
        area: Option<Area>,
    },
    /// The command's number: `Suspend`, `Pause`, `Start` and others.
    Command(u32),
    PortParameter {
        id: u32,
        value: Option<Value<'a>>,
    },
    UseBuffers {
        mix: u32,
        /// We are to bring the memory.
        ours: bool,
        buffers: Vec<Buffer>,
    },
    PortArea {
        mix: u32,
        id: u32,
        area: Option<Area>,
    },
    /// A node that is to run after us; without an area, no more.
    Activation {
        node: u32,
        signal: Option<usize>,
        area: Option<Area>,
    },
    /// A viewer linked to us; without a peer, no more.
    Mix {
        mix: u32,
        peer: Option<u32>,
    },
    Other,
}

impl<'a> Node<'a> {
    /// For a node with one port, going out.
    pub fn parse(opcode: u8, from: Reader<'a>) -> Result<Self, Malformed> {
        let ports = Ports { way: 1, count: 1 };
        Self::parse_of(ports, opcode, from).map(|(_, node)| node)
    }

    /// Also the port it is about, 0 where it is about none.
    pub fn parse_of(
        ports: Ports,
        opcode: u8,
        mut from: Reader<'a>,
    ) -> Result<(u32, Self), Malformed> {
        let from = &mut from;
        let at = match opcode {
            7..=9 | 11 => port(from, ports)?,
            _ => 0,
        };
        Self::read(opcode, from).map(|node| (at, node))
    }

    fn read(opcode: u8, from: &mut Reader<'a>) -> Result<Self, Malformed> {
        Ok(match opcode {
            0 => Node::Transport {
                start: descriptor(from)?,
                done: descriptor(from)?,
                area: Area::read(from)?,
            },
            2 => Node::Area {
                id: from.id()?,
                area: Area::read(from)?,
            },
            4 => {
                let command = from.value()?.object()?;
                Node::Command(command.id)
            }
            7 => {
                let id = from.id()?;
                from.int()?;
                let value = from.value()?;
                let value = value.object().is_ok().then_some(value);
                Node::PortParameter { id, value }
            }
            8 => {
                let mix = mix(from)?;
                let ours = from.int()? & 1 != 0;
                let buffers = buffers(from)?;
                Node::UseBuffers { mix, ours, buffers }
            }
            9 => Node::PortArea {
                mix: mix(from)?,
                id: from.id()?,
                area: Area::read(from)?,
            },
            10 => Node::Activation {
                node: from.int()? as u32,
                signal: from.descriptor()?,
                area: Area::read(from)?,
            },
            11 => Node::Mix {
                mix: mix(from)?,
                peer: Some(from.int()? as u32).filter(|&peer| peer != NOTHING),
            },
            _ => Node::Other,
        })
    }
}

/// The direction and number of a port of ours; any other is wrong.
fn port(from: &mut Reader<'_>, ports: Ports) -> Result<u32, Malformed> {
    let (way, id) = (from.int()?, from.int()?);
    match way == ports.way && (0..ports.count).contains(&id) {
        true => Ok(id as u32),
        false => Err(Malformed("a port we do not have")),
    }
}

fn mix(from: &mut Reader<'_>) -> Result<u32, Malformed> {
    Ok(from.int()? as u32)
}

fn buffers(from: &mut Reader<'_>) -> Result<Vec<Buffer>, Malformed> {
    let count = from.count()?;
    if count > MOST_BUFFERS {
        return Err(Malformed("too many buffers"));
    }
    (0..count).map(|_| buffer(from)).collect()
}

fn buffer(from: &mut Reader<'_>) -> Result<Buffer, Malformed> {
    let area = Area::read(from)?.ok_or(Malformed("a buffer without memory"))?;
    let parts = |from: &mut Reader<'_>| match from.count()? {
        count if count <= MOST_PARTS => Ok(count),
        _ => Err(Malformed("a buffer of too many parts")),
    };
    let metas = (0..parts(from)?)
        .map(|_| Ok((from.id()?, from.int()? as u32)))
        .collect::<Result<_, _>>()?;
    let planes = (0..parts(from)?)
        .map(|_| {
            let kind = from.id()?;
            let at = from.int()? as u32;
            // Its flags.
            from.int()?;
            Ok(Held {
                kind,
                at,
                offset: from.int()? as u32,
                size: from.int()? as u32,
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(Buffer {
        area,
        metas,
        planes,
    })
}

#[cfg(test)]
mod tests;
