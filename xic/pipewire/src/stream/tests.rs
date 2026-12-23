use super::*;
use crate::message;
use crate::parameter::Count;
use crate::pod::Reader;

const TILED: [u64; 2] = [0x0300_0000_0060_6014, 0x0300_0000_0060_6010];

/// A stream and a server that says what a test has it say.
struct Talk {
    stream: Stream,
    server: Speaker,
    out: Vec<u8>,
}

impl Talk {
    fn new() -> Self {
        let mut out = Vec::new();
        let names = Names {
            application: "xic",
            stream: "a screen",
        };
        let picture = Picture {
            width: 2560,
            height: 1600,
            rate: 60,
        };
        let stream = Stream::new(names, picture, TILED.to_vec(), &mut out);
        let server = Speaker::default();
        Talk {
            stream,
            server,
            out,
        }
    }

    fn tell(&mut self, call: (u32, u8), fill: impl FnOnce(&mut Writer)) -> Vec<Effect> {
        self.try_tell(call, fill).unwrap()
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
        let heard = self.stream.hear(message, &mut self.out, &mut effects);
        heard.map(|()| effects)
    }

    /// What we said since asked last: each message's call.
    fn said(&mut self) -> Vec<(u32, u8)> {
        let all = std::mem::take(&mut self.out);
        messages(&all)
            .iter()
            .map(|m| (m.object, m.opcode))
            .collect()
    }

    /// The parameters of the one port update said since asked last.
    fn port(&mut self) -> Vec<(u32, Option<Agreed>)> {
        let all = std::mem::take(&mut self.out);
        let mut said = messages(&all);
        let updates = |m: &Message<'_>| (m.object, m.opcode) == request::UPDATE_PORT;
        said.retain(updates);
        assert_eq!(said.len(), 1);
        let arguments = &mut said[0].arguments;
        let head = [(); 4].map(|()| arguments.int().unwrap());
        (0..head[3])
            .map(|_| {
                let value = arguments.value().unwrap();
                (value.object().unwrap().id, parameter::agreed(value).ok())
            })
            .collect()
    }

    /// A viewer agrees to `layouts`.
    fn agree(&mut self, layouts: Layouts<'_>) -> Vec<Effect> {
        let picture = self.stream.picture;
        self.tell((object::NODE, 7), |w| {
            port_head(w);
            w.id(id::FORMAT);
            w.int(0);
            parameter::offer(w, picture, layouts);
        })
    }
}

fn messages(mut bytes: &[u8]) -> Vec<Message<'_>> {
    let mut all = Vec::new();
    while let Some(length) = message::length(bytes).unwrap() {
        let (one, rest) = bytes.split_at(length);
        all.push(message::parse(one).unwrap());
        bytes = rest;
    }
    all
}

fn ints(w: &mut Writer, values: &[i32]) {
    values.iter().for_each(|&v| w.int(v));
}

fn port_head(w: &mut Writer) {
    w.int(1);
    w.int(0);
}

fn ids(parameters: &[(u32, Option<Agreed>)]) -> Vec<u32> {
    parameters.iter().map(|p| p.0).collect()
}

/// Four dmabufs.
const LIKE: Buffers = Buffers {
    count: Count {
        usual: 4,
        least: 3,
        most: 8,
    },
    planes: 1,
    plain: None,
};

#[test]
fn a_stream_introduces_itself_and_offers_its_formats() {
    let mut talk = Talk::new();
    let first = talk.out.clone();
    let expected = [
        request::HELLO,
        request::PROPERTIES,
        request::CREATE,
        request::UPDATE,
        request::UPDATE_PORT,
        request::ACTIVE,
    ];
    assert_eq!(talk.said(), expected);
    talk.out = first;
    let port = talk.port();
    assert_eq!(ids(&port), [3, 3, 7, 7]);
    let memory = |at: usize| port[at].1.clone().unwrap().memory;
    assert_eq!(memory(0), Memory::Open(TILED.to_vec()));
    assert_eq!(memory(1), Memory::Plain);
}

