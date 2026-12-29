//! The devices that play sound, for a program that sets what they do to it:
//! which there are, by their names, and what is set of one. Pure, as `capture`
//! is: the server's messages in, ours out.

use std::collections::BTreeMap;

use crate::Malformed;
use crate::event::Core;
use crate::message::{Message, Speaker};
use crate::pod::Writer;
use crate::registry::Registry;
use crate::request::{self, object};

/// With no node of our own the registry is the first object we make.
const REGISTRY: u32 = 2;
const NODE: &str = "PipeWire:Interface:Node";
/// Of a node: sets one of its parameters.
const SET: u8 = 3;
/// The parameter that has a node's properties, its type, and among them the
/// settings that go by a name.
const PROPERTIES: u32 = 2;
const PROPERTIES_TYPE: u32 = 0x4_0002;
const NAMED: u32 = 0x8_0001;
/// `-ENOENT`, as the server says it.
const NO_SUCH_THING: i32 = -2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting<'a> {
    Number(f32),
    Text(&'a str),
}

/// What a message told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Nothing,
    /// An output came or went.
    Changed,
    /// One would not take what was set, for that reason.
    Refused(String),
    /// The server ends it, saying why.
    Failed(String),
}

#[derive(Debug)]
struct Output {
    /// What the caller knows it by: never given twice.
    key: u32,
    /// What others know it as; none once it is gone, though the server has
    /// not let go of our number for it yet.
    global: Option<u32>,
    name: String,
}

#[derive(Debug, Default)]
pub struct Outputs {
    speaker: Speaker,
    /// By our number for each.
    all: BTreeMap<u32, Output>,
    keys: u32,
}

impl Outputs {
    /// Appends the first messages to `out`; `name` is the program's.
    pub fn new(name: &str, out: &mut Vec<u8>) -> Self {
        let mut outputs = Outputs::default();
        let speaker = &mut outputs.speaker;
        speaker.say(out, request::HELLO, 0, request::hello);
        speaker.say(out, request::PROPERTIES, 0, |w| {
            request::client_properties(w, &[("application.name", name)]);
        });
        speaker.say(out, request::REGISTRY, 0, |w| {
            request::registry_as(w, REGISTRY);
        });
        outputs
    }

    pub fn hear(&mut self, mut message: Message<'_>, out: &mut Vec<u8>) -> Result<News, Malformed> {
        if let Some(generation) = message.generation.take() {
            self.speaker.heard(generation);
        }
        let (opcode, arguments) = (message.opcode, message.arguments);
        Ok(match message.object {
            object::CORE => self.core(Core::parse(opcode, arguments)?, out),
            REGISTRY => self.registry(Registry::parse(opcode, arguments)?, out),
            _ => News::Nothing,
        })
    }

    fn core(&mut self, event: Core<'_>, out: &mut Vec<u8>) -> News {
        match event {
            Core::Ping { id, sequence } => {
                let pong = |w: &mut Writer| request::pong(w, id, sequence);
                self.speaker.say(out, request::PONG, 0, pong);
                News::Nothing
            }
            Core::Gone { id } => match self.all.remove(&id) {
                Some(output) if output.global.is_some() => News::Changed,
                _ => News::Nothing,
            },
            // It may be gone before we ask for it.
            Core::Error {
                id,
                result: NO_SUCH_THING,
                ..
            } => self.lose(|number, _| number == id),
            Core::Error { id, result, text } => {
                let why = format!("object {id}: {text} ({result})");
                match id > REGISTRY {
                    true => News::Refused(why),
                    false => News::Failed(why),
                }
            }
            _ => News::Nothing,
        }
    }

    fn registry(&mut self, event: Registry<'_>, out: &mut Vec<u8>) -> News {
        match event {
            Registry::New {
                id: global,
                kind: NODE,
                properties,
            } if properties.get("media.class") == Some("Audio/Sink") => {
                let Some(name) = properties.get("node.name") else {
                    return News::Nothing;
                };
                let number = self.number();
                self.keys += 1;
                let output = Output {
                    key: self.keys,
                    global: Some(global),
                    name: name.to_owned(),
                };
                self.all.insert(number, output);
                self.speaker.say(out, (REGISTRY, request::BIND.1), 0, |w| {
                    request::bind(w, global, NODE, number);
                });
                News::Changed
            }
            Registry::Gone { id } => self.lose(|_, output| output.global == Some(id)),
            _ => News::Nothing,
        }
    }

    fn lose(&mut self, which: impl Fn(u32, &Output) -> bool) -> News {
        let mut all = self.all.iter_mut();
        let there = all.find(|(number, o)| o.global.is_some() && which(**number, o));
        match there {
            Some((_, output)) => {
                output.global = None;
                News::Changed
            }
            None => News::Nothing,
        }
    }

    /// The lowest free number: the server takes them only in order.
    fn number(&self) -> u32 {
        let mut free = REGISTRY + 1;
        while self.all.contains_key(&free) {
            free += 1;
        }
        free
    }

    /// Those there are: what each is known by here, and its name.
    pub fn there(&self) -> impl Iterator<Item = (u32, &str)> {
        let there = self.all.values().filter(|o| o.global.is_some());
        there.map(|o| (o.key, o.name.as_str()))
    }

    /// Sets `all` of the output `key`, at once; nothing if it is gone.
    pub fn set(&mut self, key: u32, all: &[(&str, Setting<'_>)], out: &mut Vec<u8>) {
        let known = |o: &Output| o.key == key && o.global.is_some();
        let Some((&number, _)) = self.all.iter().find(|(_, o)| known(o)) else {
            return;
        };
        self.speaker.say(out, (number, SET), 0, |w| {
            w.id(PROPERTIES);
            w.int(0);
            w.object(PROPERTIES_TYPE, PROPERTIES, |w| {
                w.property(NAMED, 0);
                w.structure(|w| settings(w, all));
            });
        });
    }
}

fn settings(w: &mut Writer, all: &[(&str, Setting<'_>)]) {
    for (name, setting) in all {
        w.string(name);
        match setting {
            Setting::Number(number) => w.float(*number),
            Setting::Text(text) => w.string(text),
        }
    }
}

#[cfg(test)]
mod tests;
