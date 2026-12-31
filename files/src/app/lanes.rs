//! Work for what is in view, done by threads in two steps: a quick one, which is mostly enough,
//! and a slow one. What needs only the first never waits for another's second.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use qxtui::core::Cancel;

/// Threads for the quick step: it reads a small file or two.
const QUICK: usize = 4;
/// How far the slow step stands back behind the window, which must go on moving.
const NICE: i32 = 10;

/// Something to be made of a thing that may change meanwhile.
pub trait Work: Clone + Eq + Send + 'static {
    /// What is the same before and after such a change.
    type Thing: Eq + Hash;

    fn thing(&self) -> Self::Thing;
}

/// How far one has come.
enum Stage {
    New,
    /// A thread has its quick step.
    Quick,
    /// That was not enough.
    Unmade,
    Slow(Cancel),
    /// Its answer has been told.
    Done,
}

/// What is wanted and not there yet, the first wanted first.
pub struct Lanes<T> {
    wanted: Mutex<Vec<(T, Stage)>>,
    new: Condvar,
    unmade: Condvar,
}

impl<T> Default for Lanes<T> {
    fn default() -> Self {
        Self { wanted: Mutex::default(), new: Condvar::new(), unmade: Condvar::new() }
    }
}

impl<T: Work> Lanes<T> {
    /// Starts the threads, `slow_ones` of them for the slow step. `quick` has an answer when it
    /// was enough; `slow` is told when nobody wants one any more. `tell` gets the answers, and
    /// `fetched` is called when no quick step is left to do. Both are called with the work
    /// locked, so they may only pass it on.
    pub fn start<A>(
        self: &Arc<Self>,
        slow_ones: usize,
        quick: impl Fn(&T) -> Option<A> + Clone + Send + 'static,
        slow: impl Fn(&T, &Cancel) -> Option<A> + Clone + Send + 'static,
        tell: impl Fn(T, A) + Clone + Send + 'static,
        fetched: impl Fn() + Clone + Send + 'static,
    ) {
        // they sleep until the program ends
        for _ in 0..QUICK {
            let (lanes, quick, tell) = (Arc::clone(self), quick.clone(), tell.clone());
            let fetched = fetched.clone();
            std::thread::spawn(move || {
                loop {
                    let one = lanes.quick();
                    let answer = quick(&one);
                    lanes.after_quick(one, answer, &tell, &fetched);
                }
            });
        }
        for _ in 0..slow_ones {
            let (lanes, slow, tell) = (Arc::clone(self), slow.clone(), tell.clone());
            std::thread::spawn(move || {
                // Linux takes this for the thread alone, and the programs it starts inherit it
                _ = rustix::process::setpriority_process(None, NICE);
                loop {
                    let (one, cancel) = lanes.slow();
                    let answer = slow(&one, &cancel);
                    lanes.after_slow(one, &cancel, answer, &tell);
                }
            });
        }
    }

    fn wanted(&self) -> MutexGuard<'_, Vec<(T, Stage)>> {
        self.wanted.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `now` is all that is wanted from here on. What is under way and among it goes on, the
    /// rest is given up. Something stays wanted until it is left out of `now`: whoever got it
    /// says so by that.
    ///
    /// A thing that has changed since its work was begun has that finished first: one that
    /// changes all the time would never have any.
    pub fn want(&self, now: &[T]) {
        let mut wanted = self.wanted();
        if wanted.iter().map(|(one, _)| one).eq(now) {
            return;
        }
        let mut before: HashMap<T::Thing, (T, Stage)> =
            wanted.drain(..).map(|before| (before.0.thing(), before)).collect();
        wanted.extend(now.iter().map(|one| match before.remove(&one.thing()) {
            Some((was, stage)) if was == *one || !matches!(stage, Stage::New | Stage::Done) => {
                (was, stage)
            }
            _ => (one.clone(), Stage::New),
        }));
        for (_, stage) in before.into_values() {
            if let Stage::Slow(cancel) = stage {
                cancel.cancel();
            }
        }
        self.new.notify_all();
    }

    /// The first nobody has begun with, once there is one.
    fn quick(&self) -> T {
        let take = |stage: &Stage| matches!(stage, Stage::New).then_some((Stage::Quick, ()));
        self.next(&self.new, take).0
    }

    /// The quick step of `one` is over; with no answer the slow one is next.
    fn after_quick<A>(&self, one: T, answer: Option<A>, tell: impl Fn(T, A), fetched: impl Fn()) {
        let mut wanted = self.wanted();
        // one that is not wanted any more is let be, and one that left the view and came back
        // may be a step ahead already
        let behind = |(other, stage): &&mut (T, Stage)| {
            *other == one && matches!(stage, Stage::New | Stage::Quick)
        };
        let Some((_, stage)) = wanted.iter_mut().find(behind) else { return };
        match answer {
            // both under the lock: else a later answer could overtake this one
            Some(answer) => {
                *stage = Stage::Done;
                tell(one, answer);
            }
            None => {
                *stage = Stage::Unmade;
                self.unmade.notify_one();
            }
        }
        if !left(&wanted) {
            fetched();
        }
    }

