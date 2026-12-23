//! One video stream from its first message to its end: says who we are,
//! offers formats, settles on one with a viewer and hands over buffers.
//! Pure: the server's messages in, ours and what is to be done out. Mapping
//! memory, making buffers and the pictures' own timing are the caller's.

use crate::Malformed;
use crate::event::{self, Area, Buffer};
use crate::message::{Message, Speaker};
use crate::parameter::{self, Agreed, Buffers, Layouts, Memory, Picture, id};
use crate::pod::Writer;
use crate::pool;
use crate::request::{self, Plane, access, object};

/// What the caller is to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Viewers find the stream as this node.
    Named(u32),
    AddMemory {
        id: u32,
        kind: u32,
        descriptor: usize,
    },
    RemoveMemory {
        id: u32,
    },
    /// Our own record and the signal that ours is to run.
    Transport {
        start: usize,
        done: usize,
        area: Area,
    },
    /// The record of the node whose turns we follow, from its clock on; it
    /// may be our own.
    Driver(Option<Area>),
    /// A node that runs after ours, or no more does.
    Follower {
        node: u32,
        signal: usize,
        area: Area,
    },
    FollowerGone {
        node: u32,
    },
    /// Choose one of these layouts and call [`Stream::settle`].
    Choose(Vec<u64>),
    /// The format is agreed on; the buffers follow once
    /// [`Stream::describe`] said what they are like.
    Agreed(Agreed),
    /// No format any more: the buffers go.
    Unset,
    /// Make these buffers and call [`Stream::hand_over`]; none when the
    /// viewer gives them back.
    Buffers {
        mix: u32,
        buffers: Vec<Buffer>,
    },
    /// Where a viewer takes pictures and gives them back, or no more does.
    /// `double` has two places, used in turn.
    Exchange {
        mix: u32,
        double: bool,
        area: Option<Area>,
    },
    /// Whether pictures are wanted.
    Run(bool),
    /// The server ends it, saying why.
    Failed(String),
}

/// How a stream introduces itself.
#[derive(Clone, Copy, Debug)]
pub struct Names<'a> {
    pub application: &'a str,
    pub stream: &'a str,
}

/// What can be news: see `Stream::news`.
const OFFERS: usize = 0;
const FORMAT: usize = 1;
const BUFFERS: usize = 2;

const START: u32 = 2;
const PAUSE: u32 = 1;
const SUSPEND: u32 = 0;

#[derive(Debug)]
pub struct Stream {
    speaker: Speaker,
    picture: Picture,
    layouts: Vec<u64>,
    /// Chosen among those a viewer knows.
    settled: Option<u64>,
    /// The agreed format as the viewer said it, which it can read back.
    format: Option<Vec<u8>>,
    /// What our buffers are like, once known.
    buffers: Option<Buffers>,
    /// Of the offers, the format and the buffers, a bit turned over each
    /// time they change: the server negotiates anew what is news.
    news: [i32; 3],
}

impl Stream {
    /// Offers `picture` in `layouts`, best first, and in shared memory.
    /// Appends the first messages to `out`.
    pub fn new(names: Names<'_>, picture: Picture, layouts: Vec<u64>, out: &mut Vec<u8>) -> Self {
        let mut stream = Stream {
            speaker: Speaker::default(),
            picture,
            layouts,
            settled: None,
            format: None,
            buffers: None,
            news: [0; 3],
        };
        let node = [
            ("node.name", names.stream),
            ("media.class", "Video/Source"),
            ("media.type", "Video"),
            ("node.driver", "true"),
            ("node.want-driver", "true"),
        ];
        let speaker = &mut stream.speaker;
        speaker.say(out, request::HELLO, 0, request::hello);
        speaker.say(out, request::PROPERTIES, 0, |w| {
            request::client_properties(w, &[("application.name", names.application)]);
        });
        speaker.say(out, request::CREATE, 0, |w| request::create_node(w, &node));
        speaker.say(out, request::UPDATE, 0, |w| request::update_node(w, &node));
        stream.update_port(out);
        stream
            .speaker
            .say(out, request::ACTIVE, 0, |w| request::active(w, true));
        stream
    }

