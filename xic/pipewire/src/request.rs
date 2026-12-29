//! What a program with one stream says to the server. Each function writes
//! one message's arguments; `Call` says to which object and as what.

use crate::pod::Writer;

/// The ids of the objects we talk to: the first two are the server's to
/// give, the others are ours.
pub mod object {
    pub const CORE: u32 = 0;
    pub const CLIENT: u32 = 1;
    pub const NODE: u32 = 2;
    pub const REGISTRY: u32 = 3;
}

/// An object and what is asked of it.
pub type Call = (u32, u8);

pub const HELLO: Call = (object::CORE, 1);
pub const PONG: Call = (object::CORE, 3);
pub const REGISTRY: Call = (object::CORE, 5);
pub const CREATE: Call = (object::CORE, 6);
pub const DESTROY: Call = (object::CORE, 7);
pub const PROPERTIES: Call = (object::CLIENT, 2);
pub const UPDATE: Call = (object::NODE, 2);
pub const UPDATE_PORT: Call = (object::NODE, 3);
pub const ACTIVE: Call = (object::NODE, 4);
pub const BUFFERS: Call = (object::NODE, 6);

/// The version of the protocol we speak.
const PROTOCOL: i32 = 3;
/// The version of the node's interface we know.
const NODE_VERSION: i32 = 6;

pub type Properties<'a> = [(&'a str, &'a str)];

/// Both, in an update: the parameters are there, and so is the rest.
const ALL: i32 = 0b11;
/// We bring the memory of our buffers.
const BRINGS_MEMORY: i64 = 1 << 2;
/// It works through its pictures in time, as its driver signals.
const RUNS_BY_ITSELF: i64 = 1 << 0;

/// Whether a parameter can be read and set; the lowest bit turned over says
/// it is new although neither changed.
pub mod access {
    pub const NEWS: i32 = 1 << 0;
    pub const READ: i32 = 1 << 1;
    pub const WRITE: i32 = 1 << 2;
}

fn properties(w: &mut Writer, all: &Properties<'_>) {
    w.int(all.len() as i32);
    for (key, value) in all {
        w.string(key);
        w.string(value);
    }
}

pub fn hello(w: &mut Writer) {
    w.int(PROTOCOL);
}

pub fn pong(w: &mut Writer, id: i32, sequence: i32) {
    w.int(id);
    w.int(sequence);
}

pub fn client_properties(w: &mut Writer, all: &Properties<'_>) {
    w.structure(|w| properties(w, all));
}

/// Makes the node of our stream, known as [`object::NODE`].
pub fn create_node(w: &mut Writer, all: &Properties<'_>) {
    w.string("client-node");
    w.string("PipeWire:Interface:ClientNode");
    w.int(NODE_VERSION);
    w.structure(|w| properties(w, all));
    w.int(object::NODE as i32);
}

/// Says what the node is: one port, going out.
pub fn update_node(w: &mut Writer, all: &Properties<'_>) {
    w.int(ALL);
    w.int(0);
    w.structure(|w| {
        w.int(0);
        w.int(1);
        w.long(0b111);
        w.long(RUNS_BY_ITSELF);
        properties(w, all);
        w.int(0);
    });
}

/// Says what the port is and can: `parameters` are `count` written values,
/// `known` each parameter's id and access.
pub fn update_port(
    w: &mut Writer,
    all: &Properties<'_>,
    (count, parameters): (usize, &[u8]),
    known: &[(u32, i32)],
) {
    // The direction and number of the port.
    w.int(1);
    w.int(0);
    w.int(ALL);
    w.int(count as i32);
    w.raw(parameters);
    w.structure(|w| port_info(w, BRINGS_MEMORY, all, known));
}

/// Has us told of all there is, as [`object::REGISTRY`].
pub fn registry(w: &mut Writer) {
    registry_as(w, object::REGISTRY);
}

/// The same as our `id`, for a program without a node of its own.
pub fn registry_as(w: &mut Writer, id: u32) {
    w.int(PROTOCOL);
    w.int(id as i32);
}

/// Has us told of the object others know as `global`, as our `id`; said to
/// the registry.
pub const BIND: Call = (object::REGISTRY, 1);

pub fn bind(w: &mut Writer, global: u32, kind: &str, id: u32) {
    w.int(global as i32);
    w.string(kind);
    w.int(PROTOCOL);
    w.int(id as i32);
}

/// Links a port to another, each named with its node, as our `id`. It keeps
/// nobody running who would not be without it, and goes when we do.
pub fn link(w: &mut Writer, from: (u32, u32), to: (u32, u32), id: u32) {
    let ports = [from.0, from.1, to.0, to.1].map(|n| n.to_string());
    let [out_node, out_port, in_node, in_port] = ports.each_ref().map(String::as_str);
    w.string("link-factory");
    w.string("PipeWire:Interface:Link");
    w.int(PROTOCOL);
    let all = [
        ("link.output.node", out_node),
        ("link.output.port", out_port),
        ("link.input.node", in_node),
        ("link.input.port", in_port),
        ("link.passive", "true"),
        ("object.linger", "false"),
    ];
    w.structure(|w| properties(w, &all));
    w.int(id as i32);
}

pub fn destroy(w: &mut Writer, id: u32) {
    w.int(id as i32);
}

