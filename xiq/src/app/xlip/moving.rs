//! What is pulled on the strip: a part to another place among the others, the
//! edges of what is cut out, how long two parts are seen together, and how
//! long the clip takes to come out of black and go into it.

use super::*;
use crate::services::xlip::join::Way;
use crate::services::xlip::shots;

/// The clip comes and goes no slower, in tenths of a second.
const SLOWEST: u32 = 50;

impl Panel {
    /// The parts of the clip, where there are several to change places.
    pub(super) fn parts(&self) -> Vec<(f64, f64)> {
        let parts = self.source().filter(|_| !self.large).map_or(Vec::new(), |of| self.edit(&of).parts());
        if parts.len() > 1 { parts } else { Vec::new() }
    }

    /// The strip is pressed at that second: a part that is picked goes with
    /// the pointer, and anywhere else a new one is marked.
    pub(super) fn grab_strip(&mut self, at: f64) -> Hold {
        match self.parts().into_iter().find(|part| self.marks(*part) && (part.0..=part.1).contains(&at)) {
            Some((from, to)) => Hold::Carry { from, to, grip: at - from, at, moved: false },
            None => Hold::Mark(at),
        }
    }

    /// The part `k` is taken by its handle.
    pub(super) fn grab_piece(&mut self, k: u8, at: f64) -> Option<Hold> {
        let (from, to) = *self.parts().get(k as usize)?;
        if !self.marks((from, to)) {
            self.pick = Pick::Part(from, to);
        }
        Some(Hold::Carry { from, to, grip: at - from, at, moved: false })
    }

    /// An edge of a cut, or how its sides meet, is taken hold of at that
    /// second.
    pub(super) fn grab_cut(&mut self, act: Act, at: f64) -> Option<Hold> {
        let (Act::CutEdge(k, _) | Act::Seam(k) | Act::Meet(k) | Act::MeetEnd(k, _)) = act else { return None };
        let cut = *self.edit(&self.source()?).cuts.get(k as usize)?;
        self.pick = Pick::Cut(k as usize);
        Some(match act {
            Act::CutEdge(_, start) => Hold::CutEdge(k, start),
            Act::Seam(_) => Hold::Seam { k, seam: cut.from, at, moved: false },
            Act::MeetEnd(_, start) => Hold::MeetEnd { k, start, way: cut.way },
            _ => {
                let was = if cut.way == Way::Cut { 0.0 } else { cut.takes as f64 / 10.0 };
                Hold::Meet { k, at, was, way: cut.way, moved: false }
            }
        })
    }

    /// The sides of the cut `k` are seen together for so many seconds, the way
    /// they were as they were taken hold of.
    fn meet_for(&mut self, k: usize, way: Way, seconds: f64) {
        self.change(|e, _| {
            if let Some(cut) = e.cuts.get_mut(k) {
                cut.way = way;
                e.overlap(k, seconds);
            }
        });
    }