    /// Takes in a message; what is to be done is added to `effects`.
    pub fn hear(
        &mut self,
        mut message: Message<'_>,
        out: &mut Vec<u8>,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Malformed> {
        if let Some(generation) = message.generation.take() {
            self.speaker.heard(generation);
        }
        let (opcode, arguments) = (message.opcode, message.arguments);
        match message.object {
            object::CORE => self.core(event::Core::parse(opcode, arguments)?, out, effects),
            object::NODE => self.node(event::Node::parse(opcode, arguments)?, out, effects)?,
            // What the server knows of us as a client.
            _ => {}
        }
        Ok(())
    }

    fn core(&mut self, event: event::Core<'_>, out: &mut Vec<u8>, effects: &mut Vec<Effect>) {
        effects.push(match event {
            event::Core::Ping { id, sequence } => {
                let pong = |w: &mut Writer| request::pong(w, id, sequence);
                return self.speaker.say(out, request::PONG, 0, pong);
            }
            event::Core::Error { id, result, text } => {
                Effect::Failed(format!("object {id}: {text} ({result})"))
            }
            event::Core::Bound {
                id: object::NODE,
                global,
            } => Effect::Named(global),
            event::Core::AddMemory {
                id,
                kind,
                descriptor,
            } => Effect::AddMemory {
                id,
                kind,
                descriptor,
            },
            event::Core::RemoveMemory { id } => Effect::RemoveMemory { id },
            event::Core::Bound { .. } | event::Core::Done { .. } | event::Core::Other => return,
        });
    }

    fn node(
        &mut self,
        event: event::Node<'_>,
        out: &mut Vec<u8>,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Malformed> {
        effects.push(match event {
            event::Node::Transport { start, done, area } => Effect::Transport {
                start,
                done,
                area: area.ok_or(Malformed("a node without its record"))?,
            },
            event::Node::Area {
                id: parameter::POSITION,
                area,
            } => Effect::Driver(area),
            event::Node::Command(START) => Effect::Run(true),
            event::Node::Command(PAUSE | SUSPEND) => Effect::Run(false),
            event::Node::PortParameter {
                id: id::FORMAT,
                value,
            } => return self.format(value, out, effects),
            event::Node::UseBuffers { mix, ours, buffers } => {
                if !ours && !buffers.is_empty() {
                    return Err(Malformed("buffers of another's memory"));
                }
                Effect::Buffers { mix, buffers }
            }
            event::Node::PortArea { mix, id, area } => match id {
                parameter::EXCHANGE | parameter::ASYNC_EXCHANGE => Effect::Exchange {
                    mix,
                    double: id == parameter::ASYNC_EXCHANGE,
                    area,
                },
                _ => return Ok(()),
            },
            event::Node::Activation { node, signal, area } => match (signal, area) {
                (Some(signal), Some(area)) => Effect::Follower { node, signal, area },
                _ => Effect::FollowerGone { node },
            },
            // A viewer that left without its area being taken away.
            event::Node::Mix { mix, peer: None } => Effect::Exchange {
                mix,
                double: false,
                area: None,
            },
            _ => return Ok(()),
        });
        Ok(())
    }

    fn format(
        &mut self,
        value: Option<crate::pod::Value<'_>>,
        out: &mut Vec<u8>,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Malformed> {
        self.buffers = None;
        self.changed(FORMAT);
        let Some(value) = value else {
            self.format = None;
            self.update_port(out);
            effects.push(Effect::Unset);
            return Ok(());
        };
        let agreed = parameter::agreed(value)?;
        let mut kept = Writer::default();
        kept.object_as(&value.object()?, id::FORMAT);
        self.format = Some(kept.into_bytes());
        effects.push(match agreed.memory {
            Memory::Open(known) => Effect::Choose(known),
            _ => Effect::Agreed(agreed),
        });
        Ok(())
    }

    /// Offers `layout`, chosen among those a viewer knows, before all others;
    /// `None` where no dmabuf can be made: only shared memory from now on.
    pub fn settle(&mut self, layout: Option<u64>, out: &mut Vec<u8>) {
        self.settled = layout;
        self.changed(OFFERS);
        if layout.is_none() {
            self.layouts.clear();
        }
        self.update_port(out);
    }

    /// Says what the buffers of the agreed format are like.
    pub fn describe(&mut self, like: Buffers, out: &mut Vec<u8>) {
        self.buffers = Some(like);
        self.changed(BUFFERS);
        self.update_port(out);
    }

    /// Hands over the memory of a viewer's buffers; `descriptors` of them go
    /// with the message.
    pub fn hand_over(
        &mut self,
        mix: u32,
        buffers: &[Vec<Plane>],
        descriptors: usize,
        out: &mut Vec<u8>,
    ) {
        let say = |w: &mut Writer| request::buffers(w, mix, buffers);
        self.speaker.say(out, request::BUFFERS, descriptors, say);
    }

    /// The picture changed its size or rate: offers it anew.
    pub fn reshape(&mut self, picture: Picture, out: &mut Vec<u8>) {
        if self.picture != picture {
            self.picture = picture;
            self.changed(OFFERS);
            self.update_port(out);
        }
    }

    fn changed(&mut self, what: usize) {
        self.news[what] ^= access::NEWS;
    }

    fn update_port(&mut self, out: &mut Vec<u8>) {
        let mut all = Writer::default();
        let mut count = 0;
        let mut offer = |layouts| {
            parameter::offer(&mut all, self.picture, layouts);
            count += 1;
        };
        if let Some(settled) = self.settled {
            offer(Layouts::One(settled));
        }
        if !self.layouts.is_empty() {
            offer(Layouts::Any(&self.layouts));
        }
        offer(Layouts::Plain);
        for area in [(parameter::EXCHANGE, 8), (parameter::ASYNC_EXCHANGE, 16)] {
            parameter::exchange(&mut all, area);
            count += 1;
        }
        let mut format = access::WRITE;
        if let Some(agreed) = &self.format {
            all.raw(agreed);
            count += 1;
            format |= access::READ;
        }
        let mut described = 0;
        if let Some(like) = self.buffers {
            parameter::buffers(&mut all, like);
            parameter::meta(&mut all, parameter::HEADER);
            parameter::meta(&mut all, pool::BUSY);
            count += 3;
            described = access::READ;
        }
        let [offers, agreed, buffers] = self.news;
        let known = [
            (id::OFFERED, access::READ | offers),
            (id::IO, access::READ),
            (id::FORMAT, format | agreed),
            (id::BUFFERS, described | buffers),
            (id::META, described | buffers),
        ];
        self.speaker.say(out, request::UPDATE_PORT, 0, |w| {
            let name = [("port.name", "picture")];
            request::update_port(w, &name, (count, all.bytes()), &known);
        });
    }
}

#[cfg(test)]
mod tests;
