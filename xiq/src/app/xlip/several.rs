//! Several parts of the clip that are picked at once: a click with Ctrl held
//! takes one more or leaves it out, one with Shift all up to there. What is
//! done is done to each of them.

use super::*;

/// Which of the parts, by their places among all that are kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Many([u64; 4]);

impl Many {
    /// More than that cannot be taken hold of either.
    const MOST: usize = 256;

    pub(super) fn of(places: impl IntoIterator<Item = usize>) -> Self {
        let mut all = Self::default();
        places.into_iter().for_each(|k| all.flip(k));
        all
    }

    fn has(&self, k: usize) -> bool {
        k < Self::MOST && self.0[k / 64] & 1 << (k % 64) != 0
    }

    fn flip(&mut self, k: usize) {
        if k < Self::MOST {
            self.0[k / 64] ^= 1 << (k % 64);
        }
    }
}

/// What was held as a part was clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum More {
    One,
    UpTo,
}

impl Panel {
    /// What is marked, or each of the parts that are picked, in order.
    pub(super) fn spans(&self) -> Vec<(f64, f64)> {
        match (self.pick, self.source()) {
            (Pick::Part(a, b), _) => vec![(a, b)],
            (Pick::Parts(many), Some(of)) => self.edit(&of).parts().into_iter().enumerate().filter(|(k, _)| many.has(*k)).map(|(_, part)| part).collect(),
            _ => Vec::new(),
        }
    }

    /// Whether it is that part which is picked, or one of them.
    pub(super) fn marks(&self, (a, b): (f64, f64)) -> bool {
        self.spans().iter().any(|m| (m.0 - a).abs() < 1e-6 && (m.1 - b).abs() < 1e-6)
    }

    /// Those parts are picked: as one if it is one.
    pub(super) fn pick_all(&mut self, these: &[(f64, f64)]) {
        let Some(of) = self.source() else { return };
        let middle = |p: &(f64, f64)| (p.0 + p.1) / 2.0;
        let is = |part: &(f64, f64)| these.iter().any(|p| (p.0..p.1).contains(&middle(part)));
        let parts = self.edit(&of).parts();
        let many = Many::of((0..parts.len()).filter(|k| is(&parts[*k])));
        self.pick = match these {
            [] => Pick::Nothing,
            [(a, b)] => Pick::Part(*a, *b),
            _ => Pick::Parts(many),
        };
    }

    /// The part that is at that second is picked as well, or left out again;
    /// or all are from the first that is to there.
    pub(super) fn pick_more(&mut self, at: f64, how: More) {
        let parts = self.parts();
        let Some(k) = parts.iter().position(|p| (p.0..p.1).contains(&at)) else { return };
        let mut many = Many::of((0..parts.len()).filter(|k| self.marks(parts[*k])));
        match (how, (0..parts.len()).find(|k| many.has(*k))) {
            (More::UpTo, Some(first)) => many = Many::of(first.min(k)..=first.max(k)),
            _ => many.flip(k),
        }
        let these: Vec<_> = (0..parts.len()).filter(|k| many.has(*k)).map(|k| parts[k]).collect();
        self.pick_all(&these);
    }

    /// What of the strip that is, if a click there takes one more part.
    fn part_at(&self, act: Act, track: Rect, x: f64) -> Option<f64> {
        match act {
            Act::Strip => Some(self.second(track, x)),
            Act::Piece(k) => self.parts().get(k as usize).map(|p| (p.0 + p.1) / 2.0),
            _ => None,
        }
    }

    /// Changes the cut that is picked, or each at an end of those parts; given
    /// the first of them as it is.
    pub(super) fn change_cuts(&mut self, change: impl Fn(&mut edit::Cut, edit::Cut)) {
        let (cut, spans) = (self.cut(), self.spans());
        self.change(|e, _| {
            let these = cut.map_or_else(|| e.meetings(&spans), |k| vec![k]);
            let Some(first) = these.first().and_then(|k| e.cuts.get(*k)).copied() else { return };
            for k in these {
                change(&mut e.cuts[k], first);
            }
        });
    }

