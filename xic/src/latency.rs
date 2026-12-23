//! The input latency trace (`XIC_DEBUG=latency`): a line for each stage an
//! input passes on its way to the screen (read, sent to clients, a client's
//! commit, the picture composed, the picture shown), each stamped on
//! `CLOCK_MONOTONIC`, for `scripts/latency_report.py` to put beside what the
//! client and the input's sender noted on the same clock. Lines gather for a
//! turn of the loop and go to the log in one piece before it waits again.
//! Off, a stage costs one relaxed load.
//!
//! A line is `latency <nanoseconds> <stage> <fields...>`. A `wake` line,
//! written for a turn that traces something, says how many sockets were
//! ready, how long the loop slept, and how many turns ended since the last
//! wake line and the longest of them with its time on a CPU and its time
//! waiting for one, in nanoseconds; a `slow` line names a
//! section of a turn that took 2 ms or more (`source N` is the Nth of
//! `event_loop::sources::SOURCES`).

use std::fmt::{self, Write as _};
use std::io::Write as _;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::backend::cpu_time::{monotonic, scheduled};
use crate::backend::log_writer;

static ON: Switch = Switch::new(false);
#[cfg(not(test))]
type Switch = std::sync::atomic::AtomicBool;
#[cfg(test)]
type Switch = tests::Switch;
/// Client commits read since the start, counted only while tracing.
static COMMITS: AtomicU64 = AtomicU64::new(0);
/// What was traced and not yet written. Only the loop's thread writes it.
static OUT: Mutex<String> = Mutex::new(String::new());
/// A section of the loop this long is said to be slow.
const SLOW: Duration = Duration::from_millis(2);

/// Whether the comma-separated words of `XIC_DEBUG` ask for the trace.
pub fn requested(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.split(',').any(|word| word.trim() == "latency"))
}

/// Turns the trace on if `XIC_DEBUG` asks. Call once at startup.
pub fn init() {
    let debug = std::env::var_os("XIC_DEBUG").map(|v| v.to_string_lossy().into_owned());
    set(requested(debug.as_deref()));
}

pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// A client's commit was read.
pub fn commit() {
    if on() {
        COMMITS.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn commits() -> u64 {
    COMMITS.load(Ordering::Relaxed)
}

/// A stage noted where the loop's trace is out of reach, such as the time
/// a host stamped its event with.
pub fn note(stage: &str, fields: fmt::Arguments<'_>) {
    if on() {
        write(monotonic(), stage, fields);
    }
}

fn write(at: Duration, stage: &str, fields: fmt::Arguments<'_>) {
    let mut out = OUT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    // Writing into a String cannot fail.
    let _ = writeln!(out, "latency {} {stage} {fields}", at.as_nanos());
}

/// What the loop keeps of the trace between stages.
#[derive(Debug, Default)]
pub struct Trace {
    /// When the loop woke for this turn, how many sockets were ready and how
    /// long it slept, until a line has said so.
    woke: Option<(Duration, usize, Duration)>,
    /// When it last went to sleep, and woke.
    slept: Duration,
    awake: Duration,
    /// Turns since a wake line, and the longest of them: how long, and how
    /// much of that on a CPU and waiting for one.
    turns: u32,
    longest: [Duration; 3],
    /// The thread's time on a CPU and waiting for one when it woke.
    woke_scheduled: (Duration, Duration),
    /// Inputs since clients' sockets were last written.
    unsent: u32,
    /// The commits counted when last looked.
    commits: u64,
}

impl Trace {
    /// The loop goes to sleep now.
    pub fn sleep(&mut self) {
        if on() {
            self.slept = monotonic();
            let turn = self.slept.saturating_sub(self.awake);
            if turn > self.longest[0] {
                let (running, waiting) = scheduled().unwrap_or_default();
                let (was_running, was_waiting) = self.woke_scheduled;
                let ran = running.saturating_sub(was_running);
                self.longest = [turn, ran, waiting.saturating_sub(was_waiting)];
            }
            self.turns = self.turns.saturating_add(1);
        }
    }

    /// The loop woke with `ready` sockets.
    pub fn woke(&mut self, ready: usize) {
        if on() {
            let at = monotonic();
            self.awake = at;
            self.woke_scheduled = scheduled().unwrap_or_default();
            self.woke = Some((at, ready, at.saturating_sub(self.slept)));
        }
    }

    /// A stage now, with what it is said with.
    pub fn mark(&mut self, stage: &str, fields: fmt::Arguments<'_>) {
        if on() {
            self.line(monotonic(), stage, fields);
        }
    }

    /// The start of a section to time, while tracing.
    pub fn start(&self) -> Option<Duration> {
        on().then(monotonic)
    }

    /// The section begun at `start` is over: says so if it took long enough
    /// to hold input up.
    pub fn slow(&mut self, what: &str, which: usize, start: Option<Duration>) {
        let Some(start) = start else {
            return;
        };
        let now = monotonic();
        let took = now.saturating_sub(start);
        if took >= SLOW {
            self.line(
                now,
                "slow",
                format_args!("{what} {which} {}", took.as_nanos()),
            );
        }
    }

    /// An input reached the loop.
    pub fn input(&mut self, kind: &str, fields: fmt::Arguments<'_>) {
        if on() {
            self.unsent = self.unsent.saturating_add(1);
            self.line(monotonic(), kind, fields);
        }
    }

    /// Clients' sockets were written: says so if inputs went with it.
    pub fn sent(&mut self) {
        if on() && self.unsent > 0 {
            let count = std::mem::take(&mut self.unsent);
            self.line(monotonic(), "sent", format_args!("{count}"));
        }
    }

    /// After a client's requests were handled: says how many commits came.
    pub fn read(&mut self, client: u64) {
        if !on() {
            return;
        }
        let now = commits();
        let new = now.saturating_sub(std::mem::replace(&mut self.commits, now));
        if new > 0 {
            self.line(monotonic(), "commit", format_args!("{client} {new}"));
        }
    }

    fn line(&mut self, at: Duration, stage: &str, fields: fmt::Arguments<'_>) {
        if let Some((woke, ready, slept)) = self.woke.take() {
            let turns = self.turns;
            let [longest, ran, waited] = self.longest.map(|d| d.as_nanos());
            let slept = slept.as_nanos();
            let fields = format_args!("{ready} {slept} {turns} {longest} {ran} {waited}");
            write(woke, "wake", fields);
            (self.turns, self.longest) = (0, [Duration::ZERO; 3]);
        }
        write(at, stage, fields);
    }

    /// Writes what was traced to stderr, in one write.
    pub fn flush(&mut self) {
        if !on() {
            return;
        }
        let mut out = OUT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if out.is_empty() {
            return;
        }
        let start = monotonic();
        // To the log's writer thread once it runs; else here, and a trace
        // line that cannot be written has nowhere else to go.
        let queued = log_writer::queue(|into| into.extend_from_slice(out.as_bytes()));
        if !queued {
            let _ = std::io::stderr().lock().write_all(out.as_bytes());
        }
        out.clear();
        // Writing to a file can block, which would hold input up: said, so a
        // measurement can tell its own cost apart.
        let took = monotonic().saturating_sub(start);
        if took >= SLOW {
            let at = start + took;
            let _ = writeln!(
                out,
                "latency {} slow trace 0 {}",
                at.as_nanos(),
                took.as_nanos()
            );
        }
    }
}

/// Takes what was traced, for a test to read.
#[cfg(test)]
fn take(into: &mut String) {
    let mut out = OUT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    into.push_str(&out);
    out.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// The switch as tests have it: each thread's own. They run at once in one
    /// process, and one tracing must not have the others' loops write, and so
    /// take, what it traced.
    pub(super) struct Switch;

    thread_local!(static SWITCHED: Cell<bool> = const { Cell::new(false) });

    impl Switch {
        pub(super) const fn new(_off: bool) -> Self {
            Self
        }

        pub(super) fn store(&self, on: bool, _: Ordering) {
            SWITCHED.set(on);
        }

        pub(super) fn load(&self, _: Ordering) -> bool {
            SWITCHED.get()
        }
    }

    #[test]
    fn accepts_latency_among_other_debug_words() {
        assert!(requested(Some("latency")));
        assert!(requested(Some("protocol, latency")));
    }

    #[test]
    fn rejects_words_that_are_not_latency_whole() {
        assert!(!requested(None));
        assert!(!requested(Some("protocol")));
        assert!(!requested(Some("latencyx,late")));
    }

    #[test]
    fn a_test_that_traces_leaves_the_others_untraced() {
        set(true);
        let elsewhere = std::thread::spawn(on).join().unwrap();
        set(false);
        assert!(!elsewhere);
    }

    #[test]
    fn traces_a_turn_only_while_on() {
        let mut trace = Trace::default();
        trace.input("motion", format_args!("1 2"));
        trace.sent();
        let mut out = String::new();
        take(&mut out);
        assert_eq!(out, "");
        set(true);
        trace.sleep();
        trace.woke(2);
        trace.input("motion", format_args!("1 2"));
        trace.sent();
        trace.sent();
        commit();
        trace.read(4);
        trace.read(4);
        note("host", format_args!("9"));
        set(false);
        take(&mut out);
        let stages: Vec<Vec<&str>> = out
            .lines()
            .map(|l| l.split(' ').filter(|w| !w.is_empty()).collect())
            .collect();
        assert_eq!(stages[0][2..4], ["wake", "2"]);
        let slept: u64 = stages[0][4].parse().unwrap();
        assert!(slept < 1_000_000_000, "{slept}");
        let named: Vec<&[&str]> = stages[1..].iter().map(|s| &s[2..]).collect();
        let want: [&[&str]; 4] = [
            &["motion", "1", "2"],
            &["sent", "1"],
            &["commit", "4", "1"],
            &["host", "9"],
        ];
        assert_eq!(named, want);
    }
}
