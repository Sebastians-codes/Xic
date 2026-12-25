//! Which part of the clip the strip and the lanes show: all of it, or less,
//! to pick a place more exactly. Pure.

use super::*;

/// The least shown, in seconds: a picture is then as wide as a thumb.
const LEAST: f64 = 0.25;
/// How much closer one step of the wheel is.
const CLOSER: f64 = 1.25;

/// From and to, in seconds of the clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span(pub f64, pub f64);

impl Span {
    pub fn all(of: &Source) -> Self {
        Span(0.0, of.length)
    }

    pub fn length(&self) -> f64 {
        (self.1 - self.0).max(1e-3)
    }

    pub fn holds(&self, t: f64) -> bool {
        (self.0..=self.1).contains(&t)
    }

    /// How far along it `t` is, 0 to 1 within it.
    pub fn along(&self, t: f64) -> f64 {
        (t - self.0) / self.length()
    }

    /// The second at `x` on `track`, which shows it.
    pub fn second(&self, track: Rect, x: f64) -> f64 {
        let along = ((x - track.x as f64) / track.w.max(1) as f64).clamp(0.0, 1.0);
        self.0 + along * self.length()
    }

    /// `wide` long, or as near to that as it can be, with `at` that share along
    /// it.
    pub fn about((at, along): (f64, f64), wide: f64, length: f64) -> Self {
        let wide = wide.clamp(LEAST.min(length), length);
        let from = at - along.clamp(0.0, 1.0) * wide;
        Span(from, from + wide).within(length)
    }

    /// `steps` closer, or further away.
    pub fn zoomed(&self, about: (f64, f64), steps: f64, length: f64) -> Self {
        Self::about(about, self.length() * CLOSER.powf(-steps), length)
    }

    /// How close it is, from 0 for all to 1 for as close as it gets.
    pub fn closeness(&self, length: f64) -> f64 {
        if length <= LEAST { 0.0 } else { ((length / self.length()).ln() / (length / LEAST).ln()).clamp(0.0, 1.0) }
    }

    /// The other way round: how long it is that close.
    pub fn as_close(closeness: f64, length: f64) -> f64 {
        length * (LEAST.min(length) / length).powf(closeness.clamp(0.0, 1.0))
    }

    /// With its start, or its end, pulled to `at`.
    pub fn pulled(&self, start: bool, at: f64, length: f64) -> Self {
        let least = LEAST.min(length);
        match start {
            true => Span(at.clamp(0.0, self.1 - least), self.1),
            false => Span(self.0, at.clamp(self.0 + least, length)),
        }
    }

    /// Moved by that much of itself.
    pub fn moved(&self, share: f64, length: f64) -> Self {
        let by = share * self.length();
        Span(self.0 + by, self.1 + by).within(length)
    }

    pub fn within(&self, length: f64) -> Self {
        let wide = self.length().min(length);
        let from = self.0.clamp(0.0, length - wide);
        Span(from, from + wide)
    }
}

/// How far along what is shown the playing picture goes before the rest moves
/// on under it instead.
const LINE: f64 = 0.6;
/// How long each half of the way takes to be mostly gone, in seconds.
const LAG: f64 = 0.04;
/// The furthest it may be while it is followed.
const FAR: f64 = 0.95;

/// The part that is shown, on its way to the one that is to be; `None` is all.
#[derive(Clone, Copy, Debug)]
pub struct Roll {
    shown: Option<Span>,
    /// What is shown goes after this, and this to where it is to be: so it
    /// gathers speed as gently as it slows down.
    leads: Option<Span>,
    to: Option<Span>,
    /// What plays is kept in sight, no further along than this.
    follows: bool,
    line: f64,
}

impl Default for Roll {
    fn default() -> Self {
        Roll { shown: None, leads: None, to: None, follows: true, line: LINE }
    }
}

impl Roll {
    pub fn shown(&self, length: f64) -> Span {
        self.shown.unwrap_or(Span(0.0, length))
    }

    /// Where it is going, or is.
    pub fn to(&self, length: f64) -> Span {
        self.to.unwrap_or(Span(0.0, length))
    }