    /// Whether the quick step of something is still to be done, or an answer is on its way: who
    /// has got it doesn't want it any more.
    pub fn is_fetching(&self) -> bool {
        let wanted = self.wanted();
        left(&wanted) || wanted.iter().any(|(_, stage)| matches!(stage, Stage::Done))
    }

    /// The slow step of `one` is over.
    fn after_slow<A>(&self, one: T, cancel: &Cancel, answer: Option<A>, tell: impl Fn(T, A)) {
        let mut wanted = self.wanted();
        // given up: if it is wanted again, it has been begun anew
        if cancel.is_cancelled() {
            return;
        }
        if let Some((_, stage)) = wanted.iter_mut().find(|(other, _)| *other == one) {
            *stage = Stage::Done;
        }
        if let Some(answer) = answer {
            tell(one, answer);
        }
    }

    /// The first the quick step was not enough for, once there is one, and what tells that it is
    /// given up.
    fn slow(&self) -> (T, Cancel) {
        self.next(&self.unmade, |stage| {
            let cancel = Cancel::default();
            matches!(stage, Stage::Unmade).then(|| (Stage::Slow(cancel.clone()), cancel))
        })
    }

    /// What is wanted now, the first first.
    #[cfg(test)]
    pub fn all(&self) -> Vec<T> {
        self.wanted().iter().map(|(one, _)| one.clone()).collect()
    }