    /// All of what is picked is cut out, or with `rest` all else; false if
    /// nothing would be left.
    fn cut_all(&mut self, rest: bool) -> bool {
        let Some(edit) = self.source().map(|of| self.edit(&of)) else { return false };
        let gone: Vec<_> = if rest { edit.parts().into_iter().filter(|p| !self.marks(*p)).collect() } else { self.spans() };
        let mut new = edit;
        let cut = gone.iter().all(|(a, b)| new.cut(*a, *b));
        if cut {
            self.pick = Pick::Nothing;
            self.change(|e, _| *e = new);
        }
        cut
    }
}

impl AppState {
    /// A press on the strip with a key held picks more; true if it was one.
    pub(super) fn more_pressed(&mut self, act: Act, track: Rect, x: f64) -> bool {
        let how = match (self.keyboard.ctrl(), self.keyboard.shift()) {
            (_, true) => More::UpTo,
            (true, _) => More::One,
            _ => return false,
        };
        let Some(p) = self.xlip.panel.as_mut().filter(|p| p.tab == Tab::Edit && !p.large) else { return false };
        let Some(at) = p.part_at(act, track, x) else { return false };
        p.pick_more(at, how);
        true
    }

    /// Those are cut out, or all but those.
    pub(super) fn cut_several(&mut self, rest: bool) {
        if !self.xlip.panel.as_mut().is_some_and(|p| p.cut_all(rest)) {
            self.xlip_note("Something of the video has to be left");
        }
    }

