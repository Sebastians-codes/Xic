//! Counts event-loop wakeups, so "idle means idle" can be proved: a headless
//! test takes a reading, waits for nothing to happen and expects no more.
//! It does not wait or poll; the loop reports to it.

#[derive(Debug, Default)]
pub struct Wakeups {
    total: u64,
}

impl Wakeups {
    /// Call once each time the loop returns from waiting.
    pub fn record(&mut self) {
        self.total = self.total.saturating_add(1);
    }

    /// Wakeups since the start; also the mark to pass to `since`.
    pub fn total(&self) -> u64 {
        self.total
    }

    pub fn since(&self, mark: u64) -> u64 {
        self.total.saturating_sub(mark)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_each_wakeup_since_a_mark() {
        let mut wakeups = Wakeups::default();
        assert_eq!(wakeups.total(), 0);
        wakeups.record();
        let mark = wakeups.total();
        assert_eq!(wakeups.since(mark), 0);
        wakeups.record();
        wakeups.record();
        assert_eq!((wakeups.since(mark), wakeups.total()), (2, 3));
    }
}
