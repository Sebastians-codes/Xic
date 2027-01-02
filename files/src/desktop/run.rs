//! Starting programs. Arguments go as they are, never through a shell.

use super::Dirs;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A program to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cmd {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub cwd: Option<PathBuf>,
}

/// Starts `cmd` and lets it go: it gets no input, prints nowhere and, where `setsid`
/// is there, is in a session of its own, so it outlives our window.
pub fn detached(dirs: &Dirs, cmd: &Cmd) -> io::Result<()> {
    spawn(dirs, cmd, None)
}

/// [`detached`], and `failed` hears of a program that ends badly as soon as it was started:
/// a terminal that could not make its window.
pub fn watched(
    dirs: &Dirs,
    cmd: &Cmd,
    failed: impl FnOnce(String) + Send + 'static,
) -> io::Result<()> {
    followed(dirs, cmd, |ended| {
        if let Err(said) = ended {
            failed(said);
        }
    })
}

/// [`watched`], and `ended` also hears of one that ends well as soon as it was started.
pub fn followed(
    dirs: &Dirs,
    cmd: &Cmd,
    ended: impl FnOnce(Result<(), String>) + Send + 'static,
) -> io::Result<()> {
    spawn(dirs, cmd, Some(Box::new(ended)))
}

/// Ending later than this is a window that was there and is gone.
const STARTING: Duration = Duration::from_secs(5);

type Ended = Box<dyn FnOnce(Result<(), String>) + Send>;

fn spawn(dirs: &Dirs, cmd: &Cmd, heard: Option<Ended>) -> io::Result<()> {
    let program = dirs.which(&cmd.program).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} is not installed", cmd.program.display()),
        )
    })?;
    let setsid = dirs.which("setsid");
    let mut command = match &setsid {
        Some(setsid) => {
            let mut c = Command::new(setsid);
            c.arg("-f");
            if heard.is_some() {
                // setsid then answers with how the program ended
                c.arg("-w");
            }
            // a terminal ends all that was started in it when its tab closes: a
            // scope of its own keeps the program
            let scope = dirs.which("systemd-run").and_then(|p| scope(&[p.into()]));
            if let Some(scope) = scope {
                c.args(scope);
            }
            c.arg(&program);
            c
        }
        None => Command::new(&program),
    };
    command.args(&cmd.args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(cwd) = &cmd.cwd {
        command.current_dir(cwd);
    }
    let mut child = command.spawn()?;
    // waited for on a thread of its own, so none is left a zombie
    let started = Instant::now();
    std::thread::spawn(move || {
        let ended = child.wait();
        if let Some(heard) = heard
            && let Ok(ended) = ended
            && started.elapsed() < STARTING
        {
            let name = program.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let failed = || format!("{name} failed ({ended})");
            heard(ended.success().then_some(()).ok_or_else(failed));
        }
    });
    Ok(())
}

/// The words that start a program in a scope of its own with its arguments left as
/// they are; `None` where that can't be done, as without a user's service manager.
/// Tried first: a program that was never started must not pass for started.
fn scope(systemd_run: &[OsString]) -> Option<Vec<OsString>> {
    // the option came with the expanding of `$` in a scope's arguments: one that
    // does not know it does not expand either
    [Some("--expand-environment=no"), None].into_iter().find_map(|literal| {
        let mut words = systemd_run.to_vec();
        words.extend(["--user", "--scope", "--quiet", "--collect"].map(OsString::from));
        words.extend(literal.map(OsString::from));
        words.push(OsStr::new("--").into());
        let tried = Command::new(&words[0])
            .args(&words[1..])
            .arg("true")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        tried.is_ok_and(|s| s.success()).then_some(words)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::test::Folder;

    fn options(script: &str) -> Option<Vec<String>> {
        let f = Folder::new();
        let script = f.write("systemd-run.sh", script);
        let words = scope(&["/bin/sh".into(), script.into()])?;
        Some(words[2..].iter().map(|w| w.to_string_lossy().into_owned()).collect())
    }

    #[test]
    fn a_scope_leaves_arguments_alone_or_is_not_used() {
        let new = options("").unwrap();
        assert!(new.contains(&"--expand-environment=no".into()));
        let old = options("case \"$*\" in *expand*) exit 1;; esac").unwrap();
        assert_eq!(old, ["--user", "--scope", "--quiet", "--collect", "--"]);
        assert_eq!(options("exit 1"), None);
    }
}
