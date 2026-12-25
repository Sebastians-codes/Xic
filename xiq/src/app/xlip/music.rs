//! Music under the clip: the user's songs to choose one from, beside the
//! player, each to be listened to first, and what one sounds like on its lane.

use super::view::{Page, Shape};
use super::*;
use crate::services::xlip::song::{File, BEATS, FADES, MOST};
use crate::ui::render::film::Bars;
use crate::ui::render::path::Icon;
use crate::ui::scene::{HAlign, Item};

const ROW: u32 = 30;

/// The songs, while one is chosen.
#[derive(Debug, Default)]
pub struct Choosing {
    /// Where in the clip it is to begin.
    place: f64,
    /// `None` until they are found.
    all: Option<Vec<File>>,
    typed: String,
    at: usize,
    /// It is being looked at, to be put there.
    asked: Option<PathBuf>,
    /// The one that is listened to, and whose turn at the player that is.
    heard: Option<(PathBuf, u64)>,
}

impl Choosing {
    /// Those with every word that is typed in their name or folder's.
    fn shown(&self) -> Vec<&File> {
        let words: Vec<String> = self.typed.to_lowercase().split_whitespace().map(String::from).collect();
        let fits = |f: &&File| {
            let name = format!("{} {}", f.name, f.folder).to_lowercase();
            words.iter().all(|w| name.contains(w))
        };
        self.all.iter().flatten().filter(fits).collect()
    }

    pub(super) fn go(&mut self, by: isize) {
        let last = self.shown().len().saturating_sub(1);
        self.at = self.at.saturating_add_signed(by).min(last);
    }

    fn write(&mut self, change: impl FnOnce(&mut String)) {
        change(&mut self.typed);
        self.at = 0;
    }
}

impl Panel {
    fn change_song(&mut self, change: impl FnOnce(&mut Edit, usize)) {
        if let Some(k) = self.block(Sort::Songs) {
            self.change(|e, _| {
                if k < e.songs.len() {
                    change(e, k);
                }
            });
        }
    }

    /// Whether a song is listened to before it is chosen.
    pub(super) fn listens(&self) -> bool {
        self.choosing.as_ref().is_some_and(|c| c.heard.as_ref().is_some_and(|h| h.1 == self.turn))
    }

    /// The user's songs were looked for.
    pub(super) fn songs_found(&mut self, all: Vec<File>) {
        if let Some(choosing) = &mut self.choosing {
            choosing.all = Some(all);
        }
    }

    /// The song at `path` is that long, if it is one: it is put where it was
    /// wanted, and picked.
    pub(super) fn song_known(&mut self, path: &Path, length: Option<f64>) {
        let Some(place) = self.choosing.as_ref().filter(|c| c.asked.as_deref() == Some(path)).map(|c| c.place) else { return };
        let mut put = None;
        if let Some(length) = length {
            self.change(|e, of| put = e.add_song(path, length, place, of));
        }
        match put {
            Some(k) => (self.pick, self.choosing) = (Pick::Block(Sort::Songs, k), None),
            None => {
                self.note = if length.is_none() { "That file cannot be played" } else { "There is no room for another song" }.into();
                self.choosing.iter_mut().for_each(|c| c.asked = None);
            }
        }
    }
}

impl AppState {
    /// One is to be chosen, to begin at `place` in the clip.
    pub(super) fn choose_song(&mut self, place: f64) {
        self.show_tab(Tab::Edit);
        self.pause();
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let Some(of) = p.source() else { return };
        if p.edit(&of).songs.len() >= MOST {
            return self.xlip_note(&format!("No more than {MOST} songs fit under one clip"));
        }
        p.pick = Pick::Nothing;
        p.note.clear();
        p.choosing = Some(Choosing { place, ..Default::default() });
        if let Some(w) = &self.xlip.worker {
            w.songs();
        }
    }

