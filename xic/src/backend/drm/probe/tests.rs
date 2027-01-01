use std::sync::mpsc;

use super::*;
use crate::backend::poll::PollSet;

fn waited(probe: &Probe) -> bool {
    let mut set = PollSet::default();
    set.watch(probe.done(), false);
    set.wait(Some(Duration::from_secs(2))).is_ok_and(|n| n > 0)
}

#[test]
fn says_it_is_done_only_once_what_it_asks_is_over() {
    let mut probe = Probe::new().unwrap();
    let (go, gone) = mpsc::channel::<()>();
    probe
        .start(move || {
            let _ = gone.recv_timeout(Duration::from_secs(2));
        })
        .unwrap();
    // Nothing waits for it meanwhile.
    assert!(probe.running());
    assert_eq!(probe.finished(), None);
    go.send(()).unwrap();
    assert!(waited(&probe));
    assert!(probe.finished().is_some());
    assert!(!probe.running());
    assert_eq!(probe.finished(), None);
}
