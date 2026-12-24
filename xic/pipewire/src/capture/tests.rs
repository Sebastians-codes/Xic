use super::*;
use crate::message;

const NODE: &str = "PipeWire:Interface:Node";
const PORT: &str = "PipeWire:Interface:Port";

struct Talk {
    capture: Capture,
    server: Speaker,
    out: Vec<u8>,
}

fn dictionary(w: &mut Writer, all: &[(&str, &str)]) {
    w.structure(|w| {
        w.int(all.len() as i32);
        for (key, value) in all {
            w.string(key);
            w.string(value);
        }
    });
}

impl Talk {
    /// Ours is node 70, with ports 700 and up.
    fn new() -> Self {
        let mut out = Vec::new();
        let capture = Capture::new("xic-clip", 2, None, &mut out);
        let mut talk = Talk {
            capture,
            server: Speaker::default(),
            out,
        };
        talk.tell((object::CORE, 5), |w| {
            w.int(object::NODE as i32);
            w.int(70);
        });
        for index in 0..4 {
            talk.port(700 + index, "70", "in", index);
        }
        talk.said();
        talk
    }

    fn try_tell(
        &mut self,
        call: (u32, u8),
        fill: impl FnOnce(&mut Writer),
    ) -> Result<Vec<Effect>, Malformed> {
        let mut bytes = Vec::new();
        self.server.say(&mut bytes, call, 0, fill);
        let mut effects = Vec::new();
        let message = message::parse(&bytes).unwrap();
        self.capture.hear(message, &mut self.out, &mut effects)?;
        Ok(effects)
    }

    fn tell(&mut self, call: (u32, u8), fill: impl FnOnce(&mut Writer)) -> Vec<Effect> {
        self.try_tell(call, fill).unwrap()
    }

    fn enter(&mut self, id: u32, kind: &str, all: &[(&str, &str)]) {
        self.tell((object::REGISTRY, 0), |w| {
            w.int(id as i32);
            w.int(0);
            w.string(kind);
            w.int(3);
            dictionary(w, all);
        });
    }

    fn port(&mut self, id: u32, node: &str, way: &str, index: u32) {
        let all = [
            ("node.id", node),
            ("port.direction", way),
            ("port.id", &*index.to_string()),
            ("audio.channel", ["FL", "FR"][index as usize % 2]),
        ];
        self.enter(id, PORT, &all);
    }

    fn stream(&mut self, id: u32) {
        self.enter(id, NODE, &[("media.class", "Stream/Output/Audio")]);
        self.port(id * 10, &id.to_string(), "out", 0);
        self.port(id * 10 + 1, &id.to_string(), "out", 1);
    }

    fn gone(&mut self, id: u32) {
        self.tell((object::CORE, 4), |w| w.int(id as i32));
    }

    /// What we said since asked last: each message's call, and the object it
    /// makes or ends.
    fn said(&mut self) -> Vec<((u32, u8), u32)> {
        let all = std::mem::take(&mut self.out);
        let mut left = &all[..];
        let mut said = Vec::new();
        while let Some(length) = message::length(left).unwrap() {
            let (one, rest) = left.split_at(length);
            let mut m = message::parse(one).unwrap();
            let mut last = 0;
            while let Ok(value) = m.arguments.value() {
                last = value.number().unwrap_or(last);
            }
            said.push(((m.object, m.opcode), last));
            left = rest;
        }
        said
    }
}

#[test]
fn it_introduces_itself_with_every_port_and_asks_what_there_is() {
    let mut out = Vec::new();
    let capture = Capture::new("xic-clip", 2, None, &mut out);
    let mut talk = Talk {
        capture,
        server: Speaker::default(),
        out,
    };
    let calls: Vec<_> = talk.said().into_iter().map(|s| s.0).collect();
    let port = request::UPDATE_PORT;
    let expected = [
        request::HELLO,
        request::PROPERTIES,
        request::CREATE,
        request::REGISTRY,
        request::UPDATE,
        port,
        port,
        port,
        port,
        request::ACTIVE,
    ];
    assert_eq!(calls, expected);
}