    pub(super) fn song_act(&mut self, act: Act) {
        if matches!(act, Act::NoMusic | Act::Song(_)) {
            // What was listened to is over.
            self.pause();
        }
        if act == Act::AddMusic {
            let at = self.xlip.panel.as_ref().map_or(0.0, |p| p.at);
            return self.choose_song(at);
        }
        let Some(p) = self.xlip.panel.as_mut() else { return };
        match act {
            Act::NoMusic => p.choosing = None,
            Act::Song(k) => {
                let Some(choosing) = p.choosing.as_mut() else { return };
                let Some(path) = choosing.shown().get(k as usize).map(|f| f.path.clone()) else { return };
                (choosing.at, choosing.asked) = (k as usize, Some(path.clone()));
                if let Some(w) = &self.xlip.worker {
                    w.song(path);
                }
            }
            Act::Listen(k) => {
                let Some(choosing) = p.choosing.as_mut() else { return };
                let Some(path) = choosing.shown().get(k as usize).map(|f| f.path.clone()) else { return };
                let again = choosing.heard.take_if(|h| h.0 == path && h.1 == p.turn).is_some();
                choosing.at = k as usize;
                if again {
                    return self.pause();
                }
                if let Some(w) = &self.xlip.worker {
                    p.turn = w.listen(path.clone());
                    choosing.heard = Some((path, p.turn));
                    (p.seek, p.seeking) = (None, None);
                }
            }
            Act::SongLevel(up) => {
                p.change_song(|e, k| e.songs[k].volume = e.songs[k].volume.saturating_add_signed(if up { 5 } else { -5 }).min(LOUDEST));
                // It is heard at once.
                if let (Some(of), Some(w)) = (p.source(), &self.xlip.worker) {
                    w.gains.set(&p.edit(&of).gains());
                }
            }
            Act::SongSkip(up) => {
                p.change_song(|e, k| e.skip_song(k, (e.songs[k].skip + if up { 1.0 } else { -1.0 }).round()));
                self.replay();
            }
            Act::SongFade(up) => {
                p.change_song(|e, k| e.songs[k].fade = stepped(&FADES, Some(e.songs[k].fade), up).unwrap_or(0));
                self.replay();
            }
            Act::SongBeats(k) => p.change_song(|e, n| e.songs[n].beats = k.min(BEATS.len() as u8 - 1)),
            _ => {}
        }
    }

    /// The keys while a song is chosen; true if one is.
    pub(super) fn choosing_key(&mut self, key: &Key) -> bool {
        let Some(choosing) = self.xlip.panel.as_mut().and_then(|p| p.choosing.as_mut()) else { return false };
        match key {
            Key::Text(t) => choosing.write(|w| w.push_str(t)),
            Key::Backspace => choosing.write(|w| {
                w.pop();
            }),
            Key::BackWord => choosing.write(|w| {
                let left = w.trim_end();
                *w = left.rfind(' ').map_or(String::new(), |at| left[..=at].into());
            }),
            Key::BackAll => choosing.write(String::clear),
            Key::Up => choosing.go(-1),
            Key::Down => choosing.go(1),
            Key::Right => {
                let k = choosing.at.min(u16::MAX as usize) as u16;
                self.xlip_act(Act::Listen(k));
            }
            Key::PageUp => choosing.go(-8),
            Key::PageDown => choosing.go(8),
            Key::Enter => {
                let k = choosing.at.min(u16::MAX as usize) as u16;
                self.xlip_act(Act::Song(k));
            }
            Key::Escape => self.xlip_act(Act::NoMusic),
            _ => {}
        }
        true
    }
}

/// The songs, in the column beside the player.
pub fn column(page: &mut Page, choosing: &Choosing, (note, turn): (&str, u64), r: Rect) {
    page.text(Rect::new(r.x, r.y, r.w - 90, 28), "Add music", N::fg(), 18.0, HAlign::Left);
    page.button(Rect::new(r.right() - 80, r.y, 80, 28), "Cancel", Act::NoMusic, false);
    let field = Rect::new(r.x, r.y + 38, r.w, 32);
    page.panel(field, N::field_tint(), 10.0);
    let (typed, color) = if choosing.typed.is_empty() { ("Type to search\u{2026}".into(), N::dim()) } else { (format!("{}\u{2502}", choosing.typed), N::fg()) };
    page.text(Rect::new(field.x + 12, field.y, field.w - 20, field.h), &typed, color, 13.0, HAlign::Left);
    let list = Rect::new(r.x, field.bottom() + 8, r.w, (r.bottom() - 22).saturating_sub(field.bottom() + 8));
    let shown = choosing.shown();
    let empty = match &choosing.all {
        None => "Looking for songs\u{2026}",
        Some(all) if all.is_empty() => "No songs in your Music or Downloads folder",
        Some(_) if shown.is_empty() => "No song is called that",
        _ => "",
    };
    if !empty.is_empty() {
        page.text(Rect { h: 40, ..list }, empty, N::dim(), 13.0, HAlign::Left);
    }
    let room = (list.h / ROW).max(1) as usize;
    // The one it is at is always among them.
    let first = (choosing.at + 1).saturating_sub(room.div_ceil(2) + room / 4).min(shown.len().saturating_sub(room));
    for (row, (k, file)) in shown.iter().enumerate().skip(first).take(room).enumerate() {
        let act = Act::Song(k.min(u16::MAX as usize) as u16);
        let line = Rect::new(list.x, list.y + row as u32 * ROW, list.w, ROW - 2);
        let on = k == choosing.at;
        let fill = if on { N::accent() } else if page.over(act) { N::press_tint() } else { N::hover_tint() };
        page.panel(line, fill, 8.0);
        let (ink, soft) = if on { (N::on_accent(), N::on_accent()) } else { (N::fg(), N::dim()) };
        let asked = choosing.asked.as_ref() == Some(&file.path);
        let from = if asked { "Reading\u{2026}" } else { &file.folder };
        let w = (page.fonts.measure(Family::Sans, from, 11.0, 0.0) + 4).min(line.w / 3);
        page.text(Rect::new(line.right() - 10 - w, line.y, w, line.h), from, soft, 11.0, HAlign::Right);
        // To hear it before it is taken.
        let listen = Act::Listen(k.min(u16::MAX as usize) as u16);
        let ear = Rect::new(line.x, line.y, 30, line.h);
        let heard = choosing.heard.as_ref().is_some_and(|h| h.0 == file.path && h.1 == turn);
        let icon = if heard { Icon::Pause } else { Icon::Play };
        page.items.push(Item::Icon { rect: Rect::new(ear.x + 10, ear.y + 8, 12, 12), icon, color: if page.over(listen) || heard { ink } else { soft } });
        page.hit(ear, ear, listen);
        page.text(Rect::new(ear.right(), line.y, line.w - 50 - w, line.h), &file.name, ink, 13.0, HAlign::Left);
        page.hit(Rect::new(ear.right(), line.y, line.w - ear.w, line.h), line, act);
    }
    let count = if shown.is_empty() { String::new() } else { "\u{25b6} or the right arrow plays one first".into() };
    page.text(Rect::new(r.x, r.bottom() - 20, r.w, 20), if note.is_empty() { &count } else { note }, N::dim(), 12.0, HAlign::Left);
}