#[test]
fn a_layout_is_settled_then_agreed_on_then_described() {
    let mut talk = Talk::new();
    talk.said();
    let effects = talk.agree(Layouts::Any(&TILED[1..]));
    assert_eq!(effects, [Effect::Choose(vec![TILED[1]])]);
    assert_eq!(talk.said(), []);

    talk.stream.settle(Some(TILED[1]), &mut talk.out);
    let port = talk.port();
    assert_eq!(port[0].1.clone().unwrap().memory, Memory::Dmabuf(TILED[1]));

    let effects = talk.agree(Layouts::One(TILED[1]));
    let [Effect::Agreed(agreed)] = &effects[..] else {
        panic!("{effects:?}");
    };
    assert_eq!(agreed.memory, Memory::Dmabuf(TILED[1]));

    talk.stream.describe(LIKE, &mut talk.out);
    assert_eq!(ids(&talk.port()), [3, 3, 3, 7, 7, 4, 5, 6, 6]);
}

/// Of each parameter in the last port update, whether it is said to be news
/// compared with `before`; and what to compare the next with.
fn news(talk: &mut Talk, before: &mut Vec<(u32, i32)>) -> Vec<u32> {
    let all = std::mem::take(&mut talk.out);
    let mut said = messages(&all);
    said.retain(|m| (m.object, m.opcode) == request::UPDATE_PORT);
    let arguments = &mut said.last_mut().unwrap().arguments;
    let head = [(); 4].map(|()| arguments.int().unwrap());
    for _ in 0..head[3] {
        arguments.value().unwrap();
    }
    let mut info = arguments.structure().unwrap();
    let _ = (info.long(), info.long());
    let rate_and_properties = [(); 3].map(|()| info.int().unwrap());
    for _ in 0..rate_and_properties[2] * 2 {
        info.value().unwrap();
    }
    let known = info.int().unwrap();
    let now: Vec<(u32, i32)> = (0..known)
        .map(|_| (info.id().unwrap(), info.int().unwrap()))
        .collect();
    let changed = now.iter().filter(|one| !before.contains(one));
    let changed = changed.map(|one| one.0).collect();
    *before = now;
    changed
}

#[test]
fn only_what_changed_is_said_to_be_news() {
    // The server negotiates anew when the offers are.
    let mut talk = Talk::new();
    let mut before = Vec::new();
    news(&mut talk, &mut before);

    talk.agree(Layouts::Any(&TILED));
    talk.stream.settle(Some(TILED[0]), &mut talk.out);
    assert_eq!(news(&mut talk, &mut before), [id::OFFERED, id::FORMAT]);
    talk.agree(Layouts::One(TILED[0]));
    talk.stream.describe(LIKE, &mut talk.out);
    let agreed = [id::FORMAT, id::BUFFERS, id::META];
    assert_eq!(news(&mut talk, &mut before), agreed);
    talk.agree(Layouts::One(TILED[0]));
    talk.stream.describe(LIKE, &mut talk.out);
    assert_eq!(news(&mut talk, &mut before), agreed);
}

#[test]
fn without_a_layout_of_ours_only_shared_memory_is_offered() {
    let mut talk = Talk::new();
    talk.said();
    talk.stream.settle(None, &mut talk.out);
    let port = talk.port();
    assert_eq!(ids(&port), [3, 7, 7]);
    assert_eq!(port[0].1.clone().unwrap().memory, Memory::Plain);
}

#[test]
fn a_format_taken_back_takes_the_buffers_with_it() {
    let mut talk = Talk::new();
    talk.agree(Layouts::Plain);
    talk.stream.describe(LIKE, &mut talk.out);
    talk.said();
    let effects = talk.tell((object::NODE, 7), |w| {
        port_head(w);
        w.id(id::FORMAT);
        w.int(0);
        w.none();
    });
    assert_eq!(effects, [Effect::Unset]);
    assert_eq!(ids(&talk.port()), [3, 3, 7, 7]);
}

