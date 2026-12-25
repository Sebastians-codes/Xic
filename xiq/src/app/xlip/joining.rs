//! Several clips in one: picked among the others to come after this one, and
//! parts that change places. What the timeline shows is of all of them.

use std::collections::HashSet;

use super::view::{title, Page};
use super::*;
use crate::services::xlip::shots::{Shot, MOST};
use crate::services::xlip::sound::{self, Sound};
use crate::ui::scene::HAlign;

/// The clips that are to be added, while they are picked.
#[derive(Debug, Default, PartialEq)]
pub struct Adding {
    /// In the order they are to come.
    picked: Vec<PathBuf>,
    /// The one the keys are at.
    pub at: usize,
}

impl Adding {
    /// Which it is, counted from one.
    pub fn number(&self, path: &Path) -> Option<usize> {
        self.picked.iter().position(|p| p == path).map(|k| k + 1)
    }
}

/// What the timeline's sound looks like.
#[derive(Default)]
pub struct Heard {
    /// The clip that is about, and what it is put together of.
    clip: PathBuf,
    shots: Vec<Shot>,
    songs: Vec<PathBuf>,
    asked: HashSet<PathBuf>,
    of: HashMap<PathBuf, Sound>,
    /// How much louder each of the shots is.
    louder: Vec<f64>,
    /// Of all of them together.
    joined: Option<Waves>,
}

impl Heard {
    pub fn of_song(&self, path: &Path) -> Option<&Sound> {
        self.of.get(path)
    }

    pub fn put(&mut self, path: PathBuf, sound: Sound) {
        self.of.insert(path, sound);
        self.joined = None;
    }

    #[cfg(test)]
    pub fn waits(&self) -> bool {
        self.asked.len() > self.of.len()
    }

    pub fn renamed(&mut self, from: &Path, to: &Path) {
        if self.clip == from {
            self.clip = to.into();
        }
        for shot in self.shots.iter_mut().filter(|s| s.path == from) {
            shot.path = to.into();
        }
        if let Some(sound) = self.of.remove(from) {
            self.of.insert(to.into(), sound);
        }
        if self.asked.remove(from) {
            self.asked.insert(to.into());
        }
    }
}

impl Panel {
    /// The clip itself, whatever is joined to it.
    pub(super) fn own(&self) -> Option<(PathBuf, Source)> {
        self.by_itself(self.path()?).map(|(path, of)| (path.into(), of.clone()))
    }

    fn shots(&self) -> &[Shot] {
        self.path().and_then(|p| self.works.edits.get(p)).map_or(&[], |e| &e.shots)
    }

    pub(super) fn waves(&self) -> Option<Waves> {
        if self.shots().is_empty() { self.heard.of.get(&self.own()?.0).map(|s| s.waves.clone()) } else { self.heard.joined.clone() }
    }

    /// What of which file is on a strip `w` wide that shows `span`.
    pub(super) fn seen_of(&self, span: Span, w: u32) -> Vec<reel::Seen> {
        let Some((path, own)) = self.own() else { return Vec::new() };
        let shots = self.shots();
        if shots.is_empty() {
            return vec![reel::Seen { path, length: own.length, span, x: 0, w }];
        }
        let x = |t: f64| (span.along(t) * w as f64).round().clamp(0.0, w as f64) as u32;
        let mut start = 0.0;
        let mut seen = Vec::new();
        for shot in shots {
            let (from, to) = (span.0.max(start), span.1.min(start + shot.lasts()));
            if to > from && x(to) > x(from) {
                let there = |t: f64| t - start + shot.from;
                seen.push(reel::Seen { path: shot.path.clone(), length: shot.of.length, span: Span(there(from), there(to)), x: x(from), w: x(to) - x(from) });
            }
            start += shot.lasts();
        }
        seen
    }

