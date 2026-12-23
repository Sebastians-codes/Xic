use std::sync::atomic::AtomicU32;

use super::*;

/// Buffers, the place they are handed over in, and how often each is held.
struct Shared {
    pool: Pool,
    place: Vec<AtomicU32>,
    held: Vec<u32>,
}

impl Shared {
    fn new(buffers: usize) -> Self {
        Shared {
            pool: Pool::new(buffers),
            place: (0..4).map(|_| AtomicU32::new(0)).collect(),
            held: vec![0; buffers],
        }
    }

    fn exchange(&self) -> Exchange<'_> {
        Exchange::new(Words::new(&self.place), false)
    }

    fn take(&mut self) -> Option<usize> {
        let exchange = Exchange::new(Words::new(&self.place), false);
        let held = &self.held;
        self.pool.take(&[exchange], |index| Some(held[index]))
    }

    /// Draws a picture and hands it over; its buffer.
    fn show(&mut self) -> Option<usize> {
        let index = self.take()?;
        self.pool.filled(index);
        assert_eq!(self.pool.hand_over(), Some(index));
        self.exchange().put(index, false);
        Some(index)
    }

    /// The viewer takes the picture there is, and holds it.
    fn view(&mut self) -> usize {
        let index = self.place[1].load(std::sync::atomic::Ordering::SeqCst) as usize;
        self.held[index] += 1;
        self.exchange().empty(false);
        index
    }
}

#[test]
fn a_viewer_that_gives_pictures_back_late_and_out_of_order_loses_none() {
    let mut shared = Shared::new(4);
    let mut holding = std::collections::VecDeque::new();
    for round in 0..100 {
        assert!(shared.show().is_some(), "round {round}");
        holding.push_back(shared.view());
        // Two are held, and the newer comes back first every other time.
        if holding.len() > 2 {
            let given = holding.remove(round % 2).unwrap();
            shared.held[given] -= 1;
        }
    }
}

#[test]
fn no_buffer_is_drawn_into_while_held() {
    let mut shared = Shared::new(2);
    shared.show();
    let first = shared.view();
    shared.show();
    let second = shared.view();
    assert_ne!(first, second);
    assert_eq!(shared.take(), None);
    shared.held[second] = 0;
    assert_eq!(shared.take(), Some(second));
}

#[test]
fn a_picture_not_taken_yet_is_not_drawn_over() {
    let mut shared = Shared::new(2);
    let shown = shared.show().unwrap();
    let other = shared.take().unwrap();
    assert_ne!(shown, other);
    assert_eq!(shared.take(), None);
}

#[test]
fn a_newer_picture_takes_the_place_of_one_that_waits() {
    let mut shared = Shared::new(3);
    let old = shared.take().unwrap();
    shared.pool.filled(old);
    let new = shared.take().unwrap();
    shared.pool.filled(new);
    assert_eq!(shared.pool.hand_over(), Some(new));
    assert_eq!(shared.pool.hand_over(), None);
}

#[test]
fn a_buffer_nothing_came_of_is_free_again() {
    let mut shared = Shared::new(1);
    assert_eq!(shared.take(), Some(0));
    shared.pool.failed(0);
    assert!(!shared.pool.is_ready());
    assert_eq!(shared.take(), Some(0));
}

#[test]
fn of_a_viewer_that_does_not_count_the_last_picture_is_left_alone() {
    let mut pool = Pool::new(2);
    let mut show = || {
        let index = pool.take(&[], |_| None).unwrap();
        pool.filled(index);
        pool.hand_over().unwrap()
    };
    let shown: Vec<usize> = (0..4).map(|_| show()).collect();
    assert_eq!(shown, [0, 1, 0, 1]);
}

#[test]
fn two_places_are_used_in_turn() {
    let place: Vec<AtomicU32> = (0..4).map(|_| AtomicU32::new(0)).collect();
    let words = Words::new(&place);
    let exchange = Exchange::new(words, true);
    exchange.put(3, false);
    exchange.put(1, true);
    assert_eq!([0, 4, 8, 12].map(|at| words.get(at)), [2, 1, 2, 3]);
    assert!(exchange.has(3) && exchange.has(1) && !exchange.has(0));
}

#[test]
fn a_buffer_is_free_once_every_viewer_took_it() {
    let places: Vec<Vec<AtomicU32>> = (0..2)
        .map(|_| (0..2).map(|_| AtomicU32::new(0)).collect())
        .collect();
    let exchange = |at: usize| Exchange::new(Words::new(&places[at]), false);
    let both = [exchange(0), exchange(1)];
    let mut pool = Pool::new(1);
    pool.take(&both, |_| Some(0)).unwrap();
    pool.filled(0);
    let shown = pool.hand_over().unwrap();
    both.iter().for_each(|e| e.put(shown, false));
    both[0].empty(false);
    assert_eq!(pool.take(&both, |_| Some(0)), None);
    both[1].empty(false);
    assert_eq!(pool.take(&both, |_| Some(1)), None);
    assert_eq!(pool.take(&both, |_| Some(0)), Some(0));
}