/// What the song `k` sounds like, on its block `at`.
pub fn wave(page: &mut Page, p: &Panel, of: &Source, shape: &Shape, k: usize, at: Rect, ink: N::Rgba) {
    let edit = p.edit(of);
    let Some((song, waves)) = edit.songs.get(k).and_then(|s| Some((s, &p.heard.of_song(&s.path)?.waves))) else { return };
    let (Some(bars), true) = (waves.first().filter(|w| !w.is_empty()), at.w > 8) else { return };
    let (span, course) = (shape.span(of), edit.course());
    let slopes = edit.slopes(&course, k);
    let begins = course.shown(song.from);
    // How long it has been heard `x` along the strip, and what of it that is.
    let since = |x: f64| {
        let t = span.0 + (x - shape.strip.x as f64) / shape.strip.w as f64 * span.length();
        (course.shown(t.max(song.from)) - begins).max(0.0)
    };
    let place = |since: f64| (((song.skip + since) / song.length * bars.len() as f64) as usize).min(bars.len() - 1);
    const WIDE: u32 = 3;
    let color = [ink[0], ink[1], ink[2], 80];
    let each = (0..at.w / WIDE).map(|n| {
        let (from, to) = (since((at.x + n * WIDE) as f64), since((at.x + (n + 1) * WIDE) as f64));
        let (a, b) = (place(from), place(to));
        // It is seen to come and go.
        (bars[a..=b.max(a)].iter().fold(0.0f32, |x, y| x.max(*y)) * slopes.there((from + to) / 2.0) as f32, color)
    });
    let bars = Bars { from: 0.0, wide: WIDE as f32, each: each.collect() };
    page.items.push(Item::Bars { rect: Rect::new(at.x, at.y + 2, at.w, at.h - 4), bars });
}

#[cfg(test)]
impl Choosing {
    /// As if that song were listened to.
    pub(super) fn listened(&mut self, path: &str, turn: u64) {
        self.heard = Some((path.into(), turn));
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, edit_of, hit, pull};
    use super::*;

    fn file(name: &str, folder: &str) -> File {
        File { path: format!("/{folder}/{name}.mp3").into(), name: name.into(), folder: folder.into(), saved: 1 }
    }

    /// One is being chosen for where the clip is at 10.
    fn choosing() -> AppState {
        let mut app = app(1);
        app.xlip.panel.as_mut().unwrap().at = 10.0;
        app.xlip_act(Act::AddMusic);
        let all = vec![file("Night Drive", "Music"), file("Drive Home", "Downloads"), file("Sunrise", "Music")];
        app.xlip.panel.as_mut().unwrap().songs_found(all);
        app
    }

    fn known(app: &mut AppState, path: &str, length: Option<f64>) {
        app.xlip.panel.as_mut().unwrap().song_known(Path::new(path), length);
    }

