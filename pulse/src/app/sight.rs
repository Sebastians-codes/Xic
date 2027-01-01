//! Which piece of time the graph shows. It ends now or somewhere in the past, and glides to
//! where one looks closer. Pure: times in seconds in, times out.

/// Seconds it shows at least and at most.
const LEAST: f64 = 60.0;
const MOST: f64 = 24.0 * 3600.0;
/// How fast it glides, in parts a second.
const GLIDE: f64 = 13.0;
/// How much of what it shows it slides over at most, however far one went.
const FAR: f64 = 1.2;
/// How far from its ends a moment is at least that it is to show, as a part of the whole.
const EDGE: f64 = 0.08;

/// From when on there is something to show, and now.
pub type Known = [f64; 2];

#[derive(Debug)]
pub struct Sight {
    span: f64,
    /// What the span is on its way to.
    to: f64,
    /// The time at its right end; none is now, and stays now.
    end: Option<f64>,
    /// While it glides: the time that stays where it is, and how much of the span is after it.
    about: Option<(f64, f64)>,
    /// The moment it was last told of.
    moment: Option<f64>,
    /// How far what is seen is still behind, in seconds: it slides to where one went.
    behind: f64,
}

impl Default for Sight {
    fn default() -> Self {
        Self { span: 300.0, to: 300.0, end: None, about: None, moment: None, behind: 0.0 }
    }
}

impl Sight {
    pub fn span(&self) -> f64 {
        self.span
    }

    pub fn end(&self, now: f64) -> f64 {
        self.end.unwrap_or(now)
    }

    /// Where that end is seen, on its way there.
    pub fn seen(&self, now: f64) -> f64 {
        self.end(now) + self.behind
    }

    /// It does not show what is now.
    pub fn is_away(&self) -> bool {
        self.end.is_some()
    }

    pub fn is_moving(&self) -> bool {
        self.span != self.to || self.behind != 0.0
    }

    /// Ends at a time, but never where there is hardly anything to show.
    fn look(&mut self, end: f64, [first, now]: Known) {
        let end = end.max(first + self.span * 0.1);
        self.end = (end < now - self.span * 0.002).then_some(end);
    }

    /// Shows `by` times as much. The time that lies `after` before the end, as a part of the
    /// span, stays there: one looks closer at what one points at.
    pub fn zoom(&mut self, by: f64, after: f64, known: Known) {
        self.to = (self.to * by).clamp(LEAST, MOST);
        // beside the end that is now one stays with now
        let is_now = self.end.is_none() && after < 0.02;
        self.about = (!is_now).then(|| (self.end(known[1]) - after * self.span, after));
    }

    /// Goes back or on by so much of what it shows.
    pub fn slide(&mut self, by: f64, known: Known) {
        (self.about, self.to) = (None, self.span);
        self.look(self.end(known[1]) + by * self.span, known);
    }

    pub fn glide(&mut self, seconds: f64, known: Known) {
        let part = 1.0 - (-seconds * GLIDE).exp();
        self.behind -= self.behind * part;
        if self.behind.abs() < self.span * 1e-3 {
            self.behind = 0.0;
        }
        if self.span != self.to {
            // each step as many times closer as the last, not as many seconds
            self.span *= (self.to / self.span).powf(part);
            if (self.span / self.to - 1.0).abs() < 0.002 {
                self.span = self.to;
            }
        }
        match self.about {
            Some((time, after)) => self.look(time + after * self.span, known),
            None if self.is_away() => self.look(self.end(known[1]), known),
            None => {}
        }
        if self.span == self.to {
            self.about = None;
        }
    }

    /// Has a moment in sight, with some of what was before it and after.
    pub fn reveal(&mut self, moment: f64, known: Known) {
        let (end, edge) = (self.end(known[1]), self.span * EDGE);
        let seen = self.seen(known[1]);
        let to = end.clamp(moment + edge, moment + self.span - edge);
        if to != end {
            self.about = None;
            self.look(to, known);
            self.slide_from(seen, known[1]);
        }
        self.moment = Some(moment);
    }

    /// Lets what was seen until now slide to where one is.
    fn slide_from(&mut self, seen: f64, now: f64) {
        let far = self.span * FAR;
        self.behind = (seen - self.end(now)).clamp(-far, far);
    }

    /// Goes to a moment, which is in the middle then.
    pub fn center(&mut self, moment: f64, known: Known) {
        let seen = self.seen(known[1]);
        (self.about, self.to) = (None, self.span);
        self.look(moment + self.span * 0.5, known);
        self.moment = Some(moment);
        self.slide_from(seen, known[1]);
    }

    /// Shows what lies between two times.
    pub fn stretch(&mut self, [from, to]: [f64; 2], known: Known) {
        self.span = (to - from).clamp(LEAST, MOST);
        (self.about, self.to, self.behind) = (None, self.span, 0.0);
        self.look(to, known);
    }

    /// How much of it lies after a moment: 0 at its right end and 1 at its left one.
    pub fn after(&self, moment: f64, now: f64) -> f64 {
        ((self.end(now) - moment) / self.span).clamp(0.0, 1.0)
    }

