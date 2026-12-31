//! Runs an installed program and takes in what it writes, for as long as anybody wants it.

use std::fmt;
use std::io::{self, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use qxtui::core::Cancel;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::process::{Pid, Resource, Rlimit, prlimit};

/// How often a waiting job looks whether it is still wanted.
pub const LOOK: Duration = Duration::from_millis(20);

/// Why there is nothing to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failed {
    /// This program is not installed.
    Missing(&'static str),
    /// Nobody wants it any more.
    Cancelled,
    /// What is wrong with the file, to be read by a person.
    Because(String),
    /// What came between, which says nothing of the file: it may go well another time.
    Hindered(String),
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failed::Missing(program) => write!(f, "{program} isn't installed"),
            Failed::Cancelled => f.write_str("given up"),
            Failed::Because(why) | Failed::Hindered(why) => f.write_str(why),
        }
    }
}

impl From<io::Error> for Failed {
    fn from(error: io::Error) -> Self {
        Failed::Hindered(error.to_string())
    }
}

/// What a program may take before it is ended: a broken file must not keep a thread or fill
/// the memory.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub time: Duration,
    /// What it writes to its output.
    pub bytes: usize,
    pub memory: u64,
}

/// The memory for a decoder of pictures and videos: an 8K one takes half of it.
pub const MEDIA: u64 = 3 << 30;

impl Default for Limits {
    fn default() -> Self {
        Self { time: Duration::from_secs(20), bytes: 256 << 20, memory: 1 << 30 }
    }
}

/// Lets a program that was just started have no more than `memory` bytes to write to. One that
/// wants more is told there is none, and ends; it leaves no picture of its memory on the disk.
pub fn hold(child: &Child, memory: u64) {
    let most = |most| Rlimit { current: Some(most), maximum: Some(most) };
    for (what, most) in [(Resource::Data, most(memory)), (Resource::Core, most(0))] {
        // one that has ended already needs none
        _ = prlimit(Some(Pid::from_child(child)), what, most);
    }
}

/// Ends the program when it is let go of, however that comes about.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        _ = self.0.kill();
        _ = self.0.wait();
    }
}

/// As [`output`], with `input` for the program to read.
pub fn piped(
    program: &'static str,
    arguments: impl FnOnce(&mut Command),
    input: Arc<[u8]>,
    limits: Limits,
    cancel: &Cancel,
) -> Result<Vec<u8>, Failed> {
    run(program, arguments, Some(input), limits, cancel)
}

/// All that `program` with `arguments` writes to its output. What it says of errors is left out:
/// it is about the program's own insides.
pub fn output(
    program: &'static str,
    arguments: impl FnOnce(&mut Command),
    limits: Limits,
    cancel: &Cancel,
) -> Result<Vec<u8>, Failed> {
    run(program, arguments, None, limits, cancel)
}

fn run(
    program: &'static str,
    arguments: impl FnOnce(&mut Command),
    input: Option<Arc<[u8]>>,
    limits: Limits,
    cancel: &Cancel,
) -> Result<Vec<u8>, Failed> {
    if cancel.is_cancelled() {
        return Err(Failed::Cancelled);
    }
    let mut command = Command::new(program);
    arguments(&mut command);
    let stdin = if input.is_some() { Stdio::piped() } else { Stdio::null() };
    command.stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::null());
    let child = command.spawn().map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => Failed::Missing(program),
        _ => Failed::Hindered(format!("{program}: {error}")),
    })?;
    hold(&child, limits.memory);
    let mut running = Running(child);
    if let (Some(input), Some(mut into)) = (input, running.0.stdin.take()) {
        // beside the reading: a program may write before it has read all; its end stops this
        std::thread::spawn(move || _ = into.write_all(&input));
    }
    let mut out = running.0.stdout.take().expect("asked for a pipe");
    let until = Instant::now() + limits.time;
    let wait = Timespec { tv_sec: 0, tv_nsec: LOOK.subsec_nanos().into() };
    let mut read = Vec::new();
    let mut piece = vec![0; 64 << 10];
    loop {
        if cancel.is_cancelled() {
            return Err(Failed::Cancelled);
        }
        if Instant::now() > until {
            return Err(Failed::Hindered(format!("{program} took too long")));
        }
        match poll(&mut [PollFd::new(&out, PollFlags::IN)], Some(&wait)) {
            Ok(0) | Err(rustix::io::Errno::INTR) => continue,
            Ok(_) => {}
            Err(error) => return Err(io::Error::from(error).into()),
        }
        match out.read(&mut piece)? {
            0 => break,
            n if read.len() + n > limits.bytes => {
                return Err(Failed::Because(format!("{program} wrote too much")));
            }
            n => read.extend_from_slice(&piece[..n]),
        }
    }
    let status = running.0.wait()?;
    match status.code() {
        Some(0) => Ok(read),
        Some(_) => Err(Failed::Because(format!("{program} couldn't read it"))),
        None => Err(Failed::Hindered(format!("{program} was ended"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str, limits: Limits, cancel: &Cancel) -> Result<Vec<u8>, Failed> {
        output("sh", |c| _ = c.args(["-c", script]), limits, cancel)
    }

    #[test]
    fn takes_all_that_is_written() {
        let all = sh("printf abc; printf def", Limits::default(), &Cancel::default());
        assert_eq!(all.as_deref(), Ok(&b"abcdef"[..]));
    }

    #[test]
    fn says_what_is_missing_and_what_failed() {
        let none = output("files-no-such-program", |_| {}, Limits::default(), &Cancel::default());
        assert_eq!(none, Err(Failed::Missing("files-no-such-program")));
        let wrong = sh("printf half; exit 3", Limits::default(), &Cancel::default());
        assert_eq!(wrong, Err(Failed::Because("sh couldn't read it".into())));
        // by the user or by a system without memory: the file may be a good one
        let ended = sh("printf half; kill -9 $$", Limits::default(), &Cancel::default());
        assert_eq!(ended, Err(Failed::Hindered("sh was ended".into())));
    }

    #[test]
    fn ends_what_runs_too_long_or_writes_too_much() {
        let started = Instant::now();
        let short = Limits { time: Duration::from_millis(60), ..Limits::default() };
        assert!(matches!(sh("exec sleep 30", short, &Cancel::default()), Err(Failed::Hindered(_))));
        let small = Limits { bytes: 1000, ..Limits::default() };
        assert!(matches!(sh("exec yes", small, &Cancel::default()), Err(Failed::Because(_))));
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn one_that_wants_too_much_memory_gets_none() {
        // the limit is there a moment after the program
        let script = "sleep 0.1; exec dd if=/dev/zero bs=100M count=1 status=none";
        let run = |memory| {
            let limits = Limits { memory, ..Limits::default() };
            sh(script, limits, &Cancel::default()).map(|all| all.len())
        };
        assert_eq!(run(200 << 20), Ok(100 << 20));
        assert_eq!(run(50 << 20), Err(Failed::Because("sh couldn't read it".into())));
    }

    #[test]
    fn ends_when_nobody_wants_it_any_more() {
        let (cancel, started) = (Cancel::default(), Instant::now());
        let other = cancel.clone();
        let later = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            other.cancel();
        });
        assert_eq!(sh("exec sleep 30", Limits::default(), &cancel), Err(Failed::Cancelled));
        assert!(started.elapsed() < Duration::from_secs(10));
        later.join().expect("the other thread");
    }
}
