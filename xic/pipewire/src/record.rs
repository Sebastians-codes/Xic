//! The activation record each node shares: whose turn it is. A node that
//! drives starts a turn, every node that ran signals those after it, and the
//! driver hears when all are through. PipeWire calls this record internal,
//! so its version is checked before anything is written.

use crate::words::Words;

const STATUS: usize = 0;
const OUTCOME: usize = 8;
const REQUIRED: usize = 12;
const PENDING: usize = 16;
const SIGNALLED: usize = 32;
const AWOKE: usize = 40;
const FINISHED_AT: usize = 48;
const CLIENT_VERSION: usize = 540;
const SERVER_VERSION: usize = 544;
const ACTIVE_DRIVER: usize = 548;
const DRIVER: usize = 552;
const FLAGS: usize = 556;
const CLOCK: usize = 560;
const CLOCK_ID: usize = CLOCK + 4;
const CLOCK_TIME: usize = CLOCK + 72;
const CLOCK_RATE: usize = CLOCK + 80;
const CLOCK_POSITION: usize = CLOCK + 88;
const CLOCK_DURATION: usize = CLOCK + 96;
const CLOCK_DRIFT: usize = CLOCK + 112;
const CLOCK_NEXT: usize = CLOCK + 120;
const CLOCK_CYCLE: usize = CLOCK + 148;
const TRANSPORT: usize = 768;
/// How long the record is.
const LENGTH: usize = 2312;

/// The version of the record this knows.
const VERSION: u32 = 1;

mod status {
    pub const NOT_TRIGGERED: u32 = 0;
    pub const TRIGGERED: u32 = 1;
    pub const AWAKE: u32 = 2;
    pub const FINISHED: u32 = 3;
    pub const INACTIVE: u32 = 4;
}

/// It runs on its own, and nobody waits for it.
const ASYNC: u32 = 1 << 1;
const HAVE_DATA: u32 = 1 << 1;
const STARTING: u32 = 1;
const RUNNING: u32 = 2;

/// A node's record.
#[derive(Clone, Copy, Debug)]
pub struct Record<'a>(Words<'a>);

/// A turn's time, in nanoseconds of the monotonic clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Turn {
    pub now: u64,
    /// Since the stream started.
    pub position: u64,
    /// Since the last turn.
    pub duration: u64,
}

impl<'a> Record<'a> {
    /// `None` for a record of another version or length: nothing may be
    /// written into it.
    pub fn new(words: Words<'a>) -> Option<Self> {
        let known = words.bytes() >= LENGTH && words.get(SERVER_VERSION) == VERSION;
        known.then_some(Record(words))
    }

    /// Says that we know the record, before the node is active.
    pub fn join(&self) {
        self.0.set(CLIENT_VERSION, VERSION);
    }

    /// The node's id, as its clock has it.
    pub fn id(&self) -> u32 {
        self.0.get(CLOCK_ID)
    }

    /// Takes in that `driver` says when it is our turn.
    pub fn follow(&self, driver: u32) {
        self.0.set(ACTIVE_DRIVER, driver);
    }

    /// Whether turns are ours to start.
    pub fn drives(&self) -> bool {
        self.0.get(ACTIVE_DRIVER) == self.id()
    }

    /// Ready for turns from now on, or for none.
    pub fn run(&self, running: bool) {
        let status = match running {
            true => status::FINISHED,
            false => status::INACTIVE,
        };
        self.0.set(STATUS, status);
    }

    /// Whether everyone is through with the last turn.
    pub fn finished(&self) -> bool {
        self.0.get(STATUS) == status::FINISHED
    }

    /// Which of two places pictures are exchanged in is this turn's.
    pub fn odd(&self) -> bool {
        self.0.get(CLOCK_CYCLE) & 1 == 1
    }

    /// Readies `all`, ourselves among them, for a turn we start.
    pub fn prepare(&self, all: &[Record<'_>], turn: Turn) {
        let id = self.id();
        let mut waited_for = 0;
        for record in all {
            waited_for += u32::from(record.reset(id));
        }
        self.0.set(PENDING, waited_for);
        self.0.set_long(CLOCK_TIME, turn.now);
        self.0.set(CLOCK_RATE, 1);
        self.0.set(CLOCK_RATE + 4, 1_000_000_000);
        self.0.set_long(CLOCK_POSITION, turn.position);
        self.0.set_long(CLOCK_DURATION, turn.duration);
        self.0.set_long(CLOCK_DRIFT, 1f64.to_bits());
        self.0.set_long(CLOCK_NEXT, turn.now + turn.duration);
        self.0.exchange(TRANSPORT, STARTING, RUNNING);
    }

    /// Whether the turn is to wait for this node.
    fn reset(&self, driver: u32) -> bool {
        self.0.set(DRIVER, driver);
        self.0.set(PENDING, self.0.get(REQUIRED));
        // One that follows another still, or does not run.
        if self.0.get(ACTIVE_DRIVER) != driver {
            return false;
        }
        loop {
            let was = self.0.get(STATUS);
            if was == status::INACTIVE {
                return false;
            }
            // It may just have stopped: then look again.
            if self.0.exchange(STATUS, was, status::NOT_TRIGGERED) {
                return self.0.get(FLAGS) & ASYNC == 0;
            }
        }
    }

    /// The pictures are where they are looked for: starts the turn. Those to
    /// signal are named to `signal` by their index in `all`.
    pub fn go(&self, all: &[Record<'_>], now: u64, signal: impl FnMut(usize)) {
        let cycle = self.0.get(CLOCK_CYCLE);
        self.0.set(CLOCK_CYCLE, cycle.wrapping_add(1));
        trigger(all, now, signal);
    }

    /// We were signalled; false if it was no turn of ours.
    pub fn wake(&self, now: u64) -> bool {
        let ours = self.0.exchange(STATUS, status::TRIGGERED, status::AWAKE);
        if ours {
            self.0.set_long(AWOKE, now);
        }
        ours
    }

    /// We are through; those after us are signalled unless we drive, who
    /// are last.
    pub fn finish(&self, all: &[Record<'_>], now: u64, signal: impl FnMut(usize)) {
        self.0.set(OUTCOME, HAVE_DATA);
        let ran = self.0.exchange(STATUS, status::AWAKE, status::FINISHED);
        self.0.set_long(FINISHED_AT, now);
        if ran && !self.drives() {
            trigger(all, now, signal);
        }
    }
}

/// One less to wait for, for each; the one waiting for nobody any more runs.
fn trigger(all: &[Record<'_>], now: u64, mut signal: impl FnMut(usize)) {
    for (index, Record(words)) in all.iter().enumerate() {
        let last = words.less(PENDING) == 0;
        if last && words.exchange(STATUS, status::NOT_TRIGGERED, status::TRIGGERED) {
            words.set_long(SIGNALLED, now);
            signal(index);
        }
    }
}

#[cfg(test)]
mod tests;
