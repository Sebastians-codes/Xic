use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

/// What to do about a [`super::Conflict`] or a [`super::Event::Problem`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Skip,
    /// What is in the way goes to the trash first.
    Replace,
    /// The newcomer gets a free name: "name (2).ext".
    KeepBoth,
    /// Folder into folder.
    Merge,
    /// For a problem: try again.
    Retry,
    Cancel,
}

#[derive(Default)]
struct State {
    paused: bool,
    cancelled: bool,
    answer: Option<(Answer, bool)>,
}

/// The handle on a running job. Clones steer the same job.
#[derive(Clone, Default)]
pub struct Control(Arc<(Mutex<State>, Condvar)>);

impl Control {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.state());
        self.0.1.notify_all();
    }

    pub fn pause(&self) {
        self.change(|s| s.paused = true);
    }

    pub fn resume(&self) {
        self.change(|s| s.paused = false);
    }

    pub fn cancel(&self) {
        self.change(|s| s.cancelled = true);
    }

    /// Answers the question the job asked. `for_all` holds it for later ones of the same sort.
    pub fn answer(&self, answer: Answer, for_all: bool) {
        self.change(|s| s.answer = Some((answer, for_all)));
    }

    pub fn is_paused(&self) -> bool {
        self.state().paused
    }

    pub fn is_cancelled(&self) -> bool {
        self.state().cancelled
    }

    /// Waits while paused. False once cancelled.
    pub(super) fn go(&self) -> bool {
        let mut state = self.state();
        while state.paused && !state.cancelled {
            state = self.0.1.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        !state.cancelled
    }

    /// Forgets an answer nobody asked for, before a question is put.
    pub(super) fn clear_answer(&self) {
        self.state().answer = None;
    }

    pub(super) fn wait_answer(&self) -> (Answer, bool) {
        let mut state = self.state();
        loop {
            if state.cancelled {
                return (Answer::Cancel, false);
            }
            if let Some(answer) = state.answer.take() {
                if answer.0 == Answer::Cancel {
                    state.cancelled = true;
                }
                return answer;
            }
            state = self.0.1.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }
}