    fn next<W>(&self, more: &Condvar, take: impl Fn(&Stage) -> Option<(Stage, W)>) -> (T, W) {
        let mut wanted = self.wanted();
        loop {
            for (one, stage) in wanted.iter_mut() {
                if let Some((taken, with)) = take(stage) {
                    *stage = taken;
                    return (one.clone(), with);
                }
            }
            wanted = more.wait(wanted).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

fn left<T>(wanted: &[(T, Stage)]) -> bool {
    wanted.iter().any(|(_, stage)| matches!(stage, Stage::New | Stage::Quick))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    impl Work for i32 {
        type Thing = i32;

        fn thing(&self) -> i32 {
            *self
        }
    }

    /// A thing and how often it has changed.
    impl Work for (char, i32) {
        type Thing = char;

        fn thing(&self) -> char {
            self.0
        }
    }

    /// The quick step was not enough for `one`.
    fn unmade<T: Work>(lanes: &Lanes<T>, one: T) {
        lanes.after_quick(one, None, |_, ()| {}, || {});
    }

    #[test]
    fn the_first_wanted_comes_first_also_when_the_view_moves_on() {
        let lanes = Lanes::default();
        lanes.want(&[1, 2, 3]);
        assert_eq!((lanes.quick(), lanes.quick()), (1, 2));
        lanes.want(&[9, 2, 3]);
        assert_eq!((lanes.quick(), lanes.quick()), (9, 3), "2 is under way");
    }

    #[test]
    fn what_needs_the_slow_step_holds_up_no_quick_one() {
        let lanes = Lanes::default();
        lanes.want(&[1, 2, 3]);
        assert_eq!(lanes.quick(), 1);
        unmade(&lanes, 1);
        let (slow, cancel) = lanes.slow();
        assert_eq!((slow, lanes.quick()), (1, 2));
        unmade(&lanes, 2);
        assert_eq!(lanes.quick(), 3);
        assert_eq!(lanes.slow().0, 2);
        assert!(!cancel.is_cancelled());
    }

    #[test]
    fn those_with_a_quick_answer_come_while_all_slow_threads_are_busy() {
        let lanes = Arc::new(Lanes::default());
        let (told, heard) = std::sync::mpsc::channel();
        let begun = told.clone();
        let quick = |one: &i32| (one % 2 == 0).then_some("there");
        let slow = move |one: &i32, cancel: &Cancel| {
            begun.send((*one, "begun")).unwrap();
            while !cancel.is_cancelled() {
                std::thread::sleep(Duration::from_millis(1));
            }
            begun.send((*one, "given up")).unwrap();
            Some("late")
        };
        lanes.start(2, quick, slow, move |one, answer| told.send((one, answer)).unwrap(), || {});
        let next = |count: usize| {
            let next = |_| heard.recv_timeout(Duration::from_secs(10)).unwrap();
            let mut came: Vec<(i32, &str)> = (0..count).map(next).collect();
            came.sort_unstable();
            came
        };
        lanes.want(&[1, 3, 5, 6, 7, 8]);
        let came = next(4);
        assert_eq!(came.iter().filter(|one| one.1 == "begun").count(), 2);
        assert_eq!(came[2..], [(6, "there"), (8, "there")]);
        // given up, the threads are free for what is in view now
        lanes.want(&[21, 22, 23]);
        let came = next(5);
        assert_eq!(came.iter().filter(|one| one.1 == "given up").count(), 2);
        assert_eq!(came[2..], [(21, "begun"), (22, "there"), (23, "begun")]);
        lanes.want(&[]);
        assert_eq!(next(2), [(21, "given up"), (23, "given up")]);
    }

    #[test]
    fn it_is_said_once_when_all_that_is_quick_is_done() {
        let lanes = Lanes::default();
        let said = std::cell::Cell::new(0);
        let end = |one, answer: Option<()>| {
            lanes.after_quick(one, answer, |_, ()| {}, || said.set(said.get() + 1));
        };
        assert!(!lanes.is_fetching());
        lanes.want(&[1, 2, 3]);
        assert_eq!((lanes.quick(), lanes.quick()), (1, 2));
        end(1, Some(()));
        end(2, None);
        assert!(lanes.is_fetching() && said.get() == 0, "3 hasn't begun");
        assert_eq!(lanes.quick(), 3);
        assert!(lanes.is_fetching());
        end(3, Some(()));
        assert!(lanes.is_fetching() && said.get() == 1, "nobody has got them");
        lanes.want(&[2]);
        assert!(!lanes.is_fetching(), "it still waits to be made");
    }

    #[test]
    fn what_left_the_view_is_given_up_and_what_stayed_goes_on() {
        let lanes = Lanes::default();
        lanes.want(&[1, 2, 3, 4]);
        for one in 1..=3 {
            assert_eq!(lanes.quick(), one);
            unmade(&lanes, one);
        }
        let (first, second) = (lanes.slow().1, lanes.slow().1);
        lanes.want(&[2, 5]);
        assert!(first.is_cancelled() && !second.is_cancelled());
        // 3 waited for its slow step and 4 for its quick one: both are gone
        assert_eq!(lanes.quick(), 5);
        unmade(&lanes, 3);
        unmade(&lanes, 5);
        assert_eq!(lanes.slow().0, 5);
        // back in view it begins anew
        lanes.want(&[1, 2]);
        assert_eq!(lanes.quick(), 1);
    }

    #[test]
    fn what_changes_while_it_is_made_is_finished_and_then_made_anew() {
        let lanes = Lanes::default();
        lanes.want(&[('a', 0), ('b', 0), ('c', 0)]);
        assert_eq!(lanes.quick(), ('a', 0));
        unmade(&lanes, ('a', 0));
        let (slow, cancel) = lanes.slow();
        assert_eq!((slow, lanes.quick()), (('a', 0), ('b', 0)));
        // it changes time and again; what nobody has begun with is taken as it is now
        for change in 1..4 {
            lanes.want(&[('a', change), ('b', change), ('c', change)]);
        }
        assert!(!cancel.is_cancelled());
        assert_eq!(lanes.all(), [('a', 0), ('b', 0), ('c', 3)]);
        lanes.after_slow(slow, &cancel, Some(()), |_, ()| {});
        lanes.after_quick(('b', 0), Some(()), |_, ()| {}, || {});
        // the answers may still be on their way to who wants it
        lanes.want(&[('a', 3), ('b', 0), ('c', 3)]);
        assert_eq!((lanes.quick(), lanes.quick()), (('a', 3), ('c', 3)));
        assert_eq!(lanes.all(), [('a', 3), ('b', 0), ('c', 3)]);
        // out of view it is given up all the same
        unmade(&lanes, ('a', 3));
        let cancel = lanes.slow().1;
        lanes.want(&[('b', 0)]);
        assert!(cancel.is_cancelled());
    }

    #[test]
    fn the_end_of_what_was_given_up_is_not_the_end_of_what_was_begun_anew() {
        let lanes = Lanes::default();
        let begin = || {
            lanes.want(&[1]);
            assert_eq!(lanes.quick(), 1);
            unmade(&lanes, 1);
            lanes.slow().1
        };
        let first = begin();
        lanes.want(&[]);
        lanes.want(&[1]);
        lanes.after_slow(1, &first, Some(()), |_, ()| panic!("given up"));
        assert_eq!(lanes.quick(), 1);
    }

    #[test]
    fn a_quick_end_that_comes_late_takes_nothing_back() {
        let lanes = Lanes::default();
        lanes.want(&[1]);
        assert_eq!(lanes.quick(), 1);
        // out of view and back while the first is still at its quick step
        lanes.want(&[]);
        lanes.want(&[1]);
        assert_eq!(lanes.quick(), 1);
        unmade(&lanes, 1);
        let cancel = lanes.slow().1;
        unmade(&lanes, 1);
        lanes.after_quick(1, Some(()), |_, ()| panic!("it is being made"), || {});
        // it is still the one that is given up with the view
        lanes.want(&[]);
        assert!(cancel.is_cancelled());
    }

    #[test]
    fn the_threads_go_on_to_what_has_changed_since() {
        let lanes = Arc::new(Lanes::default());
        let (told, heard) = std::sync::mpsc::channel();
        let quick = |one: &(char, i32)| (one.0 == 'q').then_some(());
        lanes.start(1, quick, |_, _| Some(()), move |one, ()| told.send(one).unwrap(), || {});
        for change in 0..50 {
            lanes.want(&[('q', change), ('s', change)]);
            let next = |_| heard.recv_timeout(Duration::from_secs(10)).unwrap();
            let mut came: Vec<_> = (0..2).map(next).collect();
            came.sort_unstable();
            assert_eq!(came, [('q', change), ('s', change)]);
        }
    }
}
