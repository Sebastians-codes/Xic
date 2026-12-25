//! Getting about on the timeline: scrolled along, closer and further away,
//! by the bar under it, and by what plays.

use super::span::glide;
use super::*;
use crate::config::SCROLL_STEP;
use crate::services::xlip::film::Stills;

/// A step of a wheel moves it by this much of what is shown.
const NOTCH: f64 = 1.0 / 12.0;
/// Pulled this far past an end, it moves as fast as it does, which is this
/// much of what is shown in a second.
const PULL_PX: f64 = 80.0;
const PULL: f64 = 1.4;
/// Less than this in a second is not seen between two pictures.
const EVEN_PX: f64 = 40.0;

/// Where what plays is, between its pictures too.
#[derive(Default)]
pub struct Head {
    at: f64,
    /// Where its last picture was, and when that came.
    told: Option<(f64, Instant)>,
}

impl Head {
    pub fn tell(&mut self, at: f64) {
        self.told = Some((at, Instant::now()));
    }

    pub fn put(&mut self, at: f64) {
        *self = Head { at, told: None };
    }
}

/// Whether that is on the timeline.
pub fn is_timeline(act: Act) -> bool {
    let of_strip = matches!(act, Act::Strip | Act::Ruler | Act::Start | Act::End | Act::Piece(_) | Act::PickCut(_) | Act::CutEdge(..) | Act::Seam(_) | Act::Meet(_) | Act::MeetEnd(..) | Act::Opening(_));
    of_strip || matches!(act, Act::Lane(_) | Act::Corner(_) | Act::PartStart | Act::PartEnd | Act::Blocks(_) | Act::Block(..) | Act::BlockEnd(..) | Act::Roll | Act::RollEnd(_))
}

impl Panel {
    /// Where the clip is, as it is shown.
    pub fn place(&self) -> f64 {
        if self.playing { self.head.at } else { self.at }
    }

    /// The part of the clip the timeline shows.
    pub fn shown(&self, of: &Source) -> Span {
        self.roll.shown(of.length)
    }

    /// Whether there is a timeline to be seen.
    pub(super) fn has_timeline(&self) -> bool {
        self.large || self.tab.edits()
    }

    /// `steps` closer, or further away, with `at` where it is seen now.
    pub(super) fn zoom(&mut self, at: f64, steps: f64) {
        let Some(of) = self.source() else { return };
        let along = self.shown(&of).along(at);
        let to = self.roll.to(of.length).zoomed((at, along), steps, of.length);
        self.look_at(to, &of);
    }

    /// The same about the picture shown, or the middle if that is not in
    /// sight.
    pub(super) fn zoom_here(&mut self, steps: f64) {
        self.zoom(self.middle(), steps);
    }

    fn middle(&self) -> f64 {
        let Some(of) = self.source() else { return 0.0 };
        let shown = self.shown(&of);
        Some(self.place()).filter(|at| shown.holds(*at)).unwrap_or((shown.0 + shown.1) / 2.0)
    }

    /// All of the clip, or from all of it the part picked or what is around
    /// the picture shown.
    pub(super) fn all_or_close(&mut self) {
        let Some(of) = self.source() else { return };
        let all = self.spans();
        let picked = all.first().zip(all.last()).map(|(first, last)| (first.0, last.1)).or(self.part().map(|q| (q.from, q.to))).or(self.picked_span(&of));
        let to = match (self.roll.is_all(), picked) {
            (false, _) => Span::all(&of),
            (true, Some((a, b))) => Span::about(((a + b) / 2.0, 0.5), (b - a) * 1.25, of.length),
            (true, None) => Span::about((self.at, 0.5), of.length / 6.0, of.length),
        };
        self.look_at(to, &of);
    }

    /// The user wants to see that part.
    pub(super) fn look_at(&mut self, span: Span, of: &Source) {
        self.roll.go(span, of.length);
        self.roll.by_hand(self.place(), of.length);
    }

