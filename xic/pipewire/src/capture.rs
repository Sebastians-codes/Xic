//! Listening to what others play, from the first message to the end: a node
//! of ours with pairs of ports, and links to them from the streams the
//! caller chooses. Pure, as `stream` is: the server's messages in, ours and
//! what is to be done out.

use std::collections::{BTreeMap, BTreeSet};

use crate::Malformed;
use crate::event::{self, Area, Buffer, Ports};
use crate::graph::{Graph, Link, Playing};
use crate::message::{Message, Speaker};
use crate::parameter::{self, id};
use crate::pod::Writer;
use crate::registry::{self, Registry};
use crate::request::{self, access, object};
use crate::sound;

const START: u32 = 2;
const PAUSE: u32 = 1;
const SUSPEND: u32 = 0;

/// What the caller is to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    AddMemory {
        id: u32,
        descriptor: usize,
    },
    RemoveMemory {
        id: u32,
    },
    /// Our own record and the signal that ours is to run.
    Transport {
        start: usize,
        area: Area,
    },
    /// The record of the node whose turns we follow, from its clock on.
    Driver(Option<Area>),
    /// Say whose this is with [`Capture::assign`].
    Playing(Playing),
    /// The buffers what is linked as `mix` hands over; none any more.
    Buffers {
        port: u32,
        mix: u32,
        buffers: Vec<Buffer>,
    },
    /// Where it hands them over. `double` has two places, used in turn.
    Exchange {
        port: u32,
        mix: u32,
        double: bool,
        area: Option<Area>,
    },
    /// How loud it is taken.
    Gain {
        port: u32,
        mix: u32,
        gain: f32,
    },
    Run(bool),
    /// The server ends it, saying why.
    Failed(String),
}

/// What one of our objects beyond the node is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Object {
    /// A stream asked who plays it.
    Node(u32),
    Setting,
    Link(Link),
    /// Given up; the server has not said so yet.
    Going,
}

#[derive(Debug)]
pub struct Capture {
    speaker: Speaker,
    graph: Graph,
    pairs: u32,
    /// What others know our node as.
    node: Option<u32>,
    objects: BTreeMap<u32, Object>,
    /// Links the server would not make: not asked for again.
    refused: BTreeSet<Link>,
    /// Ports whose format is agreed on.
    agreed: BTreeSet<u32>,
    news: BTreeMap<u32, i32>,
}

/// `-ENOENT`, as the server says it.
const NO_SUCH_THING: i32 = -2;

