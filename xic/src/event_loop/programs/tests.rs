use std::time::Instant;

use super::*;
use crate::config::{Keep, Way};
use crate::server::Settings;

const LONG: Privileged = Privileged {
    name: "a long one",
    argv: &["sleep", "600"],
    enabled: true,
    keep: Keep::Once,
    way: Way::Handed,
};

/// A program replaced between the poll and its turn must not be waited for
/// on the word of the one it replaced.
#[test]
fn word_of_an_end_is_not_believed_of_a_program_still_running() {
    let mut server = EventLoop::headless(Settings::default());
    server.run_privileged(&LONG);
    let start = Instant::now();
    server.program_ended(0);
    assert!(start.elapsed().as_secs() < 2, "waited for it");
    assert_eq!(server.privileged_running().count(), 1);
}