    /// What the timeline shows is of the clip as it is put together now. True
    /// if its files are now known to have to be louder, or less so.
    pub(super) fn renew(&mut self, worker: Option<&Worker>) -> bool {
        let Some((path, own)) = self.own() else { return false };
        let new = self.path().cloned().is_some_and(|p| self.works.learn(&p, |s| Some(self.heard.of.get(&s.path)?.loud.clone())));
        let shots = self.shots().to_vec();
        let songs: Vec<(PathBuf, f64)> = self.path().and_then(|p| self.works.edits.get(p)).into_iter().flat_map(|e| &e.songs).map(|s| (s.path.clone(), s.length)).collect();
        let names: Vec<PathBuf> = songs.iter().map(|s| s.0.clone()).collect();
        if self.heard.clip != path || self.heard.shots != shots || self.heard.songs != names {
            let needed = |p: &PathBuf| *p == path || shots.iter().any(|s| s.path == *p) || names.contains(p);
            self.reels.keep(needed);
            self.heard.of.retain(|p, _| needed(p));
            self.heard.asked.retain(needed);
            (self.heard.clip, self.heard.shots, self.heard.joined) = (path.clone(), shots.clone(), None);
            self.heard.songs = names;
        }
        let all = std::iter::once((path, own.clone(), false)).chain(shots.iter().map(|s| (s.path.clone(), (*s.of).clone(), false)));
        // (Of a song only how long it is matters.)
        let song = |(path, length)| (path, Source { length, tracks: vec!["Music".into()], ..own.clone() }, true);
        let all = all.chain(songs.into_iter().map(song));
        for (path, of, song) in all.filter(|a| !a.1.tracks.is_empty()) {
            if let Some(w) = worker.filter(|_| self.heard.asked.insert(path.clone())) {
                w.hear(path, of, song);
            }
        }
        let edit = self.path().and_then(|p| self.works.edits.get(p)).filter(|_| !shots.is_empty());
        let louder: Vec<f64> = edit.into_iter().flat_map(|e| shots.iter().map(|s| e.evened(s))).collect();
        if (self.heard.joined.is_none() || self.heard.louder != louder) && !shots.is_empty() {
            let tracks = self.source().map_or(0, |of| of.tracks.len());
            let waves = |p: &Path| self.heard.of.get(p).map(|s| s.waves.clone());
            self.heard.joined = Some(Arc::new(sound::joined(&shots, tracks, waves, |s| edit.map_or(1.0, |e| e.evened(s)))));
            self.heard.louder = louder;
        }
        new
    }

    /// Goes on with a project of the open clip, which is to have the clips
    /// `others`, too; or with the one that is open.
    pub(super) fn begin_project(&mut self, others: &[PathBuf]) {
        let (Some(clip), Some((_, own))) = (self.path().cloned(), self.own()) else { return };
        if self.works.base(&clip).is_some() {
            return;
        }
        let name = title(&clip).0;
        let one = others.iter().all(|o| title(o).0 == name);
        let path = self.works.begin(&clip, &own, &if one { format!("{name} mix") } else { "Mix".into() });
        self.lay_out(Some(path));
    }

    /// The clip at `i` is to be added, or not after all.
    pub(super) fn pick_added(&mut self, i: usize) {
        let Some(path) = self.clips.get(i).map(|c| c.path.clone()) else { return };
        if self.works.base(&path).is_some() {
            self.note = "A project cannot be part of another".into();
            return;
        }
        let room = MOST - self.shots().len().max(1);
        let seen = self.found.get(&path).and_then(|f| Some(f.as_ref()?.0.is_sound()));
        let (known, sound) = (seen.is_some(), self.is_sound());
        let Some(adding) = self.adding.as_mut() else { return };
        adding.at = i;
        self.note.clear();
        match adding.number(&path) {
            Some(k) => drop(adding.picked.remove(k - 1)),
            None if !known => self.note = "That one cannot be read".into(),
            None if seen != Some(sound) => {
                self.note = if sound { "This is sound alone, and goes on with sound" } else { "To hear that in it, add it as music" }.into();
            }
            None if adding.picked.len() >= room => self.note = format!("No more than {MOST} parts fit in one"),
            None => adding.picked.push(path),
        }
    }
}

