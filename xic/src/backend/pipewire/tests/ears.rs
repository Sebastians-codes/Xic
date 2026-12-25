//! Listening, against the same server: what a program hands over in shared
//! memory is there with the turn, on the pair it was given.

use pipewire::parameter::memory;

use super::*;
use crate::backend::pipewire::Ears;

/// Of the memory the stream shares: a buffer's chunk, its samples, and the
/// place it is handed over at.
const CHUNK: u32 = 0;
const SAMPLES: u32 = 16;
const PLACE: u32 = 128;
const FRAMES: usize = 8;

fn ints(w: &mut Writer, all: &[i32]) {
    all.iter().for_each(|&v| w.int(v));
}

/// A stream linked to port 3, the right side of the second pair.
fn listening() -> (Server, Ears) {
    let (mut server, socket) = Server::alone(1);
    let mut ears = Ears::new(socket, "ears", 2, None).unwrap();
    server.begin();
    server.say((object::NODE, 8), Vec::new(), |w| {
        ints(w, &[0, 3, 9, 0, 1]);
        ints(w, &area(2, CHUNK, 64));
        w.int(0);
        w.int(1);
        w.id(memory::HERE);
        ints(w, &[SAMPLES as i32, 0, 0, FRAMES as i32 * 4]);
    });
    server.say((object::NODE, 9), Vec::new(), |w| {
        ints(w, &[0, 3, 9]);
        w.id(parameter::EXCHANGE);
        ints(w, &area(2, PLACE, 8));
    });
    server.command(2);
    ears.hear(|_, _| None).unwrap();
    let shared = whole(&server.ours, RECORD);
    let clock = CLOCK as usize;
    shared.words().set_long(clock + 72, 5_000_000_000);
    shared.words().set(clock + 80, 1);
    shared.words().set(clock + 84, 48_000);
    shared.words().set_long(clock + 96, FRAMES as u64);
    (server, ears)
}

/// The stream hands over `samples` and the server begins our turn.
fn play(server: &Server, samples: &[f32]) {
    let shared = whole(&server.buffers, 512);
    let words = shared.words();
    for (index, sample) in samples.iter().enumerate() {
        words.set(SAMPLES as usize + index * 4, sample.to_bits());
    }
    words.set(CHUNK as usize + 4, samples.len() as u32 * 4);
    words.set(PLACE as usize + 4, 0);
    words.set(PLACE as usize, 2);
    let ours = whole(&server.ours, RECORD);
    assert!(ours.words().exchange(0, 3, 1), "we were not through");
    signal(&server.start);
}

#[test]
fn what_is_played_is_heard_on_the_port_it_was_linked_to() {
    let (server, mut ears) = listening();
    assert!(ears.turn().unwrap().is_none(), "none has begun");
    let samples = [0.5, -0.25, 1.0, 0.0, 0.125, 0.5, 0.5, -1.0];
    play(&server, &samples);
    let (clock, sides) = ears.turn().unwrap().unwrap();
    assert_eq!((clock.at, clock.frames), (Duration::from_secs(5), FRAMES));
    assert_eq!(sides[3], samples);
    assert!(sides[..3].iter().all(Vec::is_empty));
}

#[test]
fn a_turn_nothing_was_handed_over_in_is_silent_there() {
    let (server, mut ears) = listening();
    play(&server, &[0.5; FRAMES]);
    ears.turn().unwrap().unwrap();
    let ours = whole(&server.ours, RECORD);
    assert!(ours.words().exchange(0, 3, 1));
    signal(&server.start);
    let (_, sides) = ears.turn().unwrap().unwrap();
    assert!(sides[3].is_empty(), "the last buffer is not heard twice");
}

#[test]
fn rejects_samples_in_memory_never_shared() {
    let (mut server, socket) = Server::alone(1);
    let mut ears = Ears::new(socket, "ears", 1, None).unwrap();
    server.say((object::NODE, 8), Vec::new(), |w| {
        ints(w, &[0, 0, 9, 0, 1]);
        ints(w, &area(77, 0, 64));
        w.int(0);
        w.int(1);
        w.id(memory::HERE);
        ints(w, &[16, 0, 0, 32]);
    });
    assert!(ears.hear(|_, _| None).is_err());
}
