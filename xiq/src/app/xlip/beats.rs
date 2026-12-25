//! The beats of the songs under the clip: where they are on the timeline, and
//! that what is pulled there, and a cut made while it plays, keeps to them.

use super::view::{Page, Shape};
use super::*;
use crate::services::xlip::song::Song;

/// No beats are shown, nor kept to, where they are nearer to each other than
/// this, in pixels.
const APART: f64 = 5.0;
/// Whoever presses a key to the music means the beat next to it, if that is
/// this near, in seconds.
const NEAR: f64 = 0.3;

impl Panel {
    /// What is known of the beats of `song`; `None`: nothing yet.
    pub(super) fn found_in(&self, song: &Song) -> Option<&[f32]> {
        self.heard.of_song(&song.path).map(|s| &s.beats[..])
    }

    /// Where in the clip they are heard, all songs together, if it is as in
    /// `edit`.
    fn beats(&self, edit: &Edit) -> Vec<f64> {
        let course = edit.course();
        let mut all: Vec<f64> = edit.songs.iter().enumerate().filter_map(|(k, s)| Some(edit.beats(&course, k, self.found_in(s)?))).flatten().collect();
        all.sort_by(f64::total_cmp);
        all
    }

    /// The one near `at` that what is held keeps to on `track`, where nothing
    /// else is.
    pub(super) fn beat_near(&self, edit: &Edit, of: &Source, at: f64, track: Rect) -> Option<f64> {
        let one = self.shown(of).length() / track.w.max(1) as f64;
        let without = |k: u8| {
            let mut edit = edit.clone();
            edit.cuts.remove(k as usize);
            edit
        };
        // The music goes on at its own pace, so that what comes before a cut
        // says when that is heard. What comes after it, and where the clip
        // starts, moves the music along.
        let beats = match self.hold.map(|h| h.0) {
            Some(Hold::Start | Hold::CutEdge(_, false) | Hold::Block { sort: Sort::Songs, .. } | Hold::BlockEnd(Sort::Songs, ..)) => return None,
            Some(Hold::Seam { seam, .. }) if at > seam => return None,
            Some(Hold::CutEdge(k, true) | Hold::Seam { k, .. }) if (k as usize) < edit.cuts.len() => self.beats(&without(k)),
            _ => self.beats(edit),
        };
        let apart = spacing(&beats).filter(|a| a / one >= APART)?;
        nearest(&beats, at).filter(|b| (b - at).abs() <= (SNAP_PX * one).min(apart / 4.0))
    }

    /// Where a cut goes that is made at `at` as it plays.
    pub(super) fn on_beat(&self, edit: &Edit, at: f64) -> f64 {
        let beats = if self.playing { self.beats(edit) } else { Vec::new() };
        let near = NEAR.min(spacing(&beats).unwrap_or(0.0) / 2.0);
        nearest(&beats, at).filter(|b| (b - at).abs() <= near).unwrap_or(at)
    }
}

impl AppState {
    /// Goes to the next beat, or the one before; true if there is any.
    pub(super) fn go_to_beat(&mut self, next: bool) -> bool {
        let Some((p, of)) = self.xlip.panel.as_ref().and_then(|p| Some((p, p.source()?))) else { return false };
        let (at, beats) = (p.place(), p.beats(&p.edit(&of)));
        let there = match next {
            true => beats.iter().find(|b| **b > at + FRAME / 2.0),
            false => beats.iter().rev().find(|b| **b < at - FRAME / 2.0),
        };
        if let Some(at) = there {
            self.go_to(*at);
        }
        !beats.is_empty()
    }
}

/// How far apart they usually are.
fn spacing(beats: &[f64]) -> Option<f64> {
    let mut gaps: Vec<f64> = beats.windows(2).map(|w| w[1] - w[0]).collect();
    gaps.sort_by(f64::total_cmp);
    gaps.get(gaps.len() / 2).copied().filter(|g| *g > 0.0)
}

fn nearest(beats: &[f64], at: f64) -> Option<f64> {
    beats.iter().copied().min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()))
}