impl Capture {
    /// A node of `pairs` pairs of ports. Appends the first messages to `out`.
    pub fn new(name: &str, pairs: u32, microphone: Option<u32>, out: &mut Vec<u8>) -> Self {
        let mut graph = Graph::default();
        graph.listen(microphone);
        let mut capture = Capture {
            speaker: Speaker::default(),
            graph,
            pairs,
            node: None,
            objects: BTreeMap::new(),
            refused: BTreeSet::new(),
            agreed: BTreeSet::new(),
            news: BTreeMap::new(),
        };
        let node = [
            ("node.name", name),
            ("media.type", "Audio"),
            ("media.category", "Capture"),
            // Nobody who plays ever waits for us.
            ("node.async", "true"),
            ("node.autoconnect", "false"),
            ("node.passive", "true"),
        ];
        let speaker = &mut capture.speaker;
        speaker.say(out, request::HELLO, 0, request::hello);
        speaker.say(out, request::PROPERTIES, 0, |w| {
            request::client_properties(w, &[("application.name", name)]);
        });
        speaker.say(out, request::CREATE, 0, |w| request::create_node(w, &node));
        speaker.say(out, request::REGISTRY, 0, request::registry);
        speaker.say(out, request::UPDATE, 0, |w| {
            request::update_listener(w, &node, pairs * 2);
        });
        for port in 0..pairs * 2 {
            capture.update(port, out);
        }
        let active = |w: &mut Writer| request::active(w, true);
        capture.speaker.say(out, request::ACTIVE, 0, active);
        capture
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
            object::NODE => {
                let ports = Ports {
                    way: 0,
                    count: self.pairs as i32 * 2,
                };
                let (port, event) = event::Node::parse_of(ports, opcode, arguments)?;
                self.event(port, event, out, effects)?;
            }
            object::REGISTRY => self.registry(Registry::parse(opcode, arguments)?, out),
            other => match self.objects.get(&other) {
                Some(&Object::Node(node)) => {
                    if let Some(said) = registry::node(opcode, arguments)? {
                        effects.push(Effect::Playing(self.graph.playing(node, &said)));
                    }
                }
                Some(Object::Setting) => {
                    if let Some((key, value)) = registry::setting(opcode, arguments)? {
                        self.graph.chose(key, value.and_then(registry::named));
                        self.relink(out);
                    }
                }
                _ => {}
            },
        }
        Ok(())
    }

    fn core(&mut self, event: event::Core<'_>, out: &mut Vec<u8>, effects: &mut Vec<Effect>) {
        match event {
            event::Core::Ping { id, sequence } => {
                let pong = |w: &mut Writer| request::pong(w, id, sequence);
                self.speaker.say(out, request::PONG, 0, pong);
            }
            // A stream or a port may be gone before we ask for it.
            event::Core::Error { id, .. } if id > object::REGISTRY => {
                if let Some(Object::Link(link)) = self.objects.insert(id, Object::Going) {
                    self.refused.insert(link);
                }
            }
            // Nor is one we let go of there to be ended twice.
            event::Core::Error {
                id: object::CORE,
                result: NO_SUCH_THING,
                ..
            } => {}
            event::Core::Error { id, result, text } => {
                effects.push(Effect::Failed(format!("object {id}: {text} ({result})")));
            }
            event::Core::Bound {
                id: object::NODE,
                global,
            } => {
                self.node = Some(global);
                self.relink(out);
            }
            event::Core::AddMemory { id, descriptor, .. } => {
                effects.push(Effect::AddMemory { id, descriptor });
            }
            event::Core::RemoveMemory { id } => effects.push(Effect::RemoveMemory { id }),
            event::Core::Gone { id } => {
                self.objects.remove(&id);
                // A link that went by itself may be wanted still.
                self.relink(out);
            }
            _ => {}
        }
    }

    fn registry(&mut self, event: Registry<'_>, out: &mut Vec<u8>) {
        match event {
            Registry::New {
                id,
                kind,
                properties,
            } => {
                let shared = kind == "PipeWire:Interface:Metadata"
                    && properties.get("metadata.name") == Some("default");
                if self.graph.enter(id, kind, &properties) {
                    self.bind(id, kind, Object::Node(id), out);
                } else if shared {
                    self.bind(id, kind, Object::Setting, out);
                }
                self.relink(out);
            }
            Registry::Gone { id } => {
                self.graph.leave(id);
                self.refused.retain(|link| link.from.1 != id);
                self.relink(out);
            }
            Registry::Other => {}
        }
    }

    /// The lowest free number: the server takes them only in order.
    fn number(&self) -> u32 {
        let mut free = object::REGISTRY + 1;
        while self.objects.contains_key(&free) {
            free += 1;
        }
        free
    }

    fn bind(&mut self, global: u32, kind: &str, object: Object, out: &mut Vec<u8>) {
        let id = self.number();
        self.objects.insert(id, object);
        self.speaker.say(out, request::BIND, 0, |w| {
            request::bind(w, global, kind, id);
        });
    }

    /// Whether a stream that is there goes to this pair of our ports.
    pub fn taken(&self, pair: u32) -> bool {
        self.graph.taken(pair)
    }

    /// The stream `node` goes to this pair of our ports, or is not heard.
    pub fn assign(&mut self, node: u32, pair: Option<u32>, out: &mut Vec<u8>) {
        self.graph.assign(node, pair.filter(|&p| p < self.pairs));
        self.relink(out);
    }

    /// Makes the links that lack, and ends those there are to be no more.
    fn relink(&mut self, out: &mut Vec<u8>) {
        let Some(node) = self.node else { return };
        let wanted = self.graph.links();
        let mut there = BTreeSet::new();
        for (&id, object) in &mut self.objects {
            let Object::Link(link) = *object else {
                continue;
            };
            if wanted.binary_search(&link).is_ok() {
                there.insert(link);
                continue;
            }
            *object = Object::Going;
            self.speaker.say(out, request::DESTROY, 0, |w| {
                request::destroy(w, id);
            });
        }
        for link in wanted {
            let Some(port) = self.graph.ours(node, link.to) else {
                continue;
            };
            if there.contains(&link) || self.refused.contains(&link) {
                continue;
            }
            let id = self.number();
            self.objects.insert(id, Object::Link(link));
            self.speaker.say(out, request::CREATE, 0, |w| {
                request::link(w, link.from, (node, port), id);
            });
        }
    }

    fn event(
        &mut self,
        port: u32,
        event: event::Node<'_>,
        out: &mut Vec<u8>,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Malformed> {
        effects.push(match event {
            event::Node::Transport { start, area, .. } => Effect::Transport {
                start,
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
            } => {
                match value.is_some() {
                    true => self.agreed.insert(port),
                    false => self.agreed.remove(&port),
                };
                *self.news.entry(port).or_default() ^= access::NEWS;
                self.update(port, out);
                return Ok(());
            }
            event::Node::UseBuffers { mix, ours, buffers } => {
                if ours && !buffers.is_empty() {
                    return Err(Malformed("buffers we are to bring"));
                }
                Effect::Buffers { port, mix, buffers }
            }
            event::Node::PortArea { mix, id, area } => match id {
                parameter::EXCHANGE | parameter::ASYNC_EXCHANGE => Effect::Exchange {
                    port,
                    mix,
                    double: id == parameter::ASYNC_EXCHANGE,
                    area,
                },
                _ => return Ok(()),
            },
            event::Node::Mix {
                mix,
                peer: Some(from),
            } => Effect::Gain {
                port,
                mix,
                gain: self.graph.gain(from),
            },
            event::Node::Mix { mix, peer: None } => Effect::Exchange {
                port,
                mix,
                double: false,
                area: None,
            },
            _ => return Ok(()),
        });
        Ok(())
    }

    /// Says what our port `port` is and can.
    fn update(&mut self, port: u32, out: &mut Vec<u8>) {
        let mut all = Writer::default();
        sound::format(&mut all, id::OFFERED);
        sound::exchanges(&mut all);
        let mut count = 3;
        let mut format = access::WRITE;
        let mut described = 0;
        if self.agreed.contains(&port) {
            sound::format(&mut all, id::FORMAT);
            sound::buffers(&mut all);
            count += 2;
            format |= access::READ;
            described = access::READ;
        }
        let news = self.news.get(&port).copied().unwrap_or(0);
        let known = [
            (id::OFFERED, access::READ),
            (id::IO, access::READ),
            (id::FORMAT, format | news),
            (id::BUFFERS, described | news),
        ];
        let name = format!("input_{port}");
        let channel = ["FL", "FR"][port as usize % 2];
        let properties = [
            ("port.name", &*name),
            ("audio.channel", channel),
            ("format.dsp", "32 bit float mono audio"),
        ];
        self.speaker.say(out, request::UPDATE_PORT, 0, |w| {
            request::update_ear(w, port, &properties, (count, all.bytes()), &known);
        });
    }
}

#[cfg(test)]
mod tests;
