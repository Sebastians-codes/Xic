//! Starting programs: they get xic's socket and the session's environment,
//! and are left to run on their own.

use std::io;
use std::process::{Command, Stdio};

use super::child::Child;

/// What a program is started with.
#[derive(Debug)]
pub enum Spawner {
    /// Really runs it.
    Run,
    /// Keeps what would have been run: for tests and replays.
    Keep(Vec<Command>),
}

impl Spawner {
    pub fn kept(&self) -> &[Command] {
        match self {
            Spawner::Run => &[],
            Spawner::Keep(kept) => kept,
        }
    }

    /// Runs `command` detached: through a shell that backgrounds it and
    /// exits at once, so that the program is never our child. The shell is,
    /// and is returned for collecting once it has ended.
    pub fn start(
        &mut self,
        argv: &[&str],
        prepare: impl FnOnce(&mut Command),
    ) -> io::Result<Option<Child>> {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "\"$@\" </dev/null >/dev/null 2>&1 &", "sh"]);
        command.args(argv).stdin(Stdio::null());
        prepare(&mut command);
        match self {
            Spawner::Run => Child::spawn(command).map(Some),
            Spawner::Keep(kept) => {
                kept.push(command);
                Ok(None)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_command_carries_what_would_run() {
        let mut spawner = Spawner::Keep(Vec::new());
        spawner
            .start(&["foot", "-a"], |c| {
                c.env("X", "1");
            })
            .unwrap();
        let [command] = spawner.kept() else {
            panic!("one command");
        };
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args[3..], ["foot", "-a"]);
        assert!(command.get_envs().any(|(k, v)| k == "X" && v.is_some()));
    }

    #[test]
    fn a_started_program_runs_on_its_own_with_its_environment() {
        let name = format!("spawned-{}", std::process::id());
        let path = std::env::current_exe().unwrap().with_extension(name);
        let _ = std::fs::remove_file(&path);
        let script = "echo \"$MARK\" > \"$0.part\" && mv \"$0.part\" \"$0\"";
        let target = path.to_str().unwrap();
        let shell = Spawner::Run
            .start(&["sh", "-c", script, target], |c| {
                c.env("MARK", "here");
            })
            .unwrap()
            .expect("a shell to collect");
        assert!(shell.reap().unwrap().success());
        let start = std::time::Instant::now();
        while !path.exists() {
            assert!(start.elapsed().as_secs() < 2, "never ran");
            std::thread::yield_now();
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "here\n");
        std::fs::remove_file(path).unwrap();
    }
}