impl AppState {
    pub(super) fn join_act(&mut self, act: Act) {
        match act {
            Act::AddClips => {
                self.show_tab(Tab::Clips);
                if let Some(p) = self.xlip.panel.as_mut() {
                    p.adding = Some(Adding { at: p.sel, ..Default::default() });
                }
            }
            Act::AddNone => self.show_tab(Tab::Edit),
            Act::Added => self.add_picked(),
            Act::Swap(_) | Act::Twice => self.put_part(act),
            Act::Even => {
                if let Some(p) = self.xlip.panel.as_mut() {
                    p.change(|e, _| e.even = !e.even);
                }
                self.replay();
            }
            _ => {}
        }
    }

    /// Those picked come after the clip, in one deed. That makes a project of
    /// it, and leaves the clip as it is.
    fn add_picked(&mut self) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let (Some(adding), Some((path, own)), Some(was)) = (p.adding.take(), p.own(), p.source()) else { return };
        let known = |path: &PathBuf| Some((path.clone(), p.found.get(path)?.as_ref()?.0.clone()));
        let new: Vec<_> = adding.picked.iter().filter_map(known).collect();
        let theirs: Vec<Option<Edit>> = new.iter().map(|(path, _)| p.works.edits.get(path).cloned()).collect();
        if !new.is_empty() {
            p.begin_project(&adding.picked);
        }
        p.change(|e, _| {
            for ((new, of), theirs) in new.iter().zip(&theirs) {
                e.append_edited((&path, &own), new, of, theirs.as_ref());
            }
        });
        self.show_tab(Tab::Edit);
        if !new.is_empty() {
            self.go_to(was.length);
        }
    }

    /// The part that is picked goes before the one it follows, or after the
    /// next, or comes once more.
    fn put_part(&mut self, act: Act) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        match act {
            Act::Swap(later) if matches!(p.pick, Pick::Parts(_)) => return self.move_several(later),
            _ if matches!(p.pick, Pick::Parts(_)) => return self.xlip_note("Pick one part alone to repeat it"),
            _ => {}
        }
        let (Some((path, own)), Some(of), Some(mark)) = (p.own(), p.source(), p.mark()) else {
            return self.xlip_note("Click a part first, or drag over one");
        };
        let edit = p.edit(&of);
        let mark = (mark.0.max(edit.start), mark.1.min(edit.end));
        let mut there = None;
        p.change(|e, _| {
            there = match act {
                Act::Swap(later) => e.swap((&path, &own), mark, later),
                _ => e.twice((&path, &own), mark),
            }
        });
        let first = matches!(act, Act::Swap(later) if edit.beside(mark, later).is_none());
        match there {
            Some((a, b)) => {
                p.pick = Pick::Part(a, b);
                self.go_to(a);
            }
            None if first => self.xlip_note("There is nothing to change places with"),
            None => self.xlip_note(&format!("No more than {MOST} parts fit in one")),
        }
    }

    /// The keys while clips are picked to be added; true if they are.
    pub(super) fn adding_key(&mut self, key: &Key) -> bool {
        let Some(p) = self.xlip.panel.as_mut() else { return false };
        let Some(at) = p.adding.as_ref().map(|a| a.at) else { return false };
        let last = p.clips.len().saturating_sub(1);
        let to = match key {
            Key::Left => at.saturating_sub(1),
            Key::Right => (at + 1).min(last),
            Key::Up | Key::Down => p.rows().beside(at, *key == Key::Down),
            Key::Home => 0,
            Key::End => last,
            _ => at,
        };
        if let Some(adding) = p.adding.as_mut() {
            adding.at = to;
        }
        match key {
            Key::Escape => self.xlip_act(Act::AddNone),
            Key::Text(t) if t == " " => p.pick_added(at),
            Key::Enter => {
                // The one it is at, if there is no other.
                if p.adding.as_ref().is_some_and(|a| a.picked.is_empty()) {
                    p.pick_added(at);
                }
                self.xlip_act(Act::Added);
            }
            _ => p.show_selected(false),
        }
        true
    }
}