#[test]
fn a_ping_is_answered_with_the_same_numbers() {
    let mut talk = Talk::new();
    talk.said();
    talk.tell((object::CORE, 2), |w| {
        w.int(0);
        w.int(77);
    });
    let out = talk.out.clone();
    let mut said = messages(&out);
    assert_eq!((said[0].object, said[0].opcode), request::PONG);
    assert_eq!(said[0].arguments.int(), Ok(0));
    assert_eq!(said[0].arguments.int(), Ok(77));
}

#[test]
fn only_our_node_gives_the_stream_its_name() {
    let mut talk = Talk::new();
    let mut bound = |object: u32| {
        talk.tell((object::CORE, 5), |w| {
            w.int(object as i32);
            w.int(63);
        })
    };
    assert_eq!(bound(object::CLIENT), []);
    assert_eq!(bound(object::NODE), [Effect::Named(63)]);
}

#[test]
fn starting_and_stopping_is_passed_on() {
    let mut talk = Talk::new();
    let mut command = |number| talk.tell((object::NODE, 4), |w| w.object(0x30002, number, |_| {}));
    assert_eq!(command(START), [Effect::Run(true)]);
    assert_eq!(command(PAUSE), [Effect::Run(false)]);
    assert_eq!(command(SUSPEND), [Effect::Run(false)]);
    assert_eq!(command(9), []);
}

#[test]
fn the_driver_s_record_is_passed_on() {
    let mut talk = Talk::new();
    let mut told = |id, memory| {
        talk.tell((object::NODE, 2), |w| {
            w.id(id);
            ints(w, &[memory, 560, 1688]);
        })
    };
    let area = Area {
        memory: 4,
        offset: 560,
        size: 1688,
    };
    assert_eq!(told(parameter::POSITION, 4), [Effect::Driver(Some(area))]);
    assert_eq!(told(parameter::POSITION, -1), [Effect::Driver(None)]);
    assert_eq!(told(3, 4), []);
}

fn use_buffers(w: &mut Writer, ours: bool) {
    port_head(w);
    ints(w, &[5, ours.into(), 1, 3, 0, 256, 0, 1]);
    w.id(3);
    ints(w, &[0; 4]);
}

#[test]
fn accepts_buffers_we_bring_the_memory_of() {
    let mut talk = Talk::new();
    let effects = talk.tell((object::NODE, 8), |w| use_buffers(w, true));
    assert!(matches!(&effects[..], [Effect::Buffers { mix: 5, buffers }] if buffers.len() == 1));
    talk.said();
    let plane = Plane {
        kind: 3,
        descriptor: 0,
        offset: 0,
        size: 0,
    };
    talk.stream.hand_over(5, &[vec![plane]], 1, &mut talk.out);
    let out = talk.out.clone();
    assert_eq!(messages(&out)[0].descriptors, 1);
}

#[test]
fn rejects_buffers_of_another_s_memory() {
    let mut talk = Talk::new();
    let told = talk.try_tell((object::NODE, 8), |w| use_buffers(w, false));
    assert!(told.is_err());
}

#[test]
fn a_viewer_that_leaves_has_no_exchange_any_more() {
    let mut talk = Talk::new();
    let effects = talk.tell((object::NODE, 11), |w| {
        port_head(w);
        ints(w, &[5, -1]);
        w.structure(|w| w.int(0));
    });
    let (mix, double, area) = (5, false, None);
    assert_eq!(effects, [Effect::Exchange { mix, double, area }]);
}

#[test]
fn an_agreed_format_is_kept_as_it_was_said() {
    let mut talk = Talk::new();
    talk.agree(Layouts::One(TILED[0]));
    let kept = talk.stream.format.clone().unwrap();
    let value = Reader::new(&kept).value().unwrap();
    let agreed = parameter::agreed(value).unwrap();
    assert_eq!(agreed.memory, Memory::Dmabuf(TILED[0]));
}

#[test]
fn only_a_new_shape_is_offered_again() {
    let mut talk = Talk::new();
    talk.said();
    let mut picture = talk.stream.picture;
    talk.stream.reshape(picture, &mut talk.out);
    assert_eq!(talk.said(), []);
    picture.width = 1920;
    talk.stream.reshape(picture, &mut talk.out);
    assert_eq!(talk.port()[0].1.clone().unwrap().width, 1920);
}