    /// Those go together before the part before them, or after the next.
    pub(super) fn move_several(&mut self, later: bool) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let Some(to) = p.source().and_then(|of| p.edit(&of).step(&p.spans(), later)) else {
            return self.xlip_note("There is nothing to change places with");
        };
        p.landing = Some(to);
        self.land();
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, drawn, edit_of, hit, texts, OF};
    use super::*;
    use crate::services::xlip::join::Way;

    /// In five parts of 6 seconds.
    fn five() -> AppState {
        let mut app = app(1);
        app.xlip_act(Tab::Edit.act());
        panel(&mut app).change(|e, _| [6.0, 12.0, 18.0, 24.0].into_iter().for_each(|at| assert!(e.split(at))));
        app
    }

    fn panel(app: &mut AppState) -> &mut Panel {
        app.xlip.panel.as_mut().unwrap()
    }

    /// A click on each of those parts, the first alone and the others with
    /// Ctrl held.
    fn pick(app: &mut AppState, these: &[usize]) {
        panel(app).pick = Pick::Nothing;
        for k in these {
            panel(app).pick_more(*k as f64 * 6.0 + 3.0, More::One);
        }
    }

    /// Which parts are picked, by where they start.
    fn picked(app: &mut AppState) -> Vec<f64> {
        panel(app).spans().iter().map(|p| p.0.round()).collect()
    }

    /// What of the file each part shows, in the order they come.
    fn order(app: &AppState) -> Vec<f64> {
        let edit = edit_of(app);
        edit.parts().iter().map(|p| edit.shot((p.0 + p.1) / 2.0).map_or(p.0, |s| s.0.from + p.0 - s.1).round()).collect()
    }

    fn x(app: &AppState, act: Act, t: f64) -> f64 {
        let track = hit(app, act).track;
        track.x as f64 + track.w as f64 * t / OF.length
    }

    #[test]
    fn a_click_takes_one_more_or_leaves_it_out_or_takes_all_up_to_there() {
        let mut app = five();
        pick(&mut app, &[1, 3]);
        assert_eq!(picked(&mut app), [6.0, 18.0]);
        // The last that is left is one part as any other, and then there is none.
        pick(&mut app, &[1, 3, 1]);
        assert_eq!(panel(&mut app).pick, Pick::Part(18.0, 24.0));
        pick(&mut app, &[1, 1]);
        assert_eq!(panel(&mut app).pick, Pick::Nothing);
        for (from, to, all) in [(1, 3, vec![6.0, 12.0, 18.0]), (3, 0, vec![0.0, 6.0, 12.0, 18.0]), (2, 2, vec![12.0])] {
            pick(&mut app, &[from]);
            panel(&mut app).pick_more(to as f64 * 6.0 + 3.0, More::UpTo);
            assert_eq!(picked(&mut app), all);
        }
        // From something that is no part of it, only what is clicked.
        for pick in [Pick::Part(7.0, 9.0), Pick::Cut(1), Pick::Nothing] {
            panel(&mut app).pick = pick;
            panel(&mut app).pick_more(13.0, More::UpTo);
            assert_eq!(picked(&mut app), [12.0], "{pick:?}");
        }
        app.xlip_key(Key::Escape);
        assert!(panel(&mut app).pick == Pick::Nothing && panel(&mut app).tab == Tab::Edit);
    }

    #[test]
    fn what_was_cut_out_is_no_part_to_be_picked() {
        let mut app = five();
        panel(&mut app).change(|e, _| {
            e.cut(6.0, 12.0);
        });
        pick(&mut app, &[0, 1]);
        assert_eq!(picked(&mut app), [0.0]);
    }

    #[test]
    fn all_that_are_picked_are_cut_out_at_once_and_come_back_at_once() {
        for how in [Key::Delete, Key::Text("x".into())] {
            let mut app = five();
            pick(&mut app, &[1, 3]);
            app.xlip_key(how);
            assert_eq!((order(&app), panel(&mut app).pick), (vec![0.0, 12.0, 24.0], Pick::Nothing));
            app.xlip_key(Key::Undo);
            assert_eq!(order(&app), [0.0, 6.0, 12.0, 18.0, 24.0]);
        }
        let mut app = five();
        pick(&mut app, &[1, 3]);
        app.xlip_act(Act::KeepOnly);
        assert_eq!(order(&app), [6.0, 18.0]);
        // Not all there is.
        let mut app = five();
        pick(&mut app, &[0, 1, 2, 3, 4]);
        app.xlip_key(Key::Delete);
        assert!(order(&app).len() == 5 && !panel(&mut app).note.is_empty() && picked(&mut app).len() == 5);
    }

    #[test]
    fn they_go_together_with_the_one_that_is_pulled() {
        let mut app = five();
        pick(&mut app, &[1, 3]);
        let on = hit(&app, Act::Piece(3));
        app.xlip_press(on, x(&app, Act::Piece(3), 21.0), on.area.y as f64 + 2.0);
        app.xlip_motion(x(&app, Act::Piece(3), 1.0), 0.0);
        assert!(panel(&mut app).landing == Some(0.0) && texts(&app, 1600).iter().any(|t| t == "2 parts"));
        app.xlip_release();
        assert_eq!((order(&app), picked(&mut app)), (vec![6.0, 18.0, 0.0, 12.0, 24.0], vec![0.0, 6.0]));
        app.xlip_key(Key::Undo);
        assert_eq!(order(&app), [0.0, 6.0, 12.0, 18.0, 24.0]);
    }

    #[test]
    fn a_click_on_one_of_them_leaves_only_that_and_on_another_picks_it() {
        for (act, at, left) in [(Act::Piece(3), 21.0, 18.0), (Act::Strip, 20.0, 18.0), (Act::Piece(4), 27.0, 24.0), (Act::Strip, 26.0, 24.0)] {
            let mut app = five();
            pick(&mut app, &[1, 3]);
            let on = hit(&app, act);
            app.xlip_press(on, x(&app, act, at), on.area.bottom() as f64 - 2.0);
            app.xlip_release();
            assert_eq!(panel(&mut app).pick, Pick::Part(left, left + 6.0), "{act:?}");
        }
    }

    #[test]
    fn they_change_places_with_what_is_beside_them() {
        let mut app = five();
        pick(&mut app, &[2, 3]);
        app.xlip_key(Key::Text(">".into()));
        assert_eq!((order(&app), picked(&mut app)), (vec![0.0, 6.0, 24.0, 12.0, 18.0], vec![18.0, 24.0]));
        app.xlip_key(Key::Text(">".into()));
        assert!(order(&app)[2] == 24.0 && !panel(&mut app).note.is_empty(), "there is nothing after them");
        app.xlip_key(Key::Text("<".into()));
        app.xlip_key(Key::Text("<".into()));
        assert_eq!(order(&app), [0.0, 12.0, 18.0, 6.0, 24.0]);
    }

    #[test]
    fn each_comes_and_goes_the_same_way() {
        let mut app = five();
        pick(&mut app, &[1, 2]);
        app.xlip_act(Act::Way(1));
        app.xlip_act(Act::Takes(true));
        let ways = |app: &AppState| edit_of(app).cuts.iter().map(|c| (c.way, c.takes)).collect::<Vec<_>>();
        assert_eq!(ways(&app), [(Way::Fade, 8), (Way::Fade, 8), (Way::Fade, 8), (Way::Cut, 5)]);
        // They are still picked, for the next thing; the knob is for one alone.
        assert_eq!(picked(&mut app), [6.0, 12.0]);
        panel(&mut app).pick = Pick::Cut(0);
        app.xlip_act(Act::Way(0));
        assert_eq!(ways(&app)[..2], [(Way::Cut, 8), (Way::Fade, 8)]);
    }

    #[test]
    fn each_is_as_fast_and_as_quiet() {
        let mut app = five();
        pick(&mut app, &[0, 3]);
        app.xlip_key(Key::Text("]".into()));
        let speeds: Vec<f64> = [3.0, 9.0, 21.0].map(|t| edit_of(&app).speed_at(t)).into();
        assert!(speeds[0] > 1.0 && speeds[2] == speeds[0] && speeds[1] == 1.0, "{speeds:?}");
        let mut app = super::super::tests::mixing(2).0;
        app.xlip_act(Tab::Edit.act());
        panel(&mut app).change(|e, _| [10.0, 20.0].into_iter().for_each(|at| assert!(e.split(at))));
        panel(&mut app).pick_all(&[(0.0, 10.0), (20.0, 30.0)]);
        let silent = |app: &AppState| [5.0, 15.0, 25.0].map(|t| mixer::hushed(&edit_of(app), t - 5.0, t + 5.0));
        app.xlip_act(Act::Hush);
        assert_eq!(silent(&app), [true, false, true]);
        app.xlip_act(Act::Hush);
        assert_eq!(silent(&app), [false; 3]);
    }

    #[test]
    fn they_are_let_go_of_once_there_are_other_parts() {
        // A split at 13, the start there, or one that is longer to come.
        for (act, left) in [(Act::Split, 0), (Act::StartHere, 0), (Act::Opens(true), 2)] {
            let mut app = five();
            pick(&mut app, &[1, 2]);
            panel(&mut app).at = 13.0;
            app.xlip_act(act);
            assert_eq!(picked(&mut app).len(), left, "{act:?}");
        }
    }

    #[test]
    fn one_part_alone_is_repeated() {
        let mut app = five();
        pick(&mut app, &[1, 2]);
        app.xlip_key(Key::Text("d".into()));
        assert!(order(&app).len() == 5 && !panel(&mut app).note.is_empty());
    }

    #[test]
    fn what_can_be_done_to_them_is_beside_the_player() {
        let mut app = five();
        pick(&mut app, &[1, 3]);
        let has = |app: &AppState, act: Act| drawn(app, 1600).iter().any(|h| h.target == Target::Clip(act));
        assert!([Act::CutOut, Act::KeepOnly, Act::Speed(0), Act::Way(1), Act::Takes(true), Act::Swap(true)].into_iter().all(|a| has(&app, a)));
        assert!(!has(&app, Act::Twice) && !has(&app, Act::Crop));
        assert!(texts(&app, 1600).iter().any(|t| t == "2 parts") && texts(&app, 1600).iter().any(|t| t == "12.0 s together"));
    }
}