    /// What is shown if it is not all.
    pub fn part(&self) -> Option<Span> {
        self.shown
    }

    /// Whether it shows all, or is about to.
    pub fn is_all(&self) -> bool {
        self.to.is_none()
    }

    pub fn moves(&self) -> bool {
        self.shown != self.to || self.leads != self.to
    }

    /// Goes there, gently.
    pub fn go(&mut self, to: Span, length: f64) {
        self.to = (to.length() < length - 1e-6).then_some(to);
    }

    /// Is there: a hand moves it.
    pub fn put(&mut self, to: Span, length: f64) {
        self.go(to, length);
        (self.shown, self.leads) = (self.to, self.to);
    }

    /// Goes no further than needed to show `at`, with some of what is before
    /// and after it.
    pub fn show(&mut self, at: f64, length: f64) {
        let to = self.to(length);
        let along = to.along(at);
        if !(0.05..=0.95).contains(&along) {
            let by = along - along.clamp(0.1, 0.9);
            // From far away, it is in the middle.
            let by = if by.abs() > 1.0 { along - 0.5 } else { by };
            self.go(to.moved(by, length), length);
        }
    }

    /// The user moved it, with what plays at `at`: that is followed on from
    /// where it is now, and not at all while it is out of sight.
    pub fn by_hand(&mut self, at: f64, length: f64) {
        let along = self.to(length).along(at);
        self.follows = (0.0..=1.0).contains(&along);
        self.line = along.clamp(LINE, FAR);
    }

    /// Keeps what plays at `at` in sight.
    pub fn follow(&mut self, at: f64, dt: f64, length: f64) {
        if self.to.is_none() {
            return;
        }
        if !self.follows {
            self.by_hand(at, length);
        }
        if self.follows {
            self.line = LINE + (self.line - LINE) * (-dt / 1.5).exp();
            let to = self.to(length);
            let by = match to.along(at) {
                // Over a cut, or begun elsewhere.
                along if !(0.0..=1.0).contains(&along) => along - 0.1,
                along => (along - self.line).max(0.0),
            };
            self.go(to.moved(by, length), length);
        }
    }

    /// Plays from `at`, wherever that is.
    pub fn plays(&mut self, at: f64, length: f64) {
        self.by_hand(at, length);
        self.follows = true;
    }

    /// A frame later; true if it moved.
    pub fn step(&mut self, dt: f64, length: f64) -> bool {
        if !self.moves() {
            return false;
        }
        let all = Span(0.0, length);
        let part = |of: Option<Span>| of.unwrap_or(all);
        // Exact for frames of any length: two of these, one after the other.
        let (now, leads, to) = (part(self.shown), part(self.leads), part(self.to));
        let along = dt / LAG;
        let left = (-along).exp();
        let each = |now: f64, leads: f64, to: f64| (to + ((now - to) + (leads - to) * along) * left, to + (leads - to) * left);
        let (a, b) = (each(now.0, leads.0, to.0), each(now.1, leads.1, to.1));
        // A quarter of a pixel of a wide strip.
        let near = (b.0 - a.0) / 5000.0;
        let there = [a.0 - to.0, a.1 - to.0, b.0 - to.1, b.1 - to.1].iter().all(|off| off.abs() < near);
        (self.shown, self.leads) = if there { (self.to, self.to) } else { (Some(Span(a.0, b.0)), Some(Span(a.1, b.1))) };
        true
    }
}

/// How long a picture may be late before what plays waits for it.
const LATE: f64 = 0.066;