/// Those of the song `k`, on its block `at`.
pub fn draw(page: &mut Page, p: &Panel, of: &Source, shape: &Shape, k: usize, at: Rect, ink: N::Rgba) {
    let edit = p.edit(of);
    let Some(found) = edit.songs.get(k).and_then(|s| p.found_in(s)) else { return };
    let beats = edit.beats(&edit.course(), k, found);
    let span = shape.span(of);
    let one = span.length() / shape.strip.w.max(1) as f64;
    if spacing(&beats).is_none_or(|a| a / one < APART) {
        return;
    }
    for beat in beats.into_iter().filter(|b| span.holds(*b)) {
        let x = shape.part(of, beat, beat).x;
        if (at.x + 1..at.right().saturating_sub(1)).contains(&x) {
            page.panel(Rect::new(x, at.y + 3, 1, at.h.saturating_sub(6)), [ink[0], ink[1], ink[2], 150], 0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, edit_of, hit, pull, OF};
    use super::*;
    use crate::services::xlip::sound::Sound;

    /// A song from 5 on that has a beat every half second from its beginning,
    /// under a clip of 30 seconds.
    fn with_music() -> AppState {
        let mut app = app(1);
        app.xlip_act(Tab::Edit.act());
        let p = panel(&mut app);
        let beats: Vec<f32> = (0..200).map(|k| k as f32 / 2.0).collect();
        p.heard.put("/a.mp3".into(), Sound { waves: Arc::new(vec![vec![0.5; 100]]), loud: [-9.0].into(), beats: beats.into() });
        p.change(|e, of| {
            e.add_song(Path::new("/a.mp3"), 100.0, 5.0, of);
        });
        app
    }

    fn panel(app: &mut AppState) -> &mut Panel {
        app.xlip.panel.as_mut().unwrap()
    }

    fn beats(app: &mut AppState) -> Vec<f64> {
        let edit = edit_of(app);
        panel(app).beats(&edit)
    }

    #[test]
    fn beats_are_where_the_song_is_heard_whatever_is_cut_before() {
        let mut app = with_music();
        let all = beats(&mut app);
        assert_eq!((all.len(), all[0], all[49]), (50, 5.0, 29.5));
        // It goes on over what is cut out, and what plays twice as fast.
        panel(&mut app).change(|e, _| {
            e.cut(10.25, 12.0);
            e.pace(20.0, 30.0, 2.0);
        });
        let all = beats(&mut app);
        assert_eq!(all[10..13], [10.0, 12.25, 12.75]);
        assert!(all.windows(2).filter(|w| w[0] > 20.0).all(|w| (w[1] - w[0] - 1.0).abs() < 1e-9), "{all:?}");
        // From some way into it on.
        panel(&mut app).change(|e, _| e.songs[0].skip = 0.2);
        assert!((beats(&mut app)[0] - 5.3).abs() < 1e-6);
    }

    #[test]
    fn there_are_as_many_as_are_asked_for() {
        let mut app = with_music();
        panel(&mut app).pick = Pick::Block(Sort::Songs, 0);
        for (k, first) in [(0, vec![]), (1, vec![5.0, 6.0, 7.0]), (2, vec![5.0, 5.5, 6.0]), (3, vec![5.0, 5.25, 5.5])] {
            let choice = hit(&app, Act::SongBeats(k)).target;
            assert_eq!(choice, Target::Clip(Act::SongBeats(k)));
            app.xlip_act(Act::SongBeats(k));
            assert_eq!(beats(&mut app).into_iter().take(3).collect::<Vec<_>>(), first, "{k}");
        }
    }

    #[test]
    fn what_is_pulled_near_a_beat_is_on_it() {
        let mut app = with_music();
        pull(&mut app, Act::Ruler, 2.0, 8.08);
        assert_eq!(panel(&mut app).at, 8.0);
        // Between two it is where it was put.
        pull(&mut app, Act::Ruler, 2.0, 8.25);
        assert!((panel(&mut app).at - 8.25).abs() < 0.03);
        panel(&mut app).change(|e, _| {
            e.cut(11.2, 12.3);
        });
        pull(&mut app, Act::CutEdge(0, true), 11.2, 10.58);
        assert_eq!(edit_of(&app).cuts[0].from, 10.5);
        // Its end is not where the music changes.
        pull(&mut app, Act::CutEdge(0, false), 12.3, 13.05);
        assert!((edit_of(&app).cuts[0].to - 13.05).abs() < 0.03 && edit_of(&app).cuts[0].to != 13.0);
        // And of a song that is pulled along itself nothing is.
        panel(&mut app).change(|e, _| e.songs[0].to = 25.0);
        pull(&mut app, Act::Block(Sort::Songs, 0), 20.0, 23.08);
        let from = edit_of(&app).songs[0].from;
        assert!((from - 8.08).abs() < 0.03 && from != 8.0, "{from}");
    }

    #[test]
    fn beats_too_close_to_tell_apart_are_not_kept_to() {
        let mut app = with_music();
        let (edit, narrow) = (edit_of(&app), Rect::new(0, 0, 290, 20));
        let p = panel(&mut app);
        assert_eq!(p.beat_near(&edit, &OF, 8.01, narrow), None);
        assert_eq!(p.beat_near(&edit, &OF, 8.01, Rect { w: 310, ..narrow }), Some(8.0));
        assert_eq!(p.beat_near(&edit, &OF, 8.2, Rect { w: 3000, ..narrow }), None);
    }

    #[test]
    fn a_part_split_as_it_plays_is_split_on_the_beat() {
        let mut app = with_music();
        for (playing, at, split) in [(true, 8.1, 8.0), (true, 9.7, 9.5), (false, 11.1, 11.1), (true, 4.0, 4.0)] {
            let p = panel(&mut app);
            (p.playing, p.at) = (playing, at);
            p.head.put(at);
            app.split_here();
            assert!(edit_of(&app).cuts.iter().any(|c| c.from == split), "{at}: {:?}", edit_of(&app).cuts);
        }
    }

    #[test]
    fn the_keys_go_from_beat_to_beat() {
        let mut app = with_music();
        panel(&mut app).at = 7.1;
        for (next, at) in [(true, 7.5), (true, 8.0), (false, 7.5)] {
            assert!(app.go_to_beat(next));
            assert_eq!(panel(&mut app).place(), at);
        }
        app.xlip_act(Act::Reset);
        assert!(!app.go_to_beat(true));
    }
}