    /// The bar under the strip, or how close it is, is pulled to `x`.
    pub(super) fn pull_roll(&mut self, hold: Hold, track: Rect, x: f64) {
        let Some(of) = self.source() else { return };
        let share = ((x - track.x as f64) / track.w.max(1) as f64).clamp(0.0, 1.0);
        let (at, now) = (share * of.length, self.roll.to(of.length));
        let to = match hold {
            Hold::Roll(grip) => Span(at - grip, at - grip + now.length()).within(of.length),
            Hold::RollEnd(start) => now.pulled(start, at, of.length),
            Hold::Closer => {
                let middle = self.middle();
                Span::about((middle, self.shown(&of).along(middle)), Span::as_close(share, of.length), of.length)
            }
            _ => return,
        };
        self.roll.put(to, of.length);
        self.roll.by_hand(self.place(), of.length);
    }

    /// A press on that bar: how far into the part shown it is held. Beside the
    /// part, that comes to the pointer first.
    pub(super) fn grip(&mut self, track: Rect, x: f64) -> Hold {
        let Some(of) = self.source() else { return Hold::Roll(0.0) };
        let (at, now) = (Span::all(&of).second(track, x), self.roll.to(of.length));
        if now.holds(at) {
            return Hold::Roll(at - now.0);
        }
        self.look_at(Span::about((at, 0.5), now.length(), of.length), &of);
        Hold::Roll(at - self.roll.to(of.length).0)
    }

    /// A picture came while it plays.
    pub(super) fn plays_on(&mut self, at: f64) {
        self.at = at;
        self.head.tell(at);
    }

    /// Per frame: what plays goes on, and the timeline to where it is to be.
    pub(super) fn step_roll(&mut self, dt: f64) -> bool {
        let Some(of) = self.source() else { return false };
        if self.playing {
            let was = self.head.at;
            if let Some((at, came)) = self.head.told {
                let rate = self.edit(&of).speed_at(at);
                self.head.at = glide(was, (at, came.elapsed().as_secs_f64()), rate, dt).clamp(0.0, of.length);
            }
            if self.has_timeline() {
                self.roll.follow(self.head.at, dt, of.length);
            }
            return self.roll.step(dt, of.length) || self.head.at != was;
        }
        self.roll.step(dt, of.length)
    }

    /// Whether the timeline moves by itself, or what plays does on it faster
    /// than its pictures come.
    pub(super) fn rolls(&self) -> bool {
        let runs = || {
            let Some(of) = self.source() else { return false };
            self.strip.0 as f64 / self.shown(&of).length() * self.edit(&of).speed_at(self.at) > EVEN_PX
        };
        self.roll.moves() || self.pull.is_some() || (self.playing && self.has_timeline() && runs())
    }
}

impl AppState {
    /// Scrolled over xlip by `value`, down or to the right: along the timeline
    /// or with Ctrl closer to it, elsewhere as a wheel's steps.
    pub(in crate::app) fn xlip_scroll(&mut self, value: f64, sideways: bool) {
        let over = self.hit_at().and_then(|h| if let Target::Clip(act) = h.target { Some((act, h.track)) } else { None });
        let Some(over) = over.filter(|o| is_timeline(o.0)) else {
            if !sideways {
                self.scroll_acc += value;
                let steps = (self.scroll_acc / SCROLL_STEP).trunc();
                self.scroll_acc -= steps * SCROLL_STEP;
                if steps != 0.0 {
                    self.xlip_wheel(steps as i32);
                }
            }
            return;
        };
        let closer = self.keyboard.ctrl() && !sideways;
        self.scroll_timeline(over, self.pointer.map_or(0.0, |p| p.x), value, closer);
    }

