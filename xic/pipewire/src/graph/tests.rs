use super::*;
use crate::pod::{Reader, Writer};
use crate::registry::Registry;

fn enter(graph: &mut Graph, id: u32, kind: &str, all: &[(&str, &str)]) -> bool {
    with(all, |p| {
        graph.enter(id, &format!("PipeWire:Interface:{kind}"), p)
    })
}

fn with<T>(all: &[(&str, &str)], then: impl FnOnce(&Properties<'_>) -> T) -> T {
    let mut w = Writer::default();
    w.int(0);
    w.int(0);
    w.string("");
    w.int(0);
    w.structure(|w| {
        w.int(all.len() as i32);
        for (key, value) in all {
            w.string(key);
            w.string(value);
        }
    });
    match Registry::parse(0, Reader::new(w.bytes())) {
        Ok(Registry::New { properties, .. }) => then(&properties),
        other => panic!("{other:?}"),
    }
}

fn port(graph: &mut Graph, id: u32, node: &str, way: &str, channel: &str) {
    let index = (id % 10).to_string();
    let all = [
        ("node.id", node),
        ("port.direction", way),
        ("audio.channel", channel),
        ("port.id", &index),
    ];
    enter(graph, id, "Port", &all);
}

/// A game (20), a chat (30), what they are heard on (40), a microphone (50).
fn playing() -> Graph {
    let mut graph = Graph::default();
    let stream = [("media.class", "Stream/Output/Audio"), ("client.id", "9")];
    assert!(enter(&mut graph, 20, "Node", &stream));
    assert!(enter(&mut graph, 30, "Node", &stream));
    let sink = [("media.class", "Audio/Sink"), ("node.name", "speakers")];
    assert!(!enter(&mut graph, 40, "Node", &sink));
    let source = [("media.class", "Audio/Source"), ("node.name", "mic")];
    enter(&mut graph, 50, "Node", &source);
    for node in ["20", "30", "40"] {
        let first = node.parse::<u32>().unwrap() * 10;
        port(&mut graph, first, node, "out", "FL");
        port(&mut graph, first + 1, node, "out", "FR");
    }
    port(&mut graph, 402, "40", "in", "FL");
    port(&mut graph, 500, "50", "out", "MONO");
    graph.chose("default.audio.source", Some("mic"));
    graph
}

fn link(node: u32, port: u32, to: u32) -> Link {
    let from = (node, port);
    Link { from, to }
}

#[test]
fn each_stream_goes_to_its_own_pair_and_one_of_nobody_s_to_none() {
    let mut graph = playing();
    assert_eq!(graph.links(), []);
    graph.assign(20, Some(0));
    let game = [link(20, 200, 0), link(20, 201, 1)];
    assert_eq!(graph.links(), game);
    graph.assign(30, Some(3));
    assert_eq!(graph.links()[2..], [link(30, 300, 6), link(30, 301, 7)]);
    graph.assign(30, None);
    graph.leave(200);
    assert_eq!(graph.links(), game[1..]);
    graph.leave(20);
    assert_eq!(graph.links(), []);
}

#[test]
fn the_microphone_is_heard_on_both_sides_only_if_wanted_and_chosen() {
    let mut graph = playing();
    assert_eq!(graph.links(), []);
    graph.listen(Some(1));
    assert_eq!(graph.links(), [link(50, 500, 2), link(50, 500, 3)]);
    graph.chose("default.audio.source", Some("another"));
    assert_eq!(graph.links(), []);
    // What is heard is never taken twice, from the device as well.
    graph.assign(40, Some(0));
    assert_eq!(graph.links(), []);
}

#[test]
fn a_sound_in_many_channels_is_folded_into_two() {
    let mut graph = playing();
    graph.assign(20, Some(0));
    port(&mut graph, 202, "20", "out", "FC");
    port(&mut graph, 203, "20", "out", "RL");
    let sides: Vec<_> = { graph.links() }.iter().map(|l| (l.from.1, l.to)).collect();
    assert_eq!(sides, [(200, 0), (201, 1), (202, 0), (202, 1), (203, 0)]);
    assert_eq!((graph.gain(200), graph.gain(203)), (1.0, HALF_POWER));
}

#[test]
fn a_stream_is_its_process_s_even_through_another_server() {
    let mut graph = playing();
    enter(&mut graph, 9, "Client", &[("pipewire.sec.pid", "1212")]);
    let own = with(&[("application.process.id", "77")], |p| {
        graph.playing(20, p)
    });
    assert_eq!(own.process, Some(77));
    let named = with(&[("application.name", "a")], |p| graph.playing(20, p));
    assert_eq!((named.process, &*named.names[0]), (Some(1212), "a"));
    graph.leave(9);
    assert_eq!(with(&[], |p| graph.playing(20, p)).process, None);
}

#[test]
fn our_own_ports_are_found_by_their_number() {
    let mut graph = playing();
    port(&mut graph, 700, "70", "in", "FL");
    port(&mut graph, 701, "70", "in", "FR");
    assert_eq!(
        (graph.ours(70, 0), graph.ours(70, 1)),
        (Some(700), Some(701))
    );
    assert_eq!(graph.ours(70, 2), None);
}