/// What is being added, beside the clips it is picked from.
pub fn column(page: &mut Page, p: &Panel, adding: &Adding, r: Rect) {
    let main = Rect::new(r.x, r.bottom() - 44, r.w, 44);
    page.text(Rect::new(r.x, r.y, r.w, 24), "Add clips", N::fg(), 18.0, HAlign::Left);
    let after = p.path().map_or(String::new(), |path| title(path).0);
    let how = if p.note.is_empty() { format!("Click those that are to come after {after}, in order") } else { p.note.clone() };
    page.text(Rect::new(r.x, r.y + 26, r.w, 18), &how, N::dim(), 12.0, HAlign::Left);
    let mut y = r.y + 58;
    for (k, path) in adding.picked.iter().enumerate() {
        let line = Rect::new(r.x, y, r.w, 26);
        if line.bottom() + 26 > main.y && k + 1 < adding.picked.len() {
            page.text(line, &format!("and {} more", adding.picked.len() - k), N::dim(), 13.0, HAlign::Left);
            break;
        }
        number(page, (line.x, line.y + 3), k + 1);
        let (name, when) = title(path);
        page.text(Rect::new(line.x + 30, y, r.w - 130, 26), &name, N::fg(), 13.0, HAlign::Left);
        page.text(Rect::new(line.right() - 96, y, 96, 26), &when.unwrap_or_default(), N::dim(), 12.0, HAlign::Right);
        y += 28;
    }
    page.button(Rect::new(main.x, main.y, 96, main.h), "Cancel", Act::AddNone, false);
    let add = Rect::new(main.x + 104, main.y, main.w - 104, main.h);
    match adding.picked.len() {
        0 => page.text(add, "None picked yet", N::dot(), 13.0, HAlign::Center),
        n => page.button(add, &if n == 1 { "Add it".to_string() } else { format!("Add {n} clips") }, Act::Added, true),
    }
}

