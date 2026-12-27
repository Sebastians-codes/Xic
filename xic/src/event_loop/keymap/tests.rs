use std::time::Instant;

use super::*;
use crate::event_loop::Input;
use crate::event_loop::hardware::Hardware;
use crate::input::keyboard::{Action, MOD3, MOD5};
use crate::input::layouts::{Caps, Layouts};
use crate::scratch::Scratch;
use crate::server::Settings;

const LIMIT: Duration = Duration::from_secs(2);

/// Reads keyboards, of which there are none, and has this script for the
/// compiler. The scratch directory is the script's own.
fn typing(script: &str) -> (Scratch, EventLoop) {
    let dir = Scratch::beside_the_tests("keymap");
    let path = dir.join("compiler");
    std::fs::write(&path, format!("cd '{}'\n{script}\n", dir.display())).unwrap();
    // One with a comment at its end, to tell it by its size.
    std::fs::write(dir.join("made"), format!("{}// made\n", keymap::KEYMAP)).unwrap();
    let mut event_loop = EventLoop::headless(Settings::default());
    event_loop.use_hardware(Hardware::new(None, None));
    event_loop.start_input(&dir).unwrap();
    let path: &str = path.to_str().unwrap().to_owned().leak();
    event_loop.keymaps.compiler = vec!["/bin/sh", path].leak();
    (dir, event_loop)
}

fn set(event_loop: &mut EventLoop, key: &str, value: &str) {
    event_loop.input(Input::Set {
        key: key.into(),
        value: value.into(),
    });
    event_loop.turn(Some(Duration::ZERO)).unwrap();
}

/// Until the compiler has ended and been heard.
fn wait(event_loop: &mut EventLoop) {
    let start = Instant::now();
    while event_loop.keymaps.underway.is_some() {
        event_loop.turn(Some(Duration::from_millis(10))).unwrap();
        assert!(start.elapsed() < LIMIT, "never ended");
    }
}

/// The bytes of the keymap clients are given.
fn given(event_loop: &EventLoop) -> usize {
    let keymap = event_loop.server().shared.keymap.as_ref();
    keymap.map_or(0, |k| k.1 as usize)
}

const EMBEDDED: usize = keymap::KEYMAP.len() + 1;
const MADE: usize = EMBEDDED + "// made\n".len();

/// What the user was told, the last words of each notification.
fn told(event_loop: &EventLoop) -> Vec<String> {
    let last = |c: &std::process::Command| c.get_args().last()?.to_str().map(str::to_owned);
    event_loop.spawned().iter().filter_map(last).collect()
}

#[test]
fn a_session_starts_with_the_embedded_keymap_and_compiles_nothing() {
    let (dir, mut event_loop) = typing("touch ran; cat made");
    set(&mut event_loop, "keyboard-layouts", "us,se");
    set(&mut event_loop, "caps-lock", "escape");
    assert!(event_loop.keymaps.underway.is_none());
    assert_eq!(given(&event_loop), EMBEDDED);
    assert!(!dir.join("ran").exists());
}

#[test]
fn another_choice_is_compiled_and_given_to_clients_and_the_first_needs_no_compiler() {
    let (dir, mut event_loop) = typing("echo \"$@\" >told; cat made");
    set(&mut event_loop, "keyboard-layouts", "us(dvorak),de");
    wait(&mut event_loop);
    assert_eq!(given(&event_loop), MADE);
    let told_it = std::fs::read_to_string(dir.join("told")).unwrap();
    assert!(
        told_it.contains("--layout us,de --variant dvorak,"),
        "{told_it}"
    );
    assert_eq!(told(&event_loop), [""; 0]);
    set(&mut event_loop, "keyboard-layouts", "us,se");
    assert!(event_loop.keymaps.underway.is_none());
    assert_eq!(given(&event_loop), EMBEDDED);
}

