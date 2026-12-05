use std::io::Read;
use std::os::fd::OwnedFd;
use std::time::{Duration, Instant};

use super::*;

fn line(text: &str) -> impl FnOnce(&mut Vec<u8>) + '_ {
    move |out: &mut Vec<u8>| {
        let _ = writeln!(out, "{text}");
    }
}

#[test]
fn accepts_lines_while_there_is_room_and_hands_them_over_in_order() {
    let mut queue = Queue::new(64);
    assert!(queue.push(line("one")));
    assert!(queue.push(line("two")));
    let mut taken = Vec::new();
    assert_eq!(queue.take(&mut taken), 0);
    assert_eq!(taken, b"one\ntwo\n");
    assert!(queue.idle());
}

#[test]
fn rejects_a_line_past_the_capacity_and_counts_it() {
    let mut queue = Queue::new(8);
    assert!(queue.push(line("1234")));
    assert!(!queue.push(line("5678")));
    let mut taken = Vec::new();
    assert_eq!(queue.take(&mut taken), 1);
    assert_eq!(taken, b"1234\n");
    assert_eq!(queue.take(&mut Vec::new()), 0, "counted once");
}

#[test]
fn queueing_never_allocates_once_made() {
    let mut queue = Queue::new(1024);
    let made = queue.pending.capacity();
    for _ in 0..100 {
        queue.push(line("a line of the log"));
    }
    assert_eq!(queue.pending.capacity(), made);
}

/// Reads a pipe to its end on a thread, at most 2 s.
fn drained(from: std::io::PipeReader) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut from = from;
        let mut all = Vec::new();
        let _ = from.read_to_end(&mut all);
        all
    })
}

#[test]
fn the_thread_writes_every_line_in_order_and_all_of_it_by_stop() {
    let (reader, writer) = std::io::pipe().unwrap();
    let log = Writer::start(OwnedFd::from(writer), 1 << 16).unwrap();
    let read = drained(reader);
    for n in 0..500 {
        assert!(log.push(|out| {
            let _ = writeln!(out, "line {n}");
        }));
    }
    let started = Instant::now();
    log.stop();
    assert!(started.elapsed() < Duration::from_secs(2));
    let text = String::from_utf8(read.join().unwrap()).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 500);
    assert_eq!((lines[0], lines[499]), ("line 0", "line 499"));
}

#[test]
fn a_writer_held_up_makes_lines_drop_never_the_caller_wait_and_says_how_many() {
    let (reader, writer) = std::io::pipe().unwrap();
    let log = Writer::start(OwnedFd::from(writer), 4096).unwrap();
    // Nobody reads: the pipe fills and the writer blocks on it.
    let started = Instant::now();
    let mut dropped = 0;
    for n in 0..20_000 {
        let queued = log.push(|out| {
            let _ = writeln!(out, "a line to fill the pipe and then the queue {n}");
        });
        dropped += u32::from(!queued);
    }
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "pushing never waits"
    );
    assert!(dropped > 0);
    let read = drained(reader);
    log.stop();
    let text = String::from_utf8(read.join().unwrap()).unwrap();
    assert!(text.contains("lines dropped, the log could not be written fast enough"));
}