/// Which of those that are picked it is.
pub fn number(page: &mut Page, (x, y): (u32, u32), k: usize) {
    let at = Rect::new(x, y, 20, 20);
    page.panel(at, N::accent(), 10.0);
    page.text(at, &k.to_string(), N::on_accent(), 12.0, HAlign::Center);
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, hit, OF};
    use super::*;

    fn now(app: &AppState) -> (&Panel, Edit, Source) {
        let p = app.xlip.panel.as_ref().unwrap();
        let of = p.source().unwrap();
        (p, p.edit(&of), of)
    }

    fn click(app: &mut AppState, act: Act) {
        let on = hit(app, act);
        app.xlip_press(on, on.area.x as f64 + 3.0, on.area.y as f64 + 3.0);
        app.xlip_release();
    }

    fn clip(k: usize) -> PathBuf {
        format!("/c/Overwatch 2026-12-24 09-05-0{k}.mp4").into()
    }

    /// Clip 0 of four, with those two after it.
    fn joined(two: [u16; 2]) -> AppState {
        let mut app = app(4);
        app.xlip_act(Tab::Edit.act());
        click(&mut app, Act::AddClips);
        for k in two {
            click(&mut app, Act::Card(k));
        }
        click(&mut app, Act::Added);
        app
    }

    #[test]
    fn clips_are_picked_in_order_and_come_after_the_open_one_in_one_go() {
        let mut app = joined([3, 1]);
        let (p, edit, of) = now(&app);
        assert_eq!((p.tab, p.at, of.length), (Tab::Edit, 30.0, 90.0));
        let names: Vec<_> = edit.shots.iter().map(|s| s.path.clone()).collect();
        assert_eq!(names, [0, 3, 1].map(clip));
        app.xlip_key(Key::Undo);
        let (p, edit, of) = now(&app);
        // Nothing beyond its end is looked at.
        assert!(edit.shots.is_empty() && of == OF && p.at <= 30.0);
        app.xlip_key(Key::Redo);
        assert_eq!(now(&app).2.length, 90.0);
    }

    #[test]
    fn one_is_picked_no_more_with_another_click_and_nothing_is_added_with_escape() {
        let mut app = app(4);
        app.xlip_act(Tab::Edit.act());
        app.xlip_key(Key::Text("j".into()));
        for k in [1, 2, 1] {
            click(&mut app, Act::Card(k));
        }
        assert_eq!(app.xlip.panel.as_ref().unwrap().adding.as_ref().unwrap().picked.len(), 1);
        app.xlip_key(Key::Escape);
        let (p, edit, _) = now(&app);
        assert!(p.adding.is_none() && edit.shots.is_empty() && p.tab == Tab::Edit && p.sel == 0);
        // With the keys alone: the next one, and that after it.
        for key in [Key::Text("j".into()), Key::Right, Key::Text(" ".into()), Key::Right, Key::Text(" ".into()), Key::Enter] {
            app.xlip_key(key);
        }
        assert_eq!(now(&app).1.shots.len(), 3);
    }

    #[test]
    fn a_part_is_clicked_and_goes_before_the_other_and_comes_twice() {
        let mut app = joined([1, 2]);
        let on = hit(&app, Act::Strip);
        app.xlip_press(on, on.track.x as f64 + on.track.w as f64 * 0.5, on.area.y as f64 + 40.0);
        app.xlip_release();
        assert_eq!(app.xlip.panel.as_ref().unwrap().mark(), Some((30.0, 60.0)));
        app.xlip_act(Act::Swap(false));
        let (p, edit, _) = now(&app);
        assert_eq!((p.mark(), p.at, &edit.shots[0].path), (Some((0.0, 30.0)), 0.0, &clip(1)));
        app.xlip_key(Key::Text("<".into()));
        assert!(app.xlip.panel.as_ref().unwrap().note.contains("nothing to change places"));
        app.xlip_key(Key::Text("d".into()));
        let (p, edit, of) = now(&app);
        assert_eq!((p.mark(), edit.shots.len(), of.length), (Some((30.0, 60.0)), 4, 120.0));
    }

    #[test]
    fn started_over_it_is_the_clip_alone() {
        let mut app = joined([1, 2]);
        app.xlip_act(Act::Reset);
        let (p, edit, of) = now(&app);
        assert!(edit == Edit::none(&OF) && of == OF && p.works.edits.is_empty() && p.at <= 30.0);
    }

    #[test]
    fn the_strip_s_pictures_and_sound_are_those_of_what_is_joined() {
        let mut app = app(2);
        let p = app.xlip.panel.as_mut().unwrap();
        for f in p.found.values_mut().flatten() {
            f.0.tracks = vec!["Overwatch".into()];
        }
        let (path, own) = p.own().unwrap();
        let other = p.clips[1].path.clone();
        p.renew(None);
        p.change(|e, _| {
            e.append((&path, &own), &other, &own);
        });
        let sound = |high: f32, loud: f32| Sound { waves: Arc::new(vec![vec![high; 6000]]), loud: [loud].into(), beats: [].into() };
        p.heard.put(path.clone(), sound(0.25, -16.0));
        p.heard.put(other, sound(0.75, -16.0));
        assert!(p.renew(None), "how loud they are is new");
        // Of the end of one and the beginning of the other, as wide as each is.
        let seen: Vec<_> = p.seen_of(Span(20.0, 40.0), 1000).into_iter().map(|s| (s.path, s.span, s.x, s.w)).collect();
        assert_eq!(seen, [(path, Span(20.0, 30.0), 0, 500), (p.clips[1].path.clone(), Span(0.0, 10.0), 500, 500)]);
        let waves = p.waves().unwrap();
        let (n, all) = (waves[0].len(), &waves[0]);
        assert!(n >= 6000 && all[n / 4] == 0.25 && all[n * 3 / 4] == 0.75, "{n}");
        assert!(!p.renew(None), "it is known now");
        // One that is made louder is drawn as high as that is, until it is not.
        let path = p.path().unwrap().clone();
        p.works.edits.get_mut(&path).unwrap().shots[0].loud = Some([-26.0].into());
        for high in [0.25 * 10f32.powf(0.5 * 0.3), 0.25] {
            let p = app.xlip.panel.as_mut().unwrap();
            p.renew(None);
            assert!((p.waves().unwrap()[0][n / 4] - high).abs() < 1e-3, "{high}");
            app.xlip_act(Act::Even);
        }
    }
}