#[test]
fn a_stream_is_asked_whose_it_is_and_linked_once_that_is_said() {
    let mut talk = Talk::new();
    talk.stream(20);
    assert_eq!(talk.said(), [(request::BIND, 4)]);
    let effects = talk.tell((4, 0), |w| {
        [20, 0, 2].iter().for_each(|&n| w.int(n));
        w.long(31);
        w.int(0);
        w.int(2);
        w.id(3);
        w.none();
        dictionary(w, &[("application.process.id", "77")]);
    });
    let [Effect::Playing(playing)] = &effects[..] else {
        panic!("{effects:?}");
    };
    assert_eq!((playing.node, playing.process), (20, Some(77)));
    talk.capture.assign(20, Some(1), &mut talk.out);
    assert_eq!(talk.said(), [(request::CREATE, 5), (request::CREATE, 6)]);
    // Said again, nothing is to be done.
    talk.capture.assign(20, Some(1), &mut talk.out);
    assert_eq!(talk.said(), []);
}

#[test]
fn a_stream_no_longer_wanted_is_let_go_and_its_numbers_used_only_once_free() {
    let mut talk = Talk::new();
    talk.stream(20);
    talk.capture.assign(20, Some(0), &mut talk.out);
    talk.said();
    talk.capture.assign(20, None, &mut talk.out);
    assert_eq!(talk.said(), [(request::DESTROY, 5), (request::DESTROY, 6)]);
    talk.capture.assign(20, Some(0), &mut talk.out);
    assert_eq!(talk.said(), [(request::CREATE, 7), (request::CREATE, 8)]);
    talk.gone(5);
    talk.gone(6);
    talk.stream(30);
    assert_eq!(talk.said(), [(request::BIND, 5)]);
}

#[test]
fn accepts_a_link_that_failed_and_rejects_a_node_that_did() {
    let mut talk = Talk::new();
    talk.stream(20);
    talk.capture.assign(20, Some(0), &mut talk.out);
    let error = |id: i32| {
        move |w: &mut Writer| {
            [id, 1, -2].iter().for_each(|&n| w.int(n));
            w.string("no");
        }
    };
    talk.said();
    assert_eq!(talk.tell((object::CORE, 3), error(5)), []);
    talk.gone(5);
    assert_eq!(talk.said(), [], "nor is it asked for again and again");
    let effects = talk.tell((object::CORE, 3), error(2));
    assert!(matches!(effects[..], [Effect::Failed(_)]));
}

#[test]
fn a_port_agrees_to_the_format_and_says_what_buffers_it_takes() {
    let mut talk = Talk::new();
    let effects = talk.tell((object::NODE, 7), |w| {
        w.int(0);
        w.int(3);
        w.id(id::FORMAT);
        w.int(0);
        sound::format(w, id::FORMAT);
    });
    assert_eq!(effects, []);
    assert!(talk.capture.agreed.contains(&3));
    assert_eq!(talk.said().len(), 1);
}

#[test]
fn rejects_buffers_it_would_have_to_bring_and_ports_it_has_not() {
    let mut talk = Talk::new();
    let buffers = |port: i32, ours: i32| {
        move |w: &mut Writer| {
            [0, port, 9, ours, 1, 5, 0, 64, 0, 0]
                .iter()
                .for_each(|&n| w.int(n));
        }
    };
    assert!(talk.try_tell((object::NODE, 8), buffers(1, 1)).is_err());
    assert!(talk.try_tell((object::NODE, 8), buffers(4, 0)).is_err());
    let effects = talk.tell((object::NODE, 8), buffers(1, 0));
    assert!(matches!(
        &effects[..],
        [Effect::Buffers { port: 1, mix: 9, buffers }] if buffers.len() == 1
    ));
}

#[test]
fn accepts_that_what_it_lets_go_of_was_gone_already() {
    let mut talk = Talk::new();
    talk.stream(20);
    talk.capture.assign(20, Some(0), &mut talk.out);
    talk.capture.assign(20, None, &mut talk.out);
    // The server ended the link itself meanwhile, and knows no such object.
    let error = |result: i32| {
        move |w: &mut Writer| {
            [0, 1, result].iter().for_each(|&n| w.int(n));
            w.string("unknown resource 5 op:7");
        }
    };
    assert_eq!(talk.tell((object::CORE, 3), error(-2)), []);
    // Any other complaint about the connection itself ends it.
    let effects = talk.tell((object::CORE, 3), error(-71));
    assert!(matches!(effects[..], [Effect::Failed(_)]));
}