    #[test]
    fn a_song_is_searched_for_and_put_where_the_player_is() {
        let mut app = choosing();
        for key in ["d", "r", "i", "v", "e", " ", "d", "o"] {
            app.xlip_key(Key::Text(key.into()));
        }
        let names = |app: &AppState| app.xlip.panel.as_ref().unwrap().choosing.as_ref().unwrap().shown().iter().map(|f| f.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&app), ["Drive Home"]);
        app.xlip_key(Key::BackWord);
        assert_eq!(names(&app), ["Night Drive", "Drive Home"]);
        app.xlip_key(Key::Down);
        app.xlip_key(Key::Enter);
        // What was not asked for is not put there.
        known(&mut app, "/Music/Sunrise.mp3", Some(100.0));
        assert!(edit_of(&app).songs.is_empty());
        known(&mut app, "/Downloads/Drive Home.mp3", Some(8.0));
        let songs = edit_of(&app).songs;
        assert_eq!((songs.len(), songs[0].name().as_str(), songs[0].from, songs[0].to), (1, "Drive Home", 10.0, 18.0));
        let p = app.xlip.panel.as_ref().unwrap();
        assert!(p.choosing.is_none() && p.pick == Pick::Block(Sort::Songs, 0) && p.tab == Tab::Edit);
        app.xlip_key(Key::Undo);
        assert!(edit_of(&app).songs.is_empty());
    }

    #[test]
    fn one_is_listened_to_until_it_is_pressed_again() {
        let mut app = choosing();
        let turn = app.xlip.panel.as_ref().unwrap().turn;
        app.xlip.panel.as_mut().unwrap().choosing.as_mut().unwrap().listened("/Downloads/Drive Home.mp3", turn);
        let hears = |app: &AppState| app.xlip.panel.as_ref().unwrap().choosing.as_ref().unwrap().heard.is_some();
        // (Without a worker no other begins.)
        app.xlip_act(Act::Listen(0));
        assert!(hears(&app));
        let at = |app: &AppState| app.xlip.panel.as_ref().unwrap().choosing.as_ref().unwrap().shown().iter().position(|f| f.name == "Drive Home").unwrap() as u16;
        let there = at(&app);
        app.xlip_act(Act::Listen(there));
        assert!(!hears(&app) && !app.xlip.panel.as_ref().unwrap().listens());
        // Nothing was chosen by that.
        assert!(edit_of(&app).songs.is_empty());
    }

    #[test]
    fn one_that_cannot_be_played_is_said_and_another_can_be_chosen() {
        let mut app = choosing();
        app.xlip_act(Act::Song(2));
        known(&mut app, "/Music/Sunrise.mp3", None);
        let p = app.xlip.panel.as_ref().unwrap();
        assert!(!p.note.is_empty() && p.choosing.as_ref().is_some_and(|c| c.asked.is_none()));
        app.xlip_key(Key::Escape);
        assert!(app.xlip.panel.as_ref().is_some_and(|p| p.choosing.is_none() && p.tab == Tab::Edit));
    }

    #[test]
    fn a_click_on_its_lane_asks_for_one_there_and_one_that_is_there_is_picked() {
        let mut app = app(1);
        app.xlip_act(Tab::Edit.act());
        pull(&mut app, Act::Blocks(Sort::Songs), 5.0, 5.0);
        let place = app.xlip.panel.as_ref().unwrap().choosing.as_ref().unwrap().place;
        assert!((place - 5.0).abs() < 0.1, "{place}");
        app.xlip.panel.as_mut().unwrap().songs_found(vec![file("a", "Music")]);
        app.xlip_act(Act::Song(0));
        known(&mut app, "/Music/a.mp3", Some(100.0));
        // Its volume, its beginning, then it goes along with the pointer.
        app.xlip_key(Key::Right);
        app.xlip_act(Act::SongSkip(true));
        app.xlip_act(Act::SongFade(false));
        let song = edit_of(&app).songs[0].clone();
        assert_eq!((song.volume, song.skip, song.fade), (65, 1.0, 5));
        pull(&mut app, Act::BlockEnd(Sort::Songs, 0, false), song.to, 15.0);
        pull(&mut app, Act::Block(Sort::Songs, 0), 8.0, 11.0);
        let moved = edit_of(&app).songs[0].clone();
        assert!((moved.from - 8.0).abs() < 0.2 && (moved.to - 18.0).abs() < 0.2 && moved.skip == 1.0, "{moved:?}");
        pull(&mut app, Act::BlockEnd(Sort::Songs, 0, true), moved.from, 10.0);
        assert!((edit_of(&app).songs[0].skip - 3.0).abs() < 0.2);
        app.xlip_key(Key::Delete);
        assert!(edit_of(&app).songs.is_empty());
    }

    #[test]
    fn a_long_list_shows_where_one_is_in_it() {
        let mut app = choosing();
        let all: Vec<File> = (0..200).map(|k| file(&format!("Song {k}"), "Music")).collect();
        app.xlip.panel.as_mut().unwrap().songs_found(all);
        for _ in 0..12 {
            hit(&app, Act::Song(app.xlip.panel.as_ref().unwrap().choosing.as_ref().unwrap().at as u16));
            app.xlip_key(Key::PageDown);
        }
        hit(&app, Act::Song(96));
    }
}
