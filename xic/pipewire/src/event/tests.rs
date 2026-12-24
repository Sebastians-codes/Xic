use super::*;
use crate::pod::Writer;

fn arguments(fill: impl FnOnce(&mut Writer)) -> Vec<u8> {
    let mut writer = Writer::default();
    fill(&mut writer);
    writer.into_bytes()
}

fn ints(w: &mut Writer, values: &[i32]) {
    values.iter().for_each(|&v| w.int(v));
}

#[test]
fn the_cores_messages_are_read() {
    let parse = |opcode, bytes: &[u8]| format!("{:?}", Core::parse(opcode, Reader::new(bytes)));
    let two = arguments(|w| ints(w, &[4, 77]));
    assert_eq!(parse(1, &two), "Ok(Done { sequence: 77 })");
    assert_eq!(parse(2, &two), "Ok(Ping { id: 4, sequence: 77 })");
    assert_eq!(parse(5, &two), "Ok(Bound { id: 4, global: 77 })");
    assert_eq!(parse(8, &two), "Ok(Bound { id: 4, global: 77 })");
    assert_eq!(parse(7, &two), "Ok(RemoveMemory { id: 4 })");
    assert_eq!(parse(0, &two), "Ok(Other)");
    let memory = arguments(|w| {
        w.int(3);
        w.id(2);
        w.descriptor(0);
        w.int(3);
    });
    let read = Core::parse(6, Reader::new(&memory));
    let (id, kind, descriptor) = (3, 2, 0);
    assert_eq!(
        read,
        Ok(Core::AddMemory {
            id,
            kind,
            descriptor
        })
    );
    let error = arguments(|w| {
        ints(w, &[2, 9, -22]);
        w.string("no");
    });
    let read = Core::parse(3, Reader::new(&error));
    let (id, result, text) = (2, -22, "no");
    assert_eq!(read, Ok(Core::Error { id, result, text }));
}

#[test]
fn a_node_told_of_its_record_knows_both_signals() {
    let bytes = arguments(|w| {
        w.descriptor(1);
        w.descriptor(0);
        ints(w, &[5, 128, 2312]);
    });
    let area = Some(Area {
        memory: 5,
        offset: 128,
        size: 2312,
    });
    let (start, done) = (1, 0);
    let read = Node::parse(0, Reader::new(&bytes));
    assert_eq!(read, Ok(Node::Transport { start, done, area }));
}

fn use_buffers(count: i32, metas: i32) -> Vec<u8> {
    arguments(|w| {
        ints(w, &[1, 0, 6, 1, count]);
        for memory in 0..count.min(2) {
            ints(w, &[memory, 64, 256, metas]);
            for _ in 0..metas {
                w.id(1);
                w.int(32);
            }
            w.int(1);
            w.id(3);
            ints(w, &[0, 0, 0, 0]);
        }
    })
}

#[test]
fn accepts_buffers_with_their_metadata() {
    let bytes = use_buffers(2, 1);
    let buffer = |memory| Buffer {
        area: Area {
            memory,
            offset: 64,
            size: 256,
        },
        metas: vec![(1, 32)],
        planes: vec![Held {
            kind: 3,
            at: 0,
            offset: 0,
            size: 0,
        }],
    };
    let read = Node::parse(8, Reader::new(&bytes));
    let expected = Node::UseBuffers {
        mix: 6,
        ours: true,
        buffers: vec![buffer(0), buffer(1)],
    };
    assert_eq!(read, Ok(expected));
}

#[test]
fn rejects_more_buffers_or_parts_than_there_can_be() {
    assert!(Node::parse(8, Reader::new(&use_buffers(65, 1))).is_err());
    assert!(Node::parse(8, Reader::new(&use_buffers(1, 17))).is_err());
}

#[test]
fn rejects_a_port_we_do_not_have() {
    let bytes = arguments(|w| {
        ints(w, &[0, 0, 6]);
        w.id(1);
        ints(w, &[1, 0, 8]);
    });
    assert!(Node::parse(9, Reader::new(&bytes)).is_err());
}

#[test]
fn accepts_every_port_of_a_node_that_has_two_and_no_third() {
    let ports = Ports { way: 0, count: 2 };
    let parse = |port| {
        let bytes = arguments(|w| ints(w, &[0, port, 6, 40]));
        Node::parse_of(ports, 11, Reader::new(&bytes)).map(|found| found.0)
    };
    assert_eq!((parse(0), parse(1)), (Ok(0), Ok(1)));
    assert!(parse(2).is_err() && parse(-1).is_err());
}

#[test]
fn what_is_taken_away_names_no_memory() {
    let bytes = arguments(|w| {
        ints(w, &[1, 0, 6]);
        w.id(1);
        ints(w, &[-1, 0, 0]);
    });
    let (mix, id, area) = (6, 1, None);
    let read = Node::parse(9, Reader::new(&bytes));
    assert_eq!(read, Ok(Node::PortArea { mix, id, area }));
    let bytes = arguments(|w| {
        w.int(40);
        w.descriptor(-1);
        ints(w, &[-1, 0, 0]);
    });
    let (node, signal) = (40, None);
    let read = Node::parse(10, Reader::new(&bytes));
    assert_eq!(read, Ok(Node::Activation { node, signal, area }));
}

#[test]
fn a_parameter_unset_has_no_value() {
    let head = |w: &mut Writer| {
        ints(w, &[1, 0]);
        w.id(4);
        w.int(0);
    };
    let unset = arguments(|w| {
        head(w);
        w.none();
    });
    let (id, value) = (4, None);
    let read = Node::parse(7, Reader::new(&unset));
    assert_eq!(read, Ok(Node::PortParameter { id, value }));
    let set = arguments(|w| {
        head(w);
        w.object(0x40003, 4, |_| {});
    });
    let read = Node::parse(7, Reader::new(&set));
    assert!(matches!(
        read,
        Ok(Node::PortParameter { value: Some(_), .. })
    ));
}

#[test]
fn a_command_is_the_id_of_its_object() {
    let start = arguments(|w| w.object(0x30002, 2, |_| {}));
    assert_eq!(Node::parse(4, Reader::new(&start)), Ok(Node::Command(2)));
}

#[test]
fn nonsense_never_panics() {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let good = use_buffers(2, 1);
    for round in 0..40_000usize {
        let mut bytes = good.clone();
        for _ in 0..3 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let at = seed as usize % bytes.len();
            bytes[at] = (seed >> 32) as u8;
        }
        let end = round % (bytes.len() + 1);
        for opcode in 0..12 {
            let _ = Node::parse(opcode, Reader::new(&bytes[..end]));
            let _ = Core::parse(opcode, Reader::new(&bytes));
        }
    }
}