/// What a node that listens is: `ports` of them, coming in.
pub fn update_listener(w: &mut Writer, all: &Properties<'_>, ports: u32) {
    w.int(ALL);
    w.int(0);
    w.structure(|w| {
        w.int(ports as i32);
        w.int(0);
        w.long(0b111);
        w.long(RUNS_BY_ITSELF);
        properties(w, all);
        w.int(0);
    });
}

/// Says what the port coming in at `index` is and can, as
/// [`update_port`] does of the one going out.
pub fn update_ear(
    w: &mut Writer,
    index: u32,
    all: &Properties<'_>,
    (count, parameters): (usize, &[u8]),
    known: &[(u32, i32)],
) {
    w.int(0);
    w.int(index as i32);
    w.int(ALL);
    w.int(count as i32);
    w.raw(parameters);
    w.structure(|w| port_info(w, 0, all, known));
}

fn port_info(w: &mut Writer, flags: i64, all: &Properties<'_>, known: &[(u32, i32)]) {
    w.long(0b1111);
    w.long(flags);
    // Its rate: none of its own.
    w.int(0);
    w.int(1);
    properties(w, all);
    w.int(known.len() as i32);
    for &(id, access) in known {
        w.id(id);
        w.int(access);
    }
}

pub fn active(w: &mut Writer, active: bool) {
    w.boolean(active);
}

/// One plane of a buffer we brought.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plane {
    /// See [`crate::parameter::memory`].
    pub kind: u32,
    /// The index of its descriptor among those sent.
    pub descriptor: usize,
    pub offset: u32,
    pub size: u32,
}

/// The planes may be read, and mapped if they are plain memory.
fn plane_flags(kind: u32) -> i32 {
    match kind == crate::parameter::memory::FILE {
        true => 0b1001,
        false => 0b0001,
    }
}

/// Hands over the memory of the buffers a viewer uses.
pub fn buffers(w: &mut Writer, mix: u32, all: &[Vec<Plane>]) {
    w.int(1);
    w.int(0);
    w.int(mix as i32);
    w.int(all.len() as i32);
    for planes in all {
        w.int(planes.len() as i32);
        for plane in planes {
            w.id(plane.kind);
            w.descriptor(plane.descriptor as i64);
            w.int(plane_flags(plane.kind));
            w.int(plane.offset as i32);
            w.int(plane.size as i32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parameter::memory;
    use crate::pod::Reader;

    fn written(fill: impl FnOnce(&mut Writer)) -> Vec<u8> {
        let mut writer = Writer::default();
        fill(&mut writer);
        writer.into_bytes()
    }

    #[test]
    fn a_node_is_made_with_its_properties_and_our_id() {
        let bytes = written(|w| create_node(w, &[("node.name", "xic"), ("a", "b")]));
        let mut read = Reader::new(&bytes);
        assert_eq!(read.string(), Ok(Some("client-node")));
        assert_eq!(read.string(), Ok(Some("PipeWire:Interface:ClientNode")));
        assert_eq!(read.int(), Ok(6));
        let mut dictionary = read.structure().unwrap();
        assert_eq!(dictionary.int(), Ok(2));
        assert_eq!(dictionary.string(), Ok(Some("node.name")));
        assert_eq!(read.int(), Ok(2));
        assert!(read.is_empty());
    }

    #[test]
    fn a_port_says_its_parameters_and_how_each_is_used() {
        let one = written(|w| w.object(0x40006, 7, |_| {}));
        let known = [(3, access::READ), (4, access::WRITE)];
        let bytes = written(|w| update_port(w, &[], (1, &one), &known));
        let mut read = Reader::new(&bytes);
        let head = [(); 4].map(|()| read.int().unwrap());
        assert_eq!(head, [1, 0, 3, 1]);
        assert_eq!(read.value().unwrap().object().unwrap().id, 7);
        let mut info = read.structure().unwrap();
        assert_eq!((info.long(), info.long()), (Ok(15), Ok(4)));
        let numbers = [(); 4].map(|()| info.int().unwrap());
        assert_eq!(numbers, [0, 1, 0, 2]);
        assert_eq!((info.id(), info.int()), (Ok(3), Ok(2)));
        assert_eq!((info.id(), info.int()), (Ok(4), Ok(4)));
        assert!(info.is_empty() && read.is_empty());
    }

    #[test]
    fn only_plain_memory_is_said_to_be_mappable() {
        let plane = |kind| Plane {
            kind,
            descriptor: 1,
            offset: 64,
            size: 4096,
        };
        let flags = |kind| {
            let bytes = written(|w| buffers(w, 5, &[vec![plane(kind)]]));
            let mut read = Reader::new(&bytes);
            let head = [(); 5].map(|()| read.int().unwrap());
            assert_eq!(head, [1, 0, 5, 1, 1]);
            assert_eq!(read.id(), Ok(kind));
            assert_eq!(read.descriptor(), Ok(Some(1)));
            let flags = read.int().unwrap();
            assert_eq!((read.int(), read.int()), (Ok(64), Ok(4096)));
            assert!(read.is_empty());
            flags
        };
        assert_eq!(flags(memory::FILE), 9);
        assert_eq!(flags(memory::DMABUF), 1);
    }
}
