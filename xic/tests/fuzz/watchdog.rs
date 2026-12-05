//! Ends the run, naming the seed, if the server stops answering.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// The longest one step may take.
const LIMIT: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub struct Watchdog {
    steps: Arc<AtomicU64>,
    seed: Arc<AtomicU64>,
}

impl Watchdog {
    pub fn start() -> Self {
        let watchdog = Watchdog {
            steps: Arc::default(),
            seed: Arc::default(),
        };
        let watched = watchdog.clone();
        std::thread::spawn(move || {
            let mut last = u64::MAX;
            loop {
                std::thread::park_timeout(LIMIT);
                let now = watched.steps.load(Ordering::Relaxed);
                if now == last {
                    let seed = watched.seed.load(Ordering::Relaxed);
                    eprintln!("the server hangs: XIC_FUZZ_SEED={seed}");
                    std::process::abort();
                }
                last = now;
            }
        });
        watchdog
    }

    /// A step of the session of `seed` is done.
    pub fn step(&self, seed: u64) {
        self.seed.store(seed, Ordering::Relaxed);
        self.steps.fetch_add(1, Ordering::Relaxed);
    }
}
