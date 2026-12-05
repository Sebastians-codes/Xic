//! Writing the log off the loop: a thread of its own writes what the loop
//! queued, so that a write to a busy disk (the session log is a file) never
//! holds the loop up. The loop only formats into a queue of fixed size under
//! a lock the writer takes for a swap; a line that finds the queue full is
//! dropped and counted, and the writer says how many once it catches up.
//! Until it is started, and after it stops, lines are written at once, as
//! tools and tests have them.

use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::thread::JoinHandle;

/// What the queue holds at most: some thousands of lines, far more than a
/// second of xic's logging, short of a trace in a flood.
pub const CAPACITY: usize = 1 << 20;

/// What the loop has queued and the writer not yet taken.
#[derive(Debug)]
pub struct Queue {
    pending: Vec<u8>,
    capacity: usize,
    /// Lines dropped since the writer last took the queue.
    dropped: u64,
    ending: bool,
}

impl Queue {
    pub fn new(capacity: usize) -> Self {
        Queue {
            // Room for a last line past the capacity, so that one never
            // allocates.
            pending: Vec::with_capacity(capacity + 4096),
            capacity,
            dropped: 0,
            ending: false,
        }
    }

    /// Queues what `write` appends, unless that leaves more than the
    /// capacity: then it is taken back and counted as dropped. Whether it
    /// was queued.
    pub fn push(&mut self, write: impl FnOnce(&mut Vec<u8>)) -> bool {
        let before = self.pending.len();
        write(&mut self.pending);
        if self.pending.len() <= self.capacity {
            return true;
        }
        self.pending.truncate(before);
        self.dropped = self.dropped.saturating_add(1);
        false
    }

    /// Swaps what is queued into `into`, which must be empty and comes back
    /// for the queue to keep; returns how many lines were dropped since.
    pub fn take(&mut self, into: &mut Vec<u8>) -> u64 {
        std::mem::swap(&mut self.pending, into);
        std::mem::take(&mut self.dropped)
    }

    fn idle(&self) -> bool {
        self.pending.is_empty() && self.dropped == 0
    }
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
}

fn locked(shared: &Shared) -> MutexGuard<'_, Queue> {
    shared.queue.lock().unwrap_or_else(|p| p.into_inner())
}

/// A writer thread and its queue.
pub struct Writer {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Writer {
    /// Starts a thread writing what is queued into `to`.
    pub fn start(to: OwnedFd, capacity: usize) -> io::Result<Writer> {
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue::new(capacity)),
            wake: Condvar::new(),
        });
        let theirs = Arc::clone(&shared);
        let mut out = File::from(to);
        let thread = std::thread::Builder::new()
            .name("xic-log".into())
            .spawn(move || write_all_queued(&theirs, &mut out, capacity))?;
        Ok(Writer {
            shared,
            thread: Some(thread),
        })
    }

    /// Queues a line; false if it was dropped. The writer sleeps only on
    /// an empty queue, so only a line into one wakes it: the rest cost the
    /// append alone, no system call.
    pub fn push(&self, write: impl FnOnce(&mut Vec<u8>)) -> bool {
        let mut queue = locked(&self.shared);
        let asleep = queue.idle();
        let queued = queue.push(write);
        drop(queue);
        if asleep {
            self.shared.wake.notify_one();
        }
        queued
    }

    /// Takes what is queued, for writing it here and now (a panic).
    pub fn take_now(&self, into: &mut Vec<u8>) -> u64 {
        match self.shared.queue.try_lock() {
            Ok(mut queue) => queue.take(into),
            Err(_) => 0,
        }
    }

    /// Writes what is left and ends the thread.
    pub fn stop(mut self) {
        locked(&self.shared).ending = true;
        self.shared.wake.notify_one();
        if let Some(thread) = self.thread.take() {
            // A writer that panicked has nothing more to write.
            let _ = thread.join();
        }
    }
}

/// The thread: waits for lines, takes them all at once and writes them.
fn write_all_queued(shared: &Shared, out: &mut File, capacity: usize) {
    let mut taken = Vec::with_capacity(capacity + 4096);
    loop {
        let mut queue = locked(shared);
        while queue.idle() && !queue.ending {
            queue = shared.wake.wait(queue).unwrap_or_else(|p| p.into_inner());
        }
        let ending = queue.ending && queue.idle();
        let dropped = queue.take(&mut taken);
        drop(queue);
        if ending {
            return;
        }
        if dropped > 0 {
            let warning = format!(
                "[warn] xic::log: {dropped} lines dropped, the log could not be written fast enough\n"
            );
            // Nowhere else to say that a log write failed.
            let _ = out.write_all(warning.as_bytes());
        }
        let _ = out.write_all(&taken);
        taken.clear();
    }
}

static STARTED: AtomicBool = AtomicBool::new(false);
static WRITER: OnceLock<Mutex<Option<Writer>>> = OnceLock::new();

fn global() -> &'static Mutex<Option<Writer>> {
    WRITER.get_or_init(|| Mutex::new(None))
}

/// Writes the log from a thread of its own from now on, into a copy of
/// stderr. Lines queued are written before a panic is told.
pub fn start() -> io::Result<()> {
    let to = io::stderr().as_fd().try_clone_to_owned()?;
    let writer = Writer::start(to, CAPACITY)?;
    *global().lock().unwrap_or_else(|p| p.into_inner()) = Some(writer);
    STARTED.store(true, Ordering::Release);
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write_now();
        before(info);
    }));
    Ok(())
}

/// Queues a line if the writer runs: false if it does not, and the caller
/// writes the line itself. A dropped line counts as queued.
pub fn queue(write: impl FnOnce(&mut Vec<u8>)) -> bool {
    if !STARTED.load(Ordering::Acquire) {
        return false;
    }
    let writer = global().lock().unwrap_or_else(|p| p.into_inner());
    match writer.as_ref() {
        Some(writer) => {
            writer.push(write);
            true
        }
        None => false,
    }
}

/// Writes what is queued here and now, for a panic.
fn write_now() {
    let Ok(writer) = global().try_lock() else {
        return;
    };
    let mut taken = Vec::new();
    if let Some(writer) = writer.as_ref() {
        writer.take_now(&mut taken);
    }
    let _ = io::stderr().lock().write_all(&taken);
}

/// Writes what is left and goes back to writing at once. Call before the
/// process ends.
pub fn stop() {
    STARTED.store(false, Ordering::Release);
    let writer = global().lock().unwrap_or_else(|p| p.into_inner()).take();
    if let Some(writer) = writer {
        writer.stop();
    }
}

#[cfg(test)]
mod tests;