    /// The pointer is at that second with one of these; returns where the
    /// picture is that shows what it does, or nothing while that is a click.
    fn pull_strip(&mut self, hold: Hold, track: Rect, at: f64) -> Option<f64> {
        let of = self.source()?;
        let edit = self.edit(&of);
        let far = |from: f64| (at - from).abs() / self.shown(&of).length() * track.w as f64 >= DRAG_PX;
        let cut = |k: u8| edit.cuts.get(k as usize).copied();
        match hold {
            Hold::CutEdge(k, start) => {
                self.change(|e, _| e.pull_cut(k as usize, start, at));
                self.beside_cut(k as usize, start)
            }
            Hold::Seam { k, seam, at: pressed, moved } => {
                if !moved && !far(pressed) {
                    return None;
                }
                self.hold = Some((Hold::Seam { k, seam, at: pressed, moved: true }, track));
                self.change(|e, _| e.pull_split(k as usize, seam, at));
                self.beside_cut(k as usize, at < seam)
            }
            Hold::Meet { k, at: pressed, was, way, moved } => {
                if !moved && !far(pressed) {
                    return None;
                }
                self.hold = Some((Hold::Meet { k, at: pressed, was, way, moved: true }, track));
                let by = (at - pressed) / edit.speed_at(cut(k)?.to + 1e-3);
                self.meet_for(k as usize, way, if was == 0.0 { by.abs() } else { was + by });
                self.in_meeting(k as usize)
            }
            Hold::MeetEnd { k, start, way } => {
                let cut = cut(k)?;
                let own = if start { cut.from - at } else { at - cut.to };
                let speed = edit.speed_at(if start { cut.from - 1e-3 } else { cut.to + 1e-3 });
                self.meet_for(k as usize, way, own / speed);
                self.in_meeting(k as usize)
            }
            Hold::Opening(start) => {
                let own = if start { at - edit.start } else { edit.end - at };
                let speed = edit.speed_at(if start { edit.start } else { edit.end - 1e-3 });
                let most = (edit.length() * 5.0) as u32;
                let tenths = ((own / speed * 10.0).round().max(0.0) as u32).min(SLOWEST).min(most);
                self.change(|e, _| if start { e.opens = tenths } else { e.closes = tenths });
                Some(if start { edit.start + own.max(0.0) / 2.0 } else { edit.end - own.max(FRAME) / 2.0 })
            }
            _ => None,
        }
    }

    /// The last picture before a cut, or the first one after it.
    fn beside_cut(&self, k: usize, before: bool) -> Option<f64> {
        let cut = *self.edit(&self.source()?).cuts.get(k)?;
        Some(if before { (cut.from - FRAME).max(0.0) } else { cut.to })
    }

    /// The middle of what is seen of both sides of a cut at once.
    fn in_meeting(&self, k: usize) -> Option<f64> {
        let edit = self.edit(&self.source()?);
        let (cut, over) = (edit.cuts.get(k)?, edit.overlaps().get(k)?.0);
        Some((cut.from - (over / 2.0).max(FRAME)).max(0.0))
    }
}

