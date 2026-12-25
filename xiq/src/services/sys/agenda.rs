//! What is to be looked at, and when. Pure: the time is told.

use std::time::{Duration, Instant};

use super::{Topics, Wanted};

/// How long a change waits for others: they come in bursts.
pub const SETTLE: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, Default)]
pub struct Agenda {
    /// Asked for.
    at_once: Topics,
    /// Changed, and the first of it when.
    changed: Option<(Instant, Topics)>,
    /// Changed so little that it can wait for the clock.
    drifted: Option<(Instant, Topics)>,
    /// When what goes by the clock was last looked at.
    last: Option<Instant>,
}

fn add(to: &mut Option<(Instant, Topics)>, topics: Topics, now: Instant) {
    if topics != Topics::NONE {
        let (since, all) = to.unwrap_or((now, Topics::NONE));
        *to = Some((since, all | topics));
    }
}

impl Agenda {
    pub fn ask(&mut self, topics: Topics) {
        self.at_once = self.at_once | topics;
    }

    pub fn changed(&mut self, topics: Topics, now: Instant) {
        add(&mut self.changed, topics, now);
    }

    pub fn drifted(&mut self, topics: Topics, now: Instant) {
        add(&mut self.drifted, topics, now);
    }

    /// What is next to be looked at because it changed, and when.
    fn news(&self, want: Wanted) -> Option<(Instant, Topics)> {
        let (since, topics) = self.changed?;
        let topics = topics.only(want.topics);
        (topics != Topics::NONE).then_some((since + SETTLE, topics))
    }

    /// The same because of the time: what nobody would tell us of (`heard` is
    /// what they would) and what drifted.
    fn clock(&self, want: Wanted, heard: Topics, now: Instant) -> Option<(Instant, Topics)> {
        let drifted = self.drifted.map(|(since, topics)| (since, topics.only(want.topics))).filter(|d| d.1 != Topics::NONE);
        let topics = want.untold(heard) | drifted.map_or(Topics::NONE, |d| d.1);
        let period = want.period(topics)?;
        let settled = drifted.map(|(since, _)| since + SETTLE);
        Some((self.last.map(|last| last + period).max(settled).unwrap_or(now), topics))
    }

    /// When there is something to look at; `None` until something happens.
    pub fn due(&self, want: Wanted, heard: Topics, now: Instant) -> Option<Instant> {
        if self.at_once != Topics::NONE {
            return Some(now);
        }
        let all = [self.news(want), self.clock(want, heard, now)];
        all.into_iter().flatten().map(|(at, _)| at).min()
    }

    /// What is to be looked at now, which is then done.
    pub fn take(&mut self, want: Wanted, heard: Topics, now: Instant) -> Topics {
        let (news, clock) = (self.news(want), self.clock(want, heard, now));
        let ripe = |next: Option<(Instant, Topics)>| next.filter(|(at, _)| *at <= now).map_or(Topics::NONE, |(_, topics)| topics);
        let topics = std::mem::take(&mut self.at_once) | ripe(news) | ripe(clock);
        if clock.is_some_and(|(_, timed)| topics.has(timed)) {
            self.last = Some(now);
        }
        let left = |of: Option<(Instant, Topics)>| of.map(|(since, all)| (since, all.only(want.topics).without(topics))).filter(|l| l.1 != Topics::NONE);
        (self.changed, self.drifted) = (left(self.changed), left(self.drifted));
        topics
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NET: Topics = Topics::NET;
    const SOUND: Topics = Topics::SOUND;
    const SECOND: Duration = Duration::from_secs(1);

    /// What widgets that show `topics` want, sound's changes being heard of.
    fn widgets(topics: Topics) -> Wanted {
        Wanted::of(Topics::NONE, topics, false, SOUND)
    }

    #[test]
    fn what_is_heard_of_is_not_looked_at_until_it_changes() {
        let (mut agenda, want, now) = (Agenda::default(), widgets(NET), Instant::now());
        agenda.ask(NET);
        assert_eq!(agenda.due(want, NET, now), Some(now));
        assert_eq!(agenda.take(want, NET, now), NET);
        assert_eq!(agenda.due(want, NET, now), None, "nothing wakes us");
        // A burst is one look, a moment after its first change.
        agenda.changed(NET, now + SECOND);
        agenda.changed(NET, now + SECOND + SETTLE / 2);
        assert_eq!(agenda.due(want, NET, now + SECOND), Some(now + SECOND + SETTLE));
        assert_eq!(agenda.take(want, NET, now + SECOND), Topics::NONE, "it is not over yet");
        assert_eq!(agenda.take(want, NET, now + SECOND + SETTLE), NET);
        assert_eq!(agenda.due(want, NET, now + SECOND + SETTLE), None);
    }

    #[test]
    fn what_nobody_tells_of_goes_by_the_clock() {
        let (mut agenda, want, now) = (Agenda::default(), widgets(NET | SOUND), Instant::now());
        assert_eq!(agenda.take(want, Topics::NONE, now), NET, "sound says so itself");
        assert_eq!(agenda.due(want, Topics::NONE, now), Some(now + 15 * SECOND));
        assert_eq!(agenda.take(want, Topics::NONE, now + 14 * SECOND), Topics::NONE);
        assert_eq!(agenda.take(want, Topics::NONE, now + 15 * SECOND), NET);
        // Another topic in between does not put it off.
        agenda.ask(SOUND);
        assert_eq!(agenda.take(want, Topics::NONE, now + 20 * SECOND), SOUND);
        assert_eq!(agenda.due(want, Topics::NONE, now + 20 * SECOND), Some(now + 30 * SECOND));
    }

    #[test]
    fn what_drifts_waits_for_the_clock_and_then_for_its_burst() {
        let (mut agenda, want, now) = (Agenda::default(), widgets(NET), Instant::now());
        agenda.ask(NET);
        agenda.take(want, NET, now);
        agenda.drifted(NET, now + SECOND);
        // Nothing went by the clock before: a moment later will do.
        assert_eq!(agenda.due(want, NET, now + SECOND), Some(now + SECOND + SETTLE));
        assert_eq!(agenda.take(want, NET, now + SECOND + SETTLE), NET);
        agenda.drifted(NET, now + 2 * SECOND);
        assert_eq!(agenda.due(want, NET, now + 2 * SECOND), Some(now + 16 * SECOND + SETTLE));
        // Looked at for another reason meanwhile, it is not looked at again.
        agenda.ask(NET);
        assert_eq!(agenda.take(want, NET, now + 3 * SECOND), NET);
        assert_eq!(agenda.due(want, NET, now + 3 * SECOND), None);
    }

    #[test]
    fn what_nothing_shows_is_no_reason_to_wake() {
        let (mut agenda, now) = (Agenda::default(), Instant::now());
        agenda.changed(NET, now);
        agenda.drifted(NET, now);
        for want in [widgets(SOUND), widgets(Topics::NONE)] {
            assert_eq!(agenda.due(want, Topics::NONE, now), None, "{want:?}");
        }
        assert_eq!(agenda.take(widgets(SOUND), Topics::NONE, now + SECOND), Topics::NONE);
        assert_eq!(agenda.due(widgets(NET), NET, now), None, "it is asked for as it is shown again");
    }
}
