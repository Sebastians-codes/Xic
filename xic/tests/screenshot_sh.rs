//! What Print runs, with stand-ins for the programs it uses.

#[path = "../src/scratch.rs"]
mod scratch;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use scratch::Scratch;
use xic::config;
use xic::input::bindings::Spawn;

fn stand_in(folder: &Path, name: &str, does: &str) {
    let path = folder.join(name);
    fs::write(&path, format!("#!/bin/sh\n{does}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Runs the bind; what the stand-ins noted, and the pictures saved.
fn run(spawn: Spawn, slurp: &str, copy: &str) -> (String, Vec<String>) {
    let dir = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), "print");
    let note = r#"echo "$(basename "$0") on $WAYLAND_DISPLAY: $*" >>"$HOME/notes""#;
    stand_in(&dir, "slurp", &format!("{note}\n{slurp}"));
    let last = r#"for f; do :; done; printf picture >"$f""#;
    stand_in(&dir, "grim", &format!("{note}\n{last}"));
    stand_in(
        &dir,
        "wl-copy",
        &format!("{note}\ncat >\"$HOME/copied\"\n{copy}"),
    );
    stand_in(&dir, "notify-send", note);
    let path = format!("{}:/usr/bin:/bin", dir.display());
    // Bounded: nothing here waits, and if it did the test fails.
    let done = Command::new("timeout")
        .arg("2")
        .args(config::command(spawn))
        .env_clear()
        .envs([("PATH", path.as_str()), ("WAYLAND_DISPLAY", "public")])
        .env("HOME", &*dir)
        .env(config::CAPTURE_VARIABLE, "capture")
        .status();
    assert_ne!(done.unwrap().code(), Some(124), "it hung");
    let saved = fs::read_dir(dir.join("Pictures/Screenshots")).unwrap();
    let saved = saved.map(|f| fs::read_to_string(f.unwrap().path()).unwrap());
    let saved: Vec<String> = saved.collect();
    if let Ok(copied) = fs::read_to_string(dir.join("copied")) {
        assert_eq!(saved, [copied], "what was copied is what was saved");
    }
    let notes = fs::read_to_string(dir.join("notes")).unwrap_or_default();
    (notes, saved)
}

#[test]
fn print_saves_what_was_dragged_round_and_copies_it() {
    let (notes, saved) = run(Spawn::Screenshot, "echo 1,2 3x4", "");
    assert_eq!(saved, ["picture"]);
    assert!(notes.contains("grim on capture: -g 1,2 3x4"), "{notes}");
    // Not on the public socket: there it would open a window for the focus.
    let copied = "wl-copy on capture: --type image/png";
    assert!(notes.contains(copied), "{notes}");
    assert!(notes.contains("Screenshot copied"), "{notes}");
}

#[test]
fn shift_print_copies_the_whole_screen() {
    let (notes, saved) = run(Spawn::ScreenshotScreen, "exit 1", "");
    assert_eq!(saved, ["picture"]);
    assert!(
        notes.contains("wl-copy") && !notes.contains("slurp"),
        "{notes}"
    );
}

#[test]
fn a_picture_that_cannot_be_copied_is_saved_and_not_called_copied() {
    let (notes, saved) = run(Spawn::ScreenshotScreen, "", "exit 1");
    assert_eq!(saved, ["picture"]);
    assert!(notes.contains("notify-send"), "{notes}");
    assert!(!notes.contains("copied"), "{notes}");
}

#[test]
fn a_choice_given_up_leaves_the_clipboard_alone() {
    let (notes, saved) = run(Spawn::Screenshot, "exit 1", "");
    assert!(saved.is_empty() && !notes.contains("wl-copy"), "{notes}");
}