impl AppState {
    /// The pointer is at that second with what is pulled on the strip.
    pub(super) fn strip_motion(&mut self, hold: Hold, track: Rect, at: f64) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        if let Hold::Carry { from, to, grip, moved, .. } = hold {
            let Some(of) = p.source() else { return };
            let far = (at - from - grip).abs() / p.shown(&of).length() * track.w as f64 >= DRAG_PX;
            if moved || far {
                p.hold = Some((Hold::Carry { from, to, grip, at, moved: true }, track));
                p.landing = p.edit(&of).place_near(&p.spans(), at);
            }
        } else if let Some(at) = p.pull_strip(hold, track, at) {
            self.seek(at);
        }
        self.dirty_xlip();
    }

    /// What was carried is let go: it goes where that was shown.
    pub(super) fn land(&mut self) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let (Some(to), Some((path, own))) = (p.landing.take(), p.own()) else { return };
        let (mut there, spans) = (None, p.spans());
        p.change(|e, _| there = e.carry((&path, &own), &spans, to));
        match there {
            Some(now) => {
                p.pick_all(&now);
                self.go_to(now[0].0);
            }
            None => self.xlip_note(&format!("No more than {} parts fit in one", shots::MOST)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, drawn, edit_of, hit, pull, OF};
    use super::*;

    /// In three parts: up to 10, up to 20 and the rest.
    fn split() -> AppState {
        let mut app = app(1);
        app.xlip_act(Tab::Edit.act());
        panel(&mut app).change(|e, _| {
            e.split(10.0);
            e.split(20.0);
        });
        app
    }

    fn panel(app: &mut AppState) -> &mut Panel {
        app.xlip.panel.as_mut().unwrap()
    }

    /// What of the file each part shows, in the order they come.
    fn order(app: &AppState) -> Vec<f64> {
        let edit = app.xlip.panel.as_ref().map(|p| p.edit(&p.source().unwrap())).unwrap();
        edit.parts().iter().map(|p| edit.shot((p.0 + p.1) / 2.0).map_or(p.0, |s| s.0.from + p.0 - s.1).round()).collect()
    }

    /// Where the second is, on what `act` is on.
    fn x(app: &AppState, act: Act, t: f64) -> f64 {
        let track = hit(app, act).track;
        track.x as f64 + track.w as f64 * t / OF.length
    }

    #[test]
    fn a_part_goes_with_its_handle_to_where_it_is_let_go() {
        let mut app = split();
        assert_eq!(order(&app), [0.0, 10.0, 20.0]);
        let on = hit(&app, Act::Piece(2));
        app.xlip_press(on, x(&app, Act::Piece(2), 25.0), on.area.y as f64 + 2.0);
        assert!(panel(&mut app).marks((20.0, 30.0)));
        app.xlip_motion(x(&app, Act::Piece(2), 12.0), 0.0);
        assert_eq!(panel(&mut app).landing, Some(10.0));
        // Back over itself it would stay.
        app.xlip_motion(x(&app, Act::Piece(2), 24.0), 0.0);
        assert_eq!(panel(&mut app).landing, None);
        app.xlip_motion(x(&app, Act::Piece(2), 1.0), 0.0);
        assert_eq!((panel(&mut app).landing, order(&app)), (Some(0.0), vec![0.0, 10.0, 20.0]));
        assert!(app.xlip_release());
        assert_eq!(order(&app), [20.0, 0.0, 10.0]);
        // It is still the one that is picked, and looked at.
        let p = panel(&mut app);
        assert!(p.marks((0.0, 10.0)) && p.at == 0.0 && p.landing.is_none() && p.hold.is_none());
        app.xlip_key(Key::Undo);
        assert_eq!((order(&app), edit_of(&app).shots.len()), (vec![0.0, 10.0, 20.0], 0));
    }

    #[test]
    fn a_part_that_is_picked_goes_with_its_pictures_and_any_other_is_marked() {
        let mut app = split();
        pull(&mut app, Act::Strip, 12.0, 18.0);
        assert!(panel(&mut app).marks((12.0, 18.0)) && order(&app) == [0.0, 10.0, 20.0]);
        // A click picks the whole part, another keeps it, and then it goes along.
        pull(&mut app, Act::Strip, 15.0, 15.0);
        pull(&mut app, Act::Strip, 14.0, 14.0);
        assert!(panel(&mut app).marks((10.0, 20.0)) && panel(&mut app).at == 14.0);
        pull(&mut app, Act::Strip, 15.0, 29.0);
        assert_eq!(order(&app), [0.0, 20.0, 10.0]);
        // One that is all there is has nowhere to go.
        app.xlip_act(Act::Reset);
        assert!(!drawn(&app, 1600).iter().any(|h| h.target == Target::Clip(Act::Piece(0))));
    }

    #[test]
    fn what_is_cut_out_is_more_or_less_by_its_edges() {
        let mut app = split();
        panel(&mut app).change(|e, _| {
            e.cut(13.0, 16.0);
        });
        pull(&mut app, Act::CutEdge(1, true), 13.0, 12.0);
        pull(&mut app, Act::CutEdge(1, false), 16.0, 17.0);
        let cut = |app: &AppState| (edit_of(app).cuts[1].from.round(), edit_of(app).cuts[1].to.round());
        assert_eq!(cut(&app), (12.0, 17.0));
        assert!(panel(&mut app).pick == Pick::Cut(1) && (panel(&mut app).at - 17.0).abs() < 0.1, "what comes next is seen");
        // Not over the part beside it.
        pull(&mut app, Act::CutEdge(1, true), 12.0, 3.0);
        assert!(edit_of(&app).cuts[0].is_split() && edit_of(&app).cuts[1].from > 10.0);
    }

    #[test]
    fn the_line_between_two_parts_is_picked_or_pulled_open() {
        let mut app = split();
        pull(&mut app, Act::Seam(0), 10.0, 10.0);
        assert!(panel(&mut app).pick == Pick::Cut(0) && edit_of(&app).cuts[0].is_split());
        pull(&mut app, Act::Seam(0), 10.0, 12.0);
        assert_eq!((edit_of(&app).cuts[0].from, edit_of(&app).cuts[0].to.round()), (10.0, 12.0));
        app.xlip_key(Key::Undo);
        pull(&mut app, Act::Seam(0), 10.0, 7.0);
        assert_eq!((edit_of(&app).cuts[0].from.round(), edit_of(&app).cuts[0].to), (7.0, 10.0));
    }

    #[test]
    fn two_parts_are_seen_together_for_as_long_as_the_knob_is_pulled() {
        let mut app = split();
        let cut = |app: &AppState| (edit_of(app).cuts[0].way, edit_of(app).cuts[0].takes);
        // From nothing either way is longer.
        pull(&mut app, Act::Meet(0), 10.0, 8.0);
        assert_eq!(cut(&app), (Way::Fade, 20));
        pull(&mut app, Act::Meet(0), 10.0, 11.0);
        assert_eq!(cut(&app), (Way::Fade, 30));
        pull(&mut app, Act::Meet(0), 10.0, 9.5);
        assert_eq!(cut(&app), (Way::Fade, 25));
        // By where it begins or ends; and how they meet stays, through nothing too.
        panel(&mut app).change(|e, _| e.cuts[0].way = Way::Slide);
        pull(&mut app, Act::MeetEnd(0, true), 7.5, 9.0);
        assert_eq!(cut(&app), (Way::Slide, 10));
        let on = hit(&app, Act::MeetEnd(0, false));
        for (t, now) in [(12.0, (Way::Slide, 20)), (9.0, (Way::Cut, 5)), (11.5, (Way::Slide, 15))] {
            if t == 12.0 {
                app.xlip_press(on, x(&app, Act::Strip, 11.0), 0.0);
            }
            app.xlip_motion(x(&app, Act::Strip, t), 0.0);
            assert_eq!(cut(&app), now, "{t}");
        }
        app.xlip_release();
        // A click only picks it.
        app.xlip_key(Key::Escape);
        pull(&mut app, Act::Meet(0), 10.0, 10.0);
        assert_eq!((panel(&mut app).pick, cut(&app)), (Pick::Cut(0), (Way::Slide, 15)));
    }

    #[test]
    fn the_clip_comes_and_goes_as_slowly_as_its_corners_are_pulled() {
        let mut app = split();
        pull(&mut app, Act::Opening(true), 0.0, 2.0);
        pull(&mut app, Act::Opening(false), 30.0, 28.5);
        assert_eq!((edit_of(&app).opens, edit_of(&app).closes), (20, 15));
        pull(&mut app, Act::Opening(true), 2.0, 25.0);
        pull(&mut app, Act::Opening(false), 28.5, 30.0);
        assert_eq!((edit_of(&app).opens, edit_of(&app).closes), (SLOWEST, 0));
        // Twice as fast it is over sooner than where it is pulled to says.
        app.xlip_act(Act::Speed(5));
        pull(&mut app, Act::Opening(true), 10.0, 4.0);
        assert_eq!(edit_of(&app).opens, 20);
    }

    /// Every picture along the way once started a player.
    #[test]
    fn what_plays_waits_for_what_is_pulled_and_goes_on_then() {
        for act in [Act::Piece(1), Act::CutEdge(1, true), Act::Meet(0), Act::Seam(0), Act::Opening(true)] {
            let mut app = split();
            panel(&mut app).change(|e, _| {
                e.cut(22.0, 25.0);
            });
            let act = if act == Act::CutEdge(1, true) { Act::CutEdge(2, true) } else { act };
            app.xlip.worker = Worker::spawn();
            app.play();
            let first = panel(&mut app).turn;
            let on = hit(&app, act);
            let from = on.area.x as f64 + on.area.w as f64 / 2.0;
            app.xlip_press(on, from, 0.0);
            for px in 1..=200 {
                app.xlip_motion(from + px as f64, 0.0);
                app.step_xlip(0.001);
            }
            let p = panel(&mut app);
            assert!(!p.playing && p.turn - first <= 6, "{act:?}: {}", p.turn - first);
            app.xlip_release();
            assert!(panel(&mut app).playing, "{act:?}");
        }
    }
}
