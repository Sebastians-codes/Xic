use std::sync::atomic::AtomicU32;

use super::*;

const US: u32 = 40;
const VIEWER: u32 = 41;

struct Memory(Vec<AtomicU32>);

impl Memory {
    /// The record of a node that runs, follows us, and waits for `required`.
    fn new(id: u32, required: u32) -> Self {
        let memory = Memory((0..LENGTH / 4).map(|_| AtomicU32::new(0)).collect());
        let words = memory.words();
        words.set(SERVER_VERSION, VERSION);
        words.set(CLOCK_ID, id);
        words.set(REQUIRED, required);
        let record = memory.record();
        record.join();
        record.follow(US);
        record.run(true);
        memory
    }

    fn words(&self) -> Words<'_> {
        Words::new(&self.0)
    }

    fn record(&self) -> Record<'_> {
        Record::new(self.words()).unwrap()
    }
}

fn turn(us: &Record<'_>, all: &[Record<'_>]) -> Vec<usize> {
    let mut signalled = Vec::new();
    us.prepare(all, Turn::default());
    us.go(all, 5, |index| signalled.push(index));
    signalled
}

#[test]
fn a_turn_runs_the_viewer_then_comes_back_to_us() {
    let (ours, theirs) = (Memory::new(US, 1), Memory::new(VIEWER, 1));
    let (us, viewer) = (ours.record(), theirs.record());
    let all = [us, viewer];
    assert!(us.drives() && us.finished());

    assert_eq!(turn(&us, &all), [1]);
    assert!(!us.finished());
    assert!(!us.wake(6), "the viewer is not through");

    // What the viewer does: it is not the driver, and signals us.
    assert!(viewer.wake(6));
    let mut signalled = Vec::new();
    viewer.0.exchange(STATUS, status::AWAKE, status::FINISHED);
    trigger(&[us], 7, |index| signalled.push(index));
    assert_eq!(signalled, [0]);

    assert!(us.wake(8));
    us.finish(&all, 9, |_| panic!("a driver is last"));
    assert!(us.finished());
}

#[test]
fn nobody_waits_for_a_viewer_that_stopped_or_follows_another() {
    let (ours, theirs) = (Memory::new(US, 1), Memory::new(VIEWER, 1));
    let (us, viewer) = (ours.record(), theirs.record());
    viewer.run(false);
    assert_eq!(turn(&us, &[us, viewer]), [0]);
    us.run(true);
    viewer.run(true);
    viewer.follow(99);
    assert_eq!(turn(&us, &[us, viewer]), [0]);
}

#[test]
fn nobody_waits_for_one_that_runs_on_its_own() {
    let (ours, theirs) = (Memory::new(US, 1), Memory::new(VIEWER, 1));
    let (us, viewer) = (ours.record(), theirs.record());
    theirs.words().set(FLAGS, ASYNC);
    // It is signalled as well, and we are through at once.
    assert_eq!(turn(&us, &[us, viewer]), [0, 1]);
}

#[test]
fn following_another_we_signal_those_after_us() {
    let (ours, theirs) = (Memory::new(US, 1), Memory::new(VIEWER, 1));
    let (us, viewer) = (ours.record(), theirs.record());
    us.follow(77);
    assert!(!us.drives());
    for memory in [&ours, &theirs] {
        memory.words().set(STATUS, status::NOT_TRIGGERED);
        memory.words().set(PENDING, 1);
    }
    trigger(&[us], 1, |_| {});
    assert!(us.wake(2));
    let mut signalled = Vec::new();
    us.finish(&[viewer], 3, |index| signalled.push(index));
    assert_eq!(signalled, [0]);
}

#[test]
fn a_turn_has_its_time_and_its_number() {
    let ours = Memory::new(US, 1);
    let us = ours.record();
    let odd = us.odd();
    let time = Turn {
        now: 5 << 32 | 7,
        position: 9,
        duration: 3,
    };
    us.prepare(&[us], time);
    assert_eq!(us.odd(), odd, "pictures are put before it starts");
    us.go(&[us], 0, |_| {});
    assert_ne!(us.odd(), odd);
    let words = ours.words();
    let long = |at| u64::from(words.get(at)) | u64::from(words.get(at + 4)) << 32;
    assert_eq!(long(CLOCK_TIME), 5 << 32 | 7);
    assert_eq!((long(CLOCK_POSITION), long(CLOCK_DURATION)), (9, 3));
}

#[test]
fn accepts_a_record_of_the_version_we_know() {
    let memory = Memory::new(US, 1);
    assert!(Record::new(memory.words()).is_some());
}

#[test]
fn rejects_a_record_of_another_version_or_length() {
    let memory = Memory::new(US, 1);
    let short = &memory.0[..memory.0.len() - 1];
    assert!(Record::new(Words::new(short)).is_none());
    for version in [0, 2] {
        memory.words().set(SERVER_VERSION, version);
        assert!(Record::new(memory.words()).is_none());
    }
}
