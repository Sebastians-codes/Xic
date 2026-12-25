//! What was done to a clip before, to be gone back to. Pure.

use super::*;

/// No more is remembered of a clip.
const MOST: usize = 200;

#[derive(Clone, Default)]
pub struct Past {
    before: Vec<Edit>,
    after: Vec<Edit>,
    /// The press or the key that changed it last: what one does is one step.
    by: Option<u64>,
}

impl Past {
    /// It was `edit` until the press `by` changed it.
    pub fn note(&mut self, edit: Edit, by: u64) {
        self.after.clear();
        if self.by == Some(by) {
            return;
        }
        self.by = Some(by);
        if self.before.len() == MOST {
            self.before.remove(0);
        }
        self.before.push(edit);
    }

    /// What it was before the last change, or after the one taken back, given
    /// what it is `now`.
    pub fn go(&mut self, back: bool, now: Edit) -> Option<Edit> {
        let (from, to) = if back { (&mut self.before, &mut self.after) } else { (&mut self.after, &mut self.before) };
        let there = from.pop()?;
        to.push(now);
        self.by = None;
        Some(there)
    }

    /// All that is remembered.
    pub fn all(&mut self) -> impl Iterator<Item = &mut Edit> {
        self.before.iter_mut().chain(&mut self.after)
    }

    pub fn can(&self, back: bool) -> bool {
        !if back { &self.before } else { &self.after }.is_empty()
    }
}
