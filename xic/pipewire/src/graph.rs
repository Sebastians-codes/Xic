//! What makes sound, and what of it we are to hear: the programs' streams,
//! the microphone, their ports, and which of ours each is linked to. Pure: the
//! registry's news in, the links there are to be out.

use std::collections::BTreeMap;

use crate::registry::Properties;

/// A quieter part of a sound in more than two channels, so that all of it
/// together is no louder: -3 dB.
const HALF_POWER: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// A program's stream, for the caller to say which pair of our ports
/// it is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playing {
    pub node: u32,
    /// The process that plays it, where that is known.
    pub process: Option<u32>,
    /// Its names for itself: the program's, its file's, and what it is for.
    pub names: [String; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Stream,
    Source,
    /// Ours, or of no matter.
    Other,
}

#[derive(Debug)]
struct Node {
    kind: Kind,
    name: String,
    client: Option<u32>,
    /// The pair of our ports it is linked to.
    pair: Option<u32>,
}

/// Which of our two sides a port is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Channel {
    Left,
    Right,
    Both,
}

#[derive(Debug)]
struct Port {
    node: u32,
    out: bool,
    channel: Channel,
    gain: f32,
    /// Its number on its node.
    index: u32,
}

/// A port of someone's linked to one of ours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Link {
    pub from: (u32, u32),
    /// Our port: of each pair the left one comes first.
    pub to: u32,
}

#[derive(Debug, Default)]
pub struct Graph {
    nodes: BTreeMap<u32, Node>,
    ports: BTreeMap<u32, Port>,
    /// The process of each client.
    clients: BTreeMap<u32, u32>,
    /// The microphone the user chose, by name, and the pair it is for.
    source: Option<String>,
    microphone: Option<u32>,
}

fn channel(name: &str) -> (Channel, f32) {
    match name {
        "FL" | "AUX0" => (Channel::Left, 1.0),
        "FR" | "AUX1" => (Channel::Right, 1.0),
        "SL" | "RL" | "FLC" => (Channel::Left, HALF_POWER),
        "SR" | "RR" | "FRC" => (Channel::Right, HALF_POWER),
        "MONO" => (Channel::Both, 1.0),
        _ => (Channel::Both, HALF_POWER),
    }
}

impl Graph {
    /// An object is there. True for a node whose own properties are to be
    /// asked for, since they say whose it is.
    pub fn enter(&mut self, id: u32, kind: &str, p: &Properties<'_>) -> bool {
        let text = |key| p.get(key).unwrap_or("").to_owned();
        match kind {
            "PipeWire:Interface:Client" => {
                if let Some(process) = p.number("pipewire.sec.pid") {
                    self.clients.insert(id, process);
                }
            }
            "PipeWire:Interface:Node" => {
                let kind = match p.get("media.class") {
                    Some("Stream/Output/Audio") => Kind::Stream,
                    Some("Audio/Source" | "Audio/Source/Virtual") => Kind::Source,
                    _ => Kind::Other,
                };
                let node = Node {
                    kind,
                    name: text("node.name"),
                    client: p.number("client.id"),
                    pair: None,
                };
                self.nodes.insert(id, node);
                return kind == Kind::Stream;
            }
            "PipeWire:Interface:Port" => {
                let (channel, gain) = channel(&text("audio.channel"));
                let port = Port {
                    node: p.number("node.id").unwrap_or(u32::MAX),
                    out: p.get("port.direction") == Some("out"),
                    channel,
                    gain,
                    index: p.number("port.id").unwrap_or(0),
                };
                self.ports.insert(id, port);
            }
            _ => {}
        }
        false
    }

    pub fn leave(&mut self, id: u32) {
        self.nodes.remove(&id);
        self.ports.remove(&id);
        self.clients.remove(&id);
    }

    /// What a stream says of itself: who plays it.
    pub fn playing(&self, node: u32, p: &Properties<'_>) -> Playing {
        let client = self.nodes.get(&node).and_then(|n| n.client);
        // One that comes through the sound server for older programs says
        // itself whose it is: its client there is that server.
        let own = p.number("application.process.id");
        let process = own.or_else(|| self.clients.get(&client?).copied());
        let keys = [
            "application.name",
            "application.process.binary",
            "media.role",
        ];
        Playing {
            node,
            process,
            names: keys.map(|key| p.get(key).unwrap_or("").to_owned()),
        }
    }

    /// The stream `node` goes to this pair of our ports, or is not heard.
    pub fn assign(&mut self, node: u32, pair: Option<u32>) {
        if let Some(node) = self.nodes.get_mut(&node) {
            node.pair = pair;
        }
    }

    /// Whether a stream that is there goes to this pair.
    pub fn taken(&self, pair: u32) -> bool {
        self.nodes.values().any(|node| node.pair == Some(pair))
    }

    /// The microphone goes to this pair, or is not heard.
    pub fn listen(&mut self, pair: Option<u32>) {
        self.microphone = pair;
    }

    /// The user chose a device, or none.
    pub fn chose(&mut self, key: &str, name: Option<&str>) {
        if key == "default.audio.source" {
            self.source = name.map(str::to_owned);
        }
    }

    /// Our port `index` of `node`, as others know it.
    pub fn ours(&self, node: u32, index: u32) -> Option<u32> {
        let mut all = self.ports.iter();
        let found = all.find(|(_, p)| p.node == node && !p.out && p.index == index);
        found.map(|(&id, _)| id)
    }

    /// How loud what comes from `port` is taken.
    pub fn gain(&self, port: u32) -> f32 {
        self.ports.get(&port).map_or(1.0, |p| p.gain)
    }

    fn pair(&self, node: u32) -> Option<u32> {
        let node = self.nodes.get(&node)?;
        match node.kind {
            Kind::Stream => node.pair,
            Kind::Source if self.source.as_ref() == Some(&node.name) => self.microphone,
            Kind::Source | Kind::Other => None,
        }
    }

    /// All the links there are to be, in order.
    pub fn links(&self) -> Vec<Link> {
        let mut links = Vec::new();
        for (&id, port) in self.ports.iter().filter(|(_, p)| p.out) {
            let Some(pair) = self.pair(port.node) else {
                continue;
            };
            let sides: &[u32] = match port.channel {
                Channel::Left => &[0],
                Channel::Right => &[1],
                Channel::Both => &[0, 1],
            };
            let from = (port.node, id);
            links.extend(sides.iter().map(|side| Link {
                from,
                to: pair * 2 + side,
            }));
        }
        links.sort_unstable();
        links
    }
}

#[cfg(test)]
mod tests;
