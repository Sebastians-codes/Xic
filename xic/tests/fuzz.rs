//! Clients that send nonsense: requests of every interface the server gave
//! them, with arguments right, wrong, huge and missing, among input and time
//! passing, and connections cut anywhere. Whatever they do ends at most
//! themselves: the server never panics (it checks its invariants after every
//! input here) or stalls, a client beside them is answered all along, and
//! nothing stays open once they are gone. Seeded: a failure names its seed.
//!
//! `XIC_FUZZ_SESSIONS` runs more of them, `XIC_FUZZ_SEED` just one.

mod client;
#[path = "client/sharing.rs"]
mod sharing;

#[path = "fuzz/dice.rs"]
mod dice;
#[path = "fuzz/hostile.rs"]
mod hostile;
#[path = "fuzz/requests.rs"]
mod requests;
#[path = "fuzz/types.rs"]
mod types;
#[path = "fuzz/watchdog.rs"]
mod watchdog;

use hostile::session;
use watchdog::Watchdog;

/// What the default run covers: under a second of the suite's few.
const SESSIONS: u64 = 40;

fn open_descriptors() -> usize {
    std::fs::read_dir("/proc/self/fd").expect("procfs").count()
}

fn wanted(variable: &str) -> Option<u64> {
    std::env::var(variable).ok()?.parse().ok()
}

/// One test, so that the descriptors counted are its own.
#[test]
fn no_client_can_take_the_server_down_or_leave_anything_behind() {
    let watchdog = Watchdog::start();
    let seeds = match wanted("XIC_FUZZ_SEED") {
        Some(seed) => seed..seed + 1,
        None => 1..1 + wanted("XIC_FUZZ_SESSIONS").unwrap_or(SESSIONS),
    };
    // The first session may open what stays for good.
    session(0, &watchdog);
    let before = open_descriptors();
    for seed in seeds {
        // Should it panic, this is the last line before.
        println!("seed {seed}");
        session(seed, &watchdog);
        assert_eq!(open_descriptors(), before, "seed {seed} leaves some open");
    }
}
