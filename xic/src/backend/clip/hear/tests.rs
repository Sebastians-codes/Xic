//! Against the sound server that runs, with tones of our own so quiet that
//! nobody hears them.

use std::fs;
use std::process::{Command, Stdio};
use std::time::Instant;

use super::*;
use crate::backend::child::Child;
use crate::backend::pipewire::connect;
use crate::scratch::Scratch;

/// How loud the tones are, of 32767.
const LEVEL: f32 = 200.0;

fn until<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(found) = found() {
            return found;
        }
        assert!(Instant::now() < end, "{what} did not happen");
        std::thread::yield_now();
    }
}

/// Plays a tone under `name`, both sides alike, until dropped.
fn play(dir: &Scratch, name: &str, hertz: f32) -> Child {
    let file = dir.join(name);
    let wave = |n: usize| (n as f32 * hertz * std::f32::consts::TAU / 48_000.0).sin();
    let samples = (0..48_000 * 5).map(|n| (wave(n) * LEVEL) as i16);
    let bytes: Vec<u8> = samples
        .flat_map(|s| [s, s])
        .flat_map(i16::to_le_bytes)
        .collect();
    fs::write(&file, bytes).unwrap();
    let named = format!("{{ node.name={name} application.name={name} }}");
    let mut command = Command::new("pw-play");
    command.args(["--raw", "-P", &named]).arg(file);
    command.stdin(Stdio::null()).stdout(Stdio::null());
    Child::spawn(command).unwrap()
}

/// How often the left side goes from below to above nothing in a second.
fn pitch(frames: &[clip::sound::Frame], rate: u32) -> f32 {
    let rises = frames.windows(2).filter(|w| w[0][0] < 0 && w[1][0] >= 0);
    rises.count() as f32 * rate as f32 / frames.len() as f32
}

#[test]
fn each_program_is_on_its_own_track_without_a_gap() {
    let dir = Scratch::beside_the_tests("sound");
    let playing = [
        play(&dir, "xic-game", 440.0),
        play(&dir, "xic-chat", 1000.0),
    ];
    let game = Game {
        app_id: String::new(),
        process: Some(playing[0].id()),
    };
    let socket = connect().unwrap();
    let which = Which {
        all: true,
        microphone: false,
        anew: false,
    };
    let hearing = Hearing::begin(socket, game, Some("A game"), which, 5).unwrap();
    let length = Duration::from_millis(500);
    let now = crate::backend::cpu_time::monotonic;
    let start = now() + Duration::from_millis(600);
    let ready = || now() > start + length + Duration::from_millis(200);
    until("a while", || ready().then_some(()));
    let (rate, heard) = hearing.cut(start, length);
    // Others may play too.
    for (name, hertz) in [("A game", 440.0), ("Xic-chat", 1000.0)] {
        let track = heard.iter().find(|h| h.name == name);
        let track = track.unwrap_or_else(|| panic!("{name} is not heard"));
        let pitch = pitch(&track.frames, rate);
        assert!((pitch - hertz).abs() < 5.0, "{}: {pitch} Hz", track.name);
        // A turn that was missed, or came twice, is a step in the wave.
        let steepest = LEVEL * std::f32::consts::TAU * hertz / rate as f32;
        let steps = track.frames.windows(2);
        let most = steps.map(|w| (i32::from(w[1][0]) - i32::from(w[0][0])).abs());
        let most = most.max().unwrap() as f32;
        assert!(
            most < steepest * 1.6 + 2.0,
            "{}: {most} {steepest}",
            track.name
        );
    }
}
