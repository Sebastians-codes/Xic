//! Starting the programs of the windows remembered, a few at a time: the next
//! once one of those before it has a window, or has had time to open one.

use std::collections::VecDeque;
use std::time::Duration;

/// This many are waited for at once.
pub const AT_ONCE: usize = 4;
/// Each for no longer than this.
pub const PATIENCE: Duration = Duration::from_secs(3);

#[derive(Debug, Default)]
pub struct Starts {
    /// With their numbers.
    left: VecDeque<(u32, Vec<String>)>,
    /// Those started that are waited for, and until when.
    waited: Vec<(u32, Duration)>,
}

/// How long it takes at most until the last of `starts` was started.
pub fn longest(starts: usize) -> Duration {
    let rounds = starts.div_ceil(AT_ONCE).saturating_sub(1);
    PATIENCE * u32::try_from(rounds).unwrap_or(u32::MAX)
}

impl Starts {
    pub fn new(commands: Vec<Vec<String>>) -> Self {
        Starts {
            left: (0..).zip(commands).collect(),
            waited: Vec::new(),
        }
    }

    /// When the next one is to be started, while any is left; `came` says
    /// whether a start has brought a window. Zero is at once: `now` itself
    /// would never be reached, as the loop compares what it is told with a
    /// time it read before it asked.
    pub fn due(&self, now: Duration, came: impl Fn(u32) -> bool) -> Option<Duration> {
        self.left.front()?;
        let waited = self.waited.iter();
        let waited = waited.filter(|&&(start, until)| until > now && !came(start));
        let (count, first) = waited.fold((0, None), |(count, first), &(_, until)| {
            (
                count + 1,
                Some(first.map_or(until, |f: Duration| f.min(until))),
            )
        });
        match count < AT_ONCE {
            true => Some(Duration::ZERO),
            false => first,
        }
    }

    /// The next one, if it is to be started now.
    pub fn next(
        &mut self,
        now: Duration,
        came: impl Fn(u32) -> bool,
    ) -> Option<(u32, Vec<String>)> {
        self.waited
            .retain(|&(start, until)| until > now && !came(start));
        let due = self.waited.len() < AT_ONCE;
        let next = due.then(|| self.left.pop_front()).flatten()?;
        self.waited.push((next.0, now + PATIENCE));
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: fn(u32) -> bool = |_| false;

    fn starts(count: usize) -> Starts {
        Starts::new(vec![vec!["app".into()]; count])
    }

    /// The numbers of those started now.
    fn started(starts: &mut Starts, now: Duration, came: fn(u32) -> bool) -> Vec<u32> {
        std::iter::from_fn(|| starts.next(now, came))
            .map(|s| s.0)
            .collect()
    }

    #[test]
    fn a_few_start_at_once_and_the_next_when_one_has_a_window() {
        let mut starts = starts(6);
        assert_eq!(started(&mut starts, Duration::ZERO, NONE), [0, 1, 2, 3]);
        assert_eq!(starts.due(Duration::ZERO, NONE), Some(PATIENCE));
        let second = Duration::from_secs(1);
        assert_eq!(starts.due(second, |s| s == 2), Some(Duration::ZERO));
        assert_eq!(started(&mut starts, second, |s| s == 2), [4]);
    }

    #[test]
    fn one_that_opens_nothing_holds_the_others_up_only_for_a_while() {
        let mut starts = starts(5);
        started(&mut starts, Duration::ZERO, NONE);
        assert_eq!(started(&mut starts, PATIENCE, NONE), [4]);
        assert_eq!(starts.due(PATIENCE, NONE), None, "nothing is left");
    }

    #[test]
    fn the_last_is_started_no_later_than_told() {
        for count in [0, 1, 4, 5, 9] {
            let mut starts = starts(count);
            let (mut now, mut last) = (Duration::ZERO, Duration::ZERO);
            while let Some(due) = starts.due(now, NONE) {
                now = now.max(due);
                assert!(!started(&mut starts, now, NONE).is_empty());
                last = now;
            }
            assert_eq!(last, longest(count));
        }
    }
}