    /// Goes with a moment that goes on, if it was in sight. One that somebody has turned away
    /// from is left alone.
    pub fn follow(&mut self, moment: f64, known: Known) {
        let (end, was) = (self.end(known[1]), self.moment.replace(moment));
        let goes_on = was.is_some_and(|was| was <= end && moment >= was);
        if goes_on && moment > end - self.span * 0.01 && was.is_some_and(|w| w > end - self.span) {
            self.look(moment + self.span * 0.01, known);
        }
    }

    pub fn show_now(&mut self) {
        (self.end, self.about, self.moment) = (None, None, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: Known = [0.0, 80_000.0];

    fn settle(sight: &mut Sight, known: Known) {
        (0..100).for_each(|_| sight.glide(0.05, known));
        assert!(!sight.is_moving());
    }

    #[test]
    fn one_looks_closer_at_what_one_points_at() {
        let mut sight = Sight::default();
        (0..20).for_each(|_| sight.zoom(1.4, 0.0, DAY));
        settle(&mut sight, DAY);
        assert_eq!((sight.span(), sight.end(DAY[1])), (MOST, DAY[1]), "all of it, up to now");
        // a quarter from the right
        let at = |sight: &Sight| sight.end(DAY[1]) - sight.span() * 0.25;
        let time = at(&sight);
        for _ in 0..12 {
            sight.zoom(1.0 / 1.4, 0.25, DAY);
            (0..3).for_each(|_| sight.glide(0.016, DAY));
            assert!((at(&sight) - time).abs() < 1e-6, "also on the way there");
        }
        settle(&mut sight, DAY);
        assert!(sight.span() < 2000.0 && sight.is_away() && (at(&sight) - time).abs() < 1e-6);
        // and further away again until now is at its end
        (0..20).for_each(|_| sight.zoom(1.4, 0.25, DAY));
        settle(&mut sight, DAY);
        assert!(!sight.is_away());
    }

    #[test]
    fn one_goes_far_and_sees_it_come_from_that_side() {
        let mut sight = Sight::default();
        sight.center(5000.0, DAY);
        assert_eq!(sight.end(DAY[1]), 5150.0);
        let seen: Vec<f64> = (0..60)
            .map(|_| {
                sight.glide(1.0 / 60.0, DAY);
                sight.seen(DAY[1])
            })
            .collect();
        assert!(seen[0] < 5150.0 + 300.0 * FAR && seen.windows(2).all(|pair| pair[1] <= pair[0]));
        assert!(seen[59] == 5150.0 && !sight.is_moving());
        assert_eq!((sight.after(5150.0, DAY[1]), sight.after(4925.0, DAY[1])), (0.0, 0.75));
        sight.stretch([10_000.0, 13_600.0], DAY);
        assert_eq!((sight.span(), sight.seen(DAY[1])), (3600.0, 13_600.0));
    }

    #[test]
    fn beside_now_it_stays_with_now_and_never_leaves_what_is_known() {
        let mut sight = Sight::default();
        sight.zoom(0.5, 0.01, DAY);
        settle(&mut sight, DAY);
        assert_eq!((sight.span(), sight.end(90_000.0)), (150.0, 90_000.0));
        (0..2000).for_each(|_| sight.slide(-0.5, DAY));
        assert_eq!(sight.end(DAY[1]), 15.0, "a little of what is known is always in sight");
        (0..2000).for_each(|_| sight.slide(0.5, DAY));
        assert!(!sight.is_away());
    }

    #[test]
    fn one_can_look_closer_at_a_record_that_is_shorter_than_what_one_sees() {
        let known = [79_000.0, 80_000.0];
        let mut sight = Sight::default();
        (0..20).for_each(|_| sight.zoom(1.4, 0.0, known));
        settle(&mut sight, known);
        // at its very beginning, almost at the right end
        let after = 1000.0 / MOST + 0.02;
        let time = 80_000.0 - after * MOST;
        (0..20).for_each(|_| sight.zoom(1.0 / 1.4, after, known));
        settle(&mut sight, known);
        let at = sight.end(80_000.0) - after * sight.span();
        assert!((at - time).abs() < 1800.0 && (0.0..80_000.0).contains(&at), "{at} {time}");
    }

    #[test]
    fn it_goes_with_a_moment_until_one_turns_away() {
        let mut sight = Sight::default();
        sight.reveal(5000.0, DAY);
        assert!((5000.0..5300.0).contains(&sight.end(DAY[1])));
        for second in 0..1000 {
            sight.follow(5000.0 + f64::from(second), DAY);
        }
        let end = sight.end(DAY[1]);
        assert!((5999.0..6010.0).contains(&end), "{end}");
        sight.slide(-3.0, DAY);
        let end = sight.end(DAY[1]);
        (1000..1500).for_each(|second| sight.follow(5000.0 + f64::from(second), DAY));
        assert_eq!(sight.end(DAY[1]), end);
    }
}