#[test]
fn a_newer_choice_takes_the_place_of_one_still_being_compiled() {
    let (_dir, mut event_loop) = typing("[ \"$6\" = de ] || kill -STOP $$; cat made");
    set(&mut event_loop, "keyboard-layouts", "fr");
    assert!(event_loop.keymaps.underway.is_some());
    set(&mut event_loop, "keyboard-layouts", "de");
    wait(&mut event_loop);
    assert_eq!(event_loop.keymaps.used.layouts.to_string(), "de");
    // Nor is one waited for that is no longer wanted.
    set(&mut event_loop, "keyboard-layouts", "fr");
    set(&mut event_loop, "keyboard-layouts", "de");
    assert!(event_loop.keymaps.underway.is_none());
    assert_eq!(given(&event_loop), MADE);
    assert_eq!(told(&event_loop), [""; 0]);
}

#[test]
fn the_keymap_in_use_stays_when_none_comes_and_the_user_is_told() {
    for script in [
        "cat made; exit 1",
        "echo no keymap",
        "yes",
        "printf '\\377'",
    ] {
        let (_dir, mut event_loop) = typing(script);
        set(&mut event_loop, "keyboard-layouts", "de");
        wait(&mut event_loop);
        assert_eq!(given(&event_loop), EMBEDDED, "{script}");
        assert_eq!(event_loop.keymaps.used, Chosen::default(), "{script}");
        let [why] = &told(&event_loop)[..] else {
            panic!("{script}");
        };
        assert!(why.contains("de"), "{why}");
    }
}

#[test]
fn a_compiler_that_hangs_is_given_up_and_one_that_is_missing_named() {
    let (_dir, mut event_loop) = typing("kill -STOP $$");
    set(&mut event_loop, "caps-lock", "ctrl");
    assert_eq!(event_loop.sleep_limit(), Some(PATIENCE));
    event_loop.advance(PATIENCE);
    event_loop.turn(Some(Duration::ZERO)).unwrap();
    assert!(event_loop.keymaps.underway.is_none());
    assert_eq!(event_loop.sleep_limit(), None);
    assert_eq!(told(&event_loop).len(), 1);
    event_loop.keymaps.compiler = &["/nonexistent/xkbcli"];
    // Set again, it is tried again.
    set(&mut event_loop, "caps-lock", "ctrl");
    let why = told(&event_loop).pop().unwrap();
    assert!(why.contains("not installed"), "{why}");
    assert_eq!(given(&event_loop), EMBEDDED);
}

#[test]
fn a_host_s_keyboard_keeps_the_host_s_keymap() {
    let mut event_loop = EventLoop::headless(Settings::default());
    set(&mut event_loop, "keyboard-layouts", "de");
    assert!(event_loop.keymaps.underway.is_none());
    assert_eq!(given(&event_loop), 0);
    assert_eq!(told(&event_loop), [""; 0]);
}

/// The system's own compiler, whose text [`keymap::modifiers`] has to read:
/// Neo has the most modifiers of all layouts.
#[test]
fn what_xkbcli_writes_is_read() {
    let chosen = Chosen {
        layouts: Layouts::parse("us(dvorak),de(neo),lv(apostrophe)").unwrap(),
        caps: Caps::Layout,
    };
    let arguments = chosen.arguments();
    let compiling = Compiling::start(COMPILER, &arguments, keymap::LONGEST);
    let text = compiling
        .expect("xkbcli, of libxkbcommon")
        .finish()
        .unwrap();
    let keys = keymap::modifiers(&text, 3).expect("a keymap");
    // Caps Lock, the key beside Enter and the right Alt; and the apostrophe.
    let does = |code| [0, 1, 2].map(|group| keys.does(code, group, 0));
    let three = Action::Set(MOD5);
    assert_eq!(does(58)[1], three);
    assert_eq!(does(43), [Action::None, three, Action::None]);
    assert_eq!(does(100)[1], Action::Set(MOD3));
    assert_eq!(does(40)[2], Action::Latch(MOD5));
}