    fn scroll_timeline(&mut self, (act, track): (Act, Rect), x: f64, value: f64, closer: bool) {
        let fingers = self.by_fingers;
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let Some(of) = p.source() else { return };
        if closer {
            let on_bar = matches!(act, Act::Roll | Act::RollEnd(_));
            let at = if on_bar { p.middle() } else { p.second(track, x) };
            p.zoom(at, -value / SCROLL_STEP);
        } else if p.roll.is_all() {
            p.note = "Hold Ctrl and scroll to get closer".into();
        } else if fingers {
            // The strip goes with them.
            let to = p.roll.to(of.length).moved(value / track.w.max(1) as f64, of.length);
            p.roll.put(to, of.length);
            p.roll.by_hand(p.place(), of.length);
        } else {
            let to = p.roll.to(of.length).moved(value / SCROLL_STEP * NOTCH, of.length);
            p.look_at(to, &of);
        }
        self.dirty_xlip();
    }

    /// Something is pulled past an end of what is shown: there is more to
    /// come, for as long as it is held there.
    pub(super) fn step_pull(&mut self, dt: f64) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let (Some((x, y)), Some((_, track)), Some(of)) = (p.pull, p.hold, p.source()) else {
            p.pull = None;
            return;
        };
        let past = (x - track.right() as f64).max(0.0) - (track.x as f64 - x).max(0.0);
        let was = p.shown(&of);
        p.roll.put(was.moved((past / PULL_PX).clamp(-1.0, 1.0) * PULL * dt, of.length), of.length);
        if dt > 0.0 && p.shown(&of) == was {
            // That was all.
            p.pull = None;
        } else {
            self.xlip_motion(x, y);
        }
    }

    /// Looks for the pictures the timeline lacks.
    pub(super) fn film(&mut self) {
        let Xlip { panel: Some(p), worker: Some(w), .. } = &mut self.xlip else { return };
        let Some(o) = self.outs.get(p.out).filter(|o| o.screen_w != 0 && p.tab != Tab::Recorder) else { return };
        let shape = p.shape(o.screen(), &self.panels);
        let r = if p.large { shape.large().strip } else { shape.strip };
        p.strip = (r.w, r.h);
        let new = p.renew(Some(w));
        let Some(of) = p.source() else { return };
        let seen = if of.is_sound() { Vec::new() } else { p.seen_of(p.roll.to(of.length), p.strip.0) };
        if let Some((path, length, batch)) = p.reels.due(&seen, p.strip.1) {
            let turn = w.film(Stills { path: path.clone(), apart: reel::apart(batch.level, length), first: batch.first, count: batch.count });
            p.reels.asked(path, turn, batch);
        }
        if new {
            self.replay();
        }
    }

    /// The keys that go somewhere on the timeline; true if it was one.
    pub(super) fn nav_key(&mut self, key: &Key) -> bool {
        let far = self.keyboard.shift();
        let Some(p) = self.xlip.panel.as_mut().filter(|p| p.has_timeline()) else { return false };
        let Some(of) = p.source() else { return false };
        let edit = p.edit(&of);
        let (mixes, tracks) = (p.mixes(), p.mixes() && p.track().is_some());
        match key {
            Key::Left | Key::Right if far => self.go_to(self.xlip_at() + if *key == Key::Right { 1.0 } else { -1.0 }),
            // (There they are how loud a track is.)
            Key::Left | Key::Right if !mixes => self.step_picture(*key == Key::Right),
            Key::Up | Key::Down if far && !tracks => {
                if !self.go_to_beat(*key == Key::Down) {
                    self.xlip_note("There is no music with a beat");
                }
            }
            Key::Up | Key::Down if !tracks => self.go_to_edge(*key == Key::Down),
            Key::Home => self.go_to(edit.start),
            Key::End => self.go_to(edit.end),
            Key::PageUp | Key::PageDown => {
                let to = p.roll.to(of.length).moved(if *key == Key::PageDown { 0.9 } else { -0.9 }, of.length);
                p.look_at(to, &of);
            }
            Key::Text(t) if t == "z" => p.all_or_close(),
            _ => return false,
        }
        true
    }

    fn xlip_at(&self) -> f64 {
        self.xlip.panel.as_ref().map_or(0.0, |p| p.at)
    }

    /// Goes to `at`, with that in sight.
    pub(super) fn go_to(&mut self, at: f64) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let Some(of) = p.source() else { return };
        let at = at.clamp(0.0, of.length);
        p.roll.show(at, of.length);
        self.seek(at);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, drawn, hit, OF};
    use super::*;

    /// On its Edit tab, showing 10 to 16 of its 30 seconds.
    fn close() -> AppState {
        let mut app = app(2);
        app.xlip_act(Tab::Edit.act());
        let p = panel(&mut app);
        (p.at, p.seek, p.strip) = (12.0, None, (1008, 100));
        p.roll.put(Span(10.0, 16.0), OF.length);
        app
    }

    fn panel(app: &mut AppState) -> &mut Panel {
        app.xlip.panel.as_mut().unwrap()
    }

    fn to(app: &mut AppState) -> Span {
        panel(app).roll.to(OF.length)
    }

    fn near(a: Span, b: Span) -> bool {
        (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6
    }

    #[test]
    fn a_wheel_goes_along_and_with_ctrl_closer_to_what_is_under_the_pointer() {
        let mut app = close();
        let strip = hit(&app, Act::Strip);
        let on = (Act::Strip, strip.track);
        let x = strip.track.x as f64 + strip.track.w as f64 * 0.75;
        app.scroll_timeline(on, x, 15.0, false);
        assert!(near(to(&mut app), Span(10.75, 16.75)));
        assert!(near(panel(&mut app).shown(&OF), Span(10.0, 16.0)), "it goes there gently");
        app.scroll_timeline(on, x, -15.0, false);
        app.scroll_timeline(on, x, -30.0, true);
        let now = to(&mut app);
        assert!(now.length() < 3.2 && (now.second(strip.track, x) - 14.5).abs() < 1e-6, "{now:?}");
        // Neither end is gone past.
        (0..99).for_each(|_| app.scroll_timeline(on, x, 40.0, false));
        assert!((to(&mut app).1 - 30.0).abs() < 1e-9);
    }

    #[test]
    fn under_fingers_the_strip_goes_with_them_at_once() {
        let mut app = close();
        app.by_fingers = true;
        let strip = hit(&app, Act::Strip);
        app.scroll_timeline((Act::Strip, strip.track), 0.0, strip.track.w as f64 / 6.0, false);
        assert!(near(panel(&mut app).shown(&OF), Span(11.0, 17.0)));
    }

    #[test]
    fn with_all_in_sight_scrolling_says_how_to_get_closer() {
        let mut app = close();
        panel(&mut app).roll = Roll::default();
        let on = (Act::Strip, Rect::new(0, 0, 100, 10));
        app.scroll_timeline(on, 50.0, 15.0, false);
        assert!(panel(&mut app).roll.is_all() && panel(&mut app).note.contains("Ctrl"));
    }

    #[test]
    fn the_bar_is_pulled_along_and_by_its_ends() {
        let mut app = close();
        let (bar, end, start) = (hit(&app, Act::Roll), hit(&app, Act::RollEnd(false)), hit(&app, Act::RollEnd(true)));
        let x = |t: f64| bar.track.x as f64 + t / OF.length * bar.track.w as f64;
        // Held in its middle, a second further on.
        app.xlip_press(bar, x(13.0), 0.0);
        assert!(near(to(&mut app), Span(10.0, 16.0)), "a press alone moves nothing");
        app.xlip_motion(x(14.0), 0.0);
        assert!(near(panel(&mut app).shown(&OF), Span(11.0, 17.0)));
        app.xlip_motion(x(-50.0), 0.0);
        assert!(near(to(&mut app), Span(0.0, 6.0)));
        app.xlip_motion(x(13.0), 0.0);
        assert!(app.xlip_release());
        app.xlip_press(end, x(16.0), 0.0);
        app.xlip_motion(x(12.0), 0.0);
        app.xlip_release();
        assert!(near(to(&mut app), Span(10.0, 12.0)));
        app.xlip_press(start, x(10.0), 0.0);
        app.xlip_motion(x(0.0), 0.0);
        app.xlip_release();
        assert!(near(to(&mut app), Span(0.0, 12.0)));
        // Beside it, it comes to the pointer.
        app.xlip_press(bar, x(20.0), 0.0);
        assert!(near(to(&mut app), Span(14.0, 26.0)));
        app.xlip_release();
        // None of that went anywhere in the clip or changed it.
        assert_eq!((panel(&mut app).at, panel(&mut app).seek), (12.0, None));
        assert!(panel(&mut app).edit(&OF).is_none(&OF));
    }

    #[test]
    fn what_plays_is_followed_until_the_user_looks_elsewhere() {
        let mut app = close();
        let p = panel(&mut app);
        p.playing = true;
        p.head.put(12.0);
        p.roll.plays(12.0, OF.length);
        let play = |p: &mut Panel, from: f64, seconds: f64| {
            for n in 0..(seconds * 60.0) as usize {
                p.head = Head { at: from + n as f64 / 60.0, told: None };
                p.step_roll(1.0 / 60.0);
            }
        };
        play(p, 12.0, 8.0);
        assert!(p.shown(&OF).holds(20.0) && p.shown(&OF).0 > 14.0, "{:?}", p.roll);
        p.look_at(Span(2.0, 8.0), &OF);
        play(p, 20.0, 2.0);
        assert!(near(p.shown(&OF), Span(2.0, 8.0)));
    }

    #[test]
    fn it_wakes_for_what_plays_only_where_that_can_be_seen_to_move() {
        let mut app = close();
        assert!(!panel(&mut app).rolls());
        panel(&mut app).playing = true;
        assert!(panel(&mut app).rolls());
        // Slower than a pixel for each picture, the pictures are enough.
        panel(&mut app).roll = Roll::default();
        assert!(!panel(&mut app).rolls());
        panel(&mut app).roll.put(Span(10.0, 16.0), OF.length);
        app.xlip_act(Tab::Clips.act());
        assert!(!panel(&mut app).rolls(), "there is no timeline");
    }

    #[test]
    fn keys_go_along_the_clip_and_not_to_another_one() {
        let mut app = close();
        panel(&mut app).change(|e, of| {
            e.set_start(2.0);
            e.set_end(27.0, of);
        });
        app.xlip_key(Key::Right);
        assert!((panel(&mut app).at - 12.0 - 1.0 / 60.0).abs() < 1e-9);
        app.xlip_key(Key::End);
        assert_eq!(panel(&mut app).at, 27.0);
        assert!(to(&mut app).holds(27.0));
        app.xlip_key(Key::Home);
        assert_eq!(panel(&mut app).at, 2.0);
        assert!(to(&mut app).holds(2.0));
        let was = to(&mut app);
        app.xlip_key(Key::PageDown);
        assert!((to(&mut app).0 - was.0 - 5.4).abs() < 1e-6);
        app.xlip_key(Key::Text("z".into()));
        assert!(panel(&mut app).roll.is_all());
        panel(&mut app).pick = Pick::Part(4.0, 8.0);
        app.xlip_key(Key::Text("z".into()));
        assert!(near(to(&mut app), Span(3.5, 8.5)));
        assert_eq!(panel(&mut app).sel, 0);
    }

    #[test]
    fn the_bar_is_easy_to_hit() {
        assert!(hit(&close(), Act::Roll).area.h >= 14);
    }

    #[test]
    fn how_close_it_is_is_pulled_on_a_slider_and_all_is_one_press_away() {
        let mut app = close();
        let slider = hit(&app, Act::Closer);
        let right = slider.track.right() as f64;
        app.xlip_press(slider, right, 0.0);
        app.xlip_release();
        let now = to(&mut app);
        assert!((now.length() - 0.25).abs() < 1e-6 && now.holds(12.0), "{now:?}");
        app.xlip_act(Act::All);
        assert!(panel(&mut app).roll.is_all());
        while panel(&mut app).step_roll(1.0 / 60.0) {}
        assert!(!drawn(&app, 1600).iter().any(|h| h.target == Target::Clip(Act::All)), "nothing is left to show");
    }
}
