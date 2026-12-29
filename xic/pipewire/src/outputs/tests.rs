use super::*;
use crate::message;
use crate::pod::Reader;

struct Talk {
    outputs: Outputs,
    server: Speaker,
    out: Vec<u8>,
}

impl Talk {
    fn new() -> Self {
        let mut out = Vec::new();
        let outputs = Outputs::new("xiq", &mut out);
        Talk {
            outputs,
            server: Speaker::default(),
            out,
        }
    }

    fn tell(&mut self, call: (u32, u8), fill: impl FnOnce(&mut Writer)) -> News {
        let mut bytes = Vec::new();
        self.server.say(&mut bytes, call, 0, fill);
        let message = message::parse(&bytes).unwrap();
        self.outputs.hear(message, &mut self.out).unwrap()
    }

    fn enter(&mut self, global: i32, all: &[(&str, &str)]) -> News {
        self.tell((REGISTRY, 0), |w| {
            w.int(global);
            w.int(0);
            w.string(NODE);
            w.int(3);
            w.structure(|w| {
                w.int(all.len() as i32);
                for (key, value) in all {
                    w.string(key);
                    w.string(value);
                }
            });
        })
    }

    fn output(&mut self, global: i32, name: &str) -> News {
        self.enter(
            global,
            &[("media.class", "Audio/Sink"), ("node.name", name)],
        )
    }

    fn error(&mut self, id: i32, result: i32) -> News {
        self.tell((object::CORE, 3), |w| {
            w.int(id);
            w.int(0);
            w.int(result);
            w.string("no");
        })
    }

    /// What we said since last asked: to whom and as what.
    fn said(&mut self) -> Vec<(u32, u8)> {
        let bytes = std::mem::take(&mut self.out);
        let (mut rest, mut calls) = (&bytes[..], Vec::new());
        while let Ok(Some(length)) = message::length(rest) {
            let message = message::parse(&rest[..length]).unwrap();
            calls.push((message.object, message.opcode));
            rest = &rest[length..];
        }
        calls
    }

    fn there(&self) -> Vec<(u32, &str)> {
        self.outputs.there().collect()
    }
}

#[test]
fn accepts_outputs_as_they_come_and_go() {
    let mut talk = Talk::new();
    let first = [request::HELLO, request::PROPERTIES, (object::CORE, 5)];
    assert_eq!(talk.said(), first);
    assert_eq!(talk.output(40, "speakers"), News::Changed);
    assert_eq!(talk.output(41, "headset"), News::Changed);
    assert_eq!(talk.said(), [(REGISTRY, 1); 2]);
    assert_eq!(talk.there(), [(1, "speakers"), (2, "headset")]);
    let gone = talk.tell((REGISTRY, 1), |w| w.int(40));
    assert_eq!((gone, talk.there()), (News::Changed, vec![(2, "headset")]));
    // Its number is free only once the server says so, its key never.
    talk.output(42, "speakers");
    assert_eq!(
        talk.tell((object::CORE, 4), |w| w.int(3)),
        News::Nothing,
        "known already"
    );
    talk.output(43, "third");
    assert_eq!(
        talk.there(),
        [(4, "third"), (2, "headset"), (3, "speakers")]
    );
}

#[test]
fn rejects_what_is_no_output() {
    let mut talk = Talk::new();
    talk.said();
    let mic = [("media.class", "Audio/Source"), ("node.name", "mic")];
    assert_eq!(talk.enter(40, &mic), News::Nothing);
    let nameless = [("media.class", "Audio/Sink")];
    assert_eq!(talk.enter(41, &nameless), News::Nothing);
    assert_eq!(talk.tell((REGISTRY, 1), |w| w.int(9)), News::Nothing);
    assert_eq!((talk.said(), talk.there()), (vec![], vec![]));
}

#[test]
fn what_is_set_goes_to_the_output_by_name_and_all_at_once() {
    let mut talk = Talk::new();
    talk.output(40, "speakers");
    talk.said();
    let all = [
        ("a:Gain", Setting::Number(-2.5)),
        ("graph", Setting::Text("{ }")),
    ];
    let (outputs, out) = (&mut talk.outputs, &mut talk.out);
    outputs.set(1, &all, out);
    let bytes = talk.out.clone();
    let mut said = message::parse(&bytes).unwrap();
    assert_eq!((said.object, said.opcode), (3, SET));
    assert_eq!((said.arguments.id(), said.arguments.int()), (Ok(2), Ok(0)));
    let mut expected = Writer::default();
    expected.object(PROPERTIES_TYPE, PROPERTIES, |w| {
        w.property(NAMED, 0);
        w.structure(|w| {
            w.string("a:Gain");
            w.float(-2.5);
            w.string("graph");
            w.string("{ }");
        });
    });
    assert!(bytes.ends_with(expected.bytes()));
    let mut number = Writer::default();
    number.float(-2.5);
    assert_eq!(&number.bytes()[..8], [4, 0, 0, 0, 6, 0, 0, 0]);
    assert!(Reader::new(number.bytes()).value().is_ok());
    // One that is gone is told nothing.
    talk.said();
    talk.tell((REGISTRY, 1), |w| w.int(40));
    talk.outputs.set(1, &all, &mut talk.out);
    assert_eq!(talk.said(), []);
}

#[test]
fn a_ping_is_answered_and_errors_are_told_apart() {
    let mut talk = Talk::new();
    talk.output(40, "speakers");
    talk.said();
    talk.tell((object::CORE, 2), |w| {
        w.int(0);
        w.int(7);
    });
    assert_eq!(talk.said(), [request::PONG]);
    assert!(matches!(talk.error(3, -22), News::Refused(_)));
    assert_eq!(talk.there().len(), 1, "it is there still");
    assert_eq!(talk.error(3, NO_SUCH_THING), News::Changed);
    assert_eq!(talk.there(), []);
    assert!(matches!(talk.error(0, -5), News::Failed(_)));
}
