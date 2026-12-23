//! The machine's cargo wrapper (`dotfiles/cargo/cargo`) while a game runs:
//! it starts no build beside another, and is as ever once none does. A copy of
//! it is run, with locks of its own and a stand-in for cargo.

use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Says it started, then stays until told to go.
const STAND_IN: &str = "#!/bin/sh
touch \"$STATE/started.$2\"
while [ ! -e \"$STATE/go.$2\" ]; do sleep 0.05; done
";

struct Machine {
    state: PathBuf,
    builds: Vec<Child>,
}

impl Machine {
    fn new(name: &str) -> Machine {
        let state = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("wrapper-{name}"));
        let _ = fs::remove_dir_all(&state);
        fs::create_dir_all(&state).unwrap();
        let wrapper = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dotfiles/cargo/cargo");
        let mut text = fs::read_to_string(wrapper).unwrap();
        let ours = |name: &str| state.join(name).display().to_string();
        for (line, ours) in [
            ("real=/usr/bin/cargo", format!("real={}", ours("stand-in"))),
            ("dir=/home/pmp/.cache/hyq", format!("dir={}", ours("locks"))),
            // However full this machine's memory is just now.
            ("min_free_kb=3000000", "min_free_kb=0".into()),
        ] {
            assert!(text.contains(line), "the wrapper has no line {line}");
            text = text.replace(line, &ours);
        }
        for (name, text) in [("cargo", text.as_str()), ("stand-in", STAND_IN)] {
            fs::write(state.join(name), text).unwrap();
            fs::set_permissions(state.join(name), fs::Permissions::from_mode(0o755)).unwrap();
        }
        Machine {
            state,
            builds: Vec::new(),
        }
    }

    fn build(&mut self, name: &str) {
        let build = Command::new(self.state.join("cargo"))
            .args(["build", name])
            .env_remove("HYQ_CARGO_LOCKED")
            .env("STATE", &self.state)
            .env("XDG_RUNTIME_DIR", &self.state)
            .spawn()
            .unwrap();
        self.builds.push(build);
    }

    /// As xic does while a game is up.
    fn game(&self) -> File {
        let file = File::create(self.state.join("xic-game")).unwrap();
        file.lock().unwrap();
        file
    }

    fn starts(&self, name: &str) -> bool {
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            if self.state.join(format!("started.{name}")).exists() {
                return true;
            }
            sleep(Duration::from_millis(20));
        }
        false
    }

    /// Long enough for a few looks of one that waits.
    fn waits(&self, name: &str) -> bool {
        sleep(Duration::from_millis(1500));
        !self.state.join(format!("started.{name}")).exists()
    }

    fn end(&self, name: &str) {
        File::create(self.state.join(format!("go.{name}"))).unwrap();
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        for name in ["a", "b", "c"] {
            self.end(name);
        }
        for build in &mut self.builds {
            let _ = build.wait();
        }
    }
}

#[test]
fn builds_run_side_by_side_without_a_game() {
    let mut m = Machine::new("free");
    m.build("a");
    m.build("b");
    assert!(m.starts("a") && m.starts("b"));
    // A file nobody holds is what a crashed xic leaves.
    File::create(m.state.join("xic-game")).unwrap();
    m.build("c");
    assert!(m.starts("c"));
}

#[test]
fn a_game_has_one_build_at_a_time_and_its_end_lets_the_rest_go() {
    let mut m = Machine::new("one");
    let game = m.game();
    m.build("a");
    assert!(m.starts("a"));
    m.build("b");
    assert!(m.waits("b"));
    drop(game);
    assert!(m.starts("b"), "beside the first");
}

#[test]
fn builds_running_as_a_game_starts_go_on_and_no_new_one_joins_them() {
    let mut m = Machine::new("joins");
    m.build("a");
    assert!(m.starts("a"));
    m.build("b");
    assert!(m.starts("b"));
    let _game = m.game();
    m.end("a");
    // The first slot is free now; the second build still runs.
    m.build("c");
    assert!(m.waits("c"));
    m.end("b");
    assert!(m.starts("c"));
}