/// Where what plays is now, a frame of `dt` after it was at `head`: between
/// two pictures too. The last one was of `told`, `since` ago, and `rate`
/// seconds of the clip pass in one.
pub fn glide(head: f64, (told, since): (f64, f64), rate: f64, dt: f64) -> f64 {
    let due = told + rate * since.min(LATE);
    let next = head + rate * dt;
    // Over a cut it is there at once.
    if (due - next).abs() > 0.2 * rate.max(1.0) { due } else { next + (due - next) * (1.0 - (-dt / 0.1).exp()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACK: Rect = Rect { x: 100, y: 0, w: 1000, h: 10 };

    /// A frame at 60 Hz.
    const DT: f64 = 1.0 / 60.0;

    #[test]
    fn what_is_under_the_pointer_stays_there() {
        let all = Span(0.0, 30.0);
        let at = all.second(TRACK, 350.0);
        let close = all.zoomed((at, all.along(at)), 5.0, 30.0);
        assert!(close.length() < 10.0 && (close.second(TRACK, 350.0) - at).abs() < 1e-9, "{close:?}");
        assert_eq!(close.zoomed((at, close.along(at)), -9.0, 30.0), all);
        // On the way there too, however far it is.
        let mut roll = Roll::default();
        roll.go(close, 30.0);
        while roll.step(DT, 30.0) {
            assert!((roll.shown(30.0).second(TRACK, 350.0) - at).abs() < 1e-9, "{roll:?}");
        }
        assert_eq!(roll.part(), Some(close));
    }

    #[test]
    fn a_step_of_the_wheel_gathers_speed_and_slows_down_alike_at_any_rate() {
        let go = |hz: f64| {
            let mut roll = Roll::default();
            roll.put(Span(5.0, 10.0), 30.0);
            roll.go(Span(6.0, 11.0), 30.0);
            let mut at = vec![5.0];
            while roll.step(1.0 / hz, 30.0) {
                at.push(roll.shown(30.0).0);
            }
            at
        };
        let (slow, fast) = (go(60.0), go(240.0));
        let steps: Vec<f64> = fast.windows(2).map(|w| w[1] - w[0]).collect();
        let most = steps.iter().copied().fold(0.0, f64::max);
        assert!(steps[0] < most / 5.0 && steps.iter().all(|s| *s >= 0.0), "{steps:?}");
        assert!((slow[6] - fast[24]).abs() < 1e-6, "as far after a tenth of a second");
        assert!(slow.len() < 30, "{}", slow.len());
    }

    #[test]
    fn it_never_leaves_the_clip_nor_gets_closer_than_can_be_seen() {
        let close = Span(0.0, 30.0).zoomed((29.9, 0.99), 99.0, 30.0);
        assert!((close.length() - LEAST).abs() < 1e-9 && close.1 <= 30.0);
        assert!((close.moved(9.0, 30.0).1 - 30.0).abs() < 1e-9);
        assert_eq!(close.moved(-1e4, 30.0).0, 0.0);
        // A clip shorter than that is shown whole.
        assert_eq!(Span(0.0, 0.1).zoomed((0.0, 0.0), 3.0, 0.1), Span(0.0, 0.1));
    }

    #[test]
    fn how_close_it_is_can_be_set_and_an_end_pulled() {
        for closeness in [0.0, 0.3, 1.0] {
            let wide = Span::as_close(closeness, 30.0);
            assert!((Span(0.0, wide).closeness(30.0) - closeness).abs() < 1e-9);
        }
        assert_eq!((Span::as_close(0.0, 30.0), Span(0.0, 0.1).closeness(0.1)), (30.0, 0.0));
        let span = Span(5.0, 10.0);
        assert_eq!((span.pulled(true, 7.0, 30.0), span.pulled(false, 7.0, 30.0)), (Span(7.0, 10.0), Span(5.0, 7.0)));
        assert_eq!((span.pulled(true, 12.0, 30.0), span.pulled(false, 99.0, 30.0)), (Span(10.0 - LEAST, 10.0), Span(5.0, 30.0)));
    }

    /// Plays from `at` for so many seconds and says how the view moved in each
    /// frame.
    fn play(roll: &mut Roll, mut at: f64, seconds: f64) -> (f64, Vec<f64>) {
        let mut moved = Vec::new();
        for _ in 0..(seconds / DT) as usize {
            let was = roll.shown(30.0).0;
            at += DT;
            roll.follow(at, DT, 30.0);
            roll.step(DT, 30.0);
            moved.push(roll.shown(30.0).0 - was);
            assert!(roll.shown(30.0).holds(at), "{at} {roll:?}");
        }
        (at, moved)
    }

    #[test]
    fn what_plays_stays_in_sight_and_the_rest_glides_on_under_it() {
        let mut roll = Roll::default();
        roll.put(Span(5.0, 10.0), 30.0);
        roll.plays(6.0, 30.0);
        let (at, moved) = play(&mut roll, 6.0, 10.0);
        // It stands until what plays is well along, and never jumps.
        assert!(moved[..100].iter().all(|m| *m == 0.0));
        assert!(moved.iter().all(|m| (0.0..=DT * 1.2).contains(m)), "{moved:?}");
        let along = roll.shown(30.0).along(at);
        assert!((0.55..0.65).contains(&along), "{along}");
        // At the end of the clip it stands again.
        play(&mut roll, at, 13.0);
        assert_eq!(roll.part(), Some(Span(25.0, 30.0)));
    }

    #[test]
    fn a_view_moved_away_by_hand_is_not_pulled_back() {
        let mut roll = Roll::default();
        roll.put(Span(5.0, 10.0), 30.0);
        roll.plays(6.0, 30.0);
        roll.go(Span(12.0, 17.0), 30.0);
        roll.by_hand(6.0, 30.0);
        while roll.step(DT, 30.0) {}
        for at in [6.0, 9.0, 11.9] {
            roll.follow(at, DT, 30.0);
            assert_eq!(roll.part(), Some(Span(12.0, 17.0)));
        }
        // Once what plays comes into sight it is followed again.
        play(&mut roll, 12.1, 6.0);
        // Moved with it still in sight, it goes on from where it is.
        roll.put(Span(16.0, 21.0), 30.0);
        roll.by_hand(20.0, 30.0);
        let (_, moved) = play(&mut roll, 20.0, 1.0);
        assert!(moved.iter().all(|m| (0.0..DT * 2.5).contains(m)), "{moved:?}");
        // Played from elsewhere, it goes there.
        roll.plays(3.0, 30.0);
        roll.follow(3.0, DT, 30.0);
        assert!(roll.to(30.0).holds(3.0));
    }

    #[test]
    fn a_place_out_of_sight_is_brought_into_it_and_one_in_sight_moves_nothing() {
        let mut roll = Roll::default();
        roll.put(Span(5.0, 10.0), 30.0);
        roll.show(7.0, 30.0);
        assert!(!roll.moves());
        roll.show(10.1, 30.0);
        assert!((roll.to(30.0).along(10.1) - 0.9).abs() < 1e-9);
        roll.show(25.0, 30.0);
        assert!((roll.to(30.0).along(25.0) - 0.5).abs() < 1e-9);
        roll.show(30.0, 30.0);
        assert!((roll.to(30.0).1 - 30.0).abs() < 1e-9);
    }

    #[test]
    fn what_plays_moves_evenly_between_pictures_that_come_unevenly() {
        // 30 pictures a second, each up to 8 ms late, seen at 120 Hz.
        let (dt, late) = (1.0 / 120.0, [0.0, 0.008, 0.002, 0.007, 0.0, 0.005]);
        let (mut head, mut steps) = (4.0, Vec::new());
        for frame in 1..240 {
            let now = frame as f64 * dt;
            let last = (0..90).rev().find(|n| *n as f64 / 30.0 + late[n % 6] <= now).unwrap();
            let next = glide(head, (4.0 + last as f64 / 30.0, now - (last as f64 / 30.0 + late[last % 6])), 1.0, dt);
            steps.push(next - head);
            head = next;
        }
        assert!(steps.iter().all(|s| (s / dt - 1.0).abs() < 0.15), "{steps:?}");
        assert!((head - 6.0).abs() < 0.02, "{head}");
        // A cut is gone over at once, and late pictures are waited for.
        assert_eq!(glide(4.0, (9.0, 0.0), 1.0, dt), 9.0);
        let mut head = 4.0;
        for frame in 0..600 {
            head = glide(head, (4.0, frame as f64 * dt), 1.0, dt);
        }
        assert!(head < 4.2, "{head}");
    }
}
