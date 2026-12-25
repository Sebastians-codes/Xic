//! What comes and goes on a lane under the strip: parts in which the picture
//! is closer, what is written on it, and music. One is put there with a click or
//! drawn with a drag, and pulled along or by an end.

use super::view::{Page, Shape};
use super::*;
use crate::ui::scene::HAlign;

/// No shorter, in seconds.
const LEAST: f64 = 0.2;
/// More at a time are in the last row together.
const MOST_ROWS: usize = 3;
/// How long a new one is, of what the timeline shows, and at most.
const NEW: f64 = 0.15;
const NEW_MOST: f64 = 3.0;

/// What a lane has on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Zooms,
    Texts,
    Songs,
}

impl Tab {
    pub fn sort(self) -> Option<Sort> {
        match self {
            Tab::Picture => Some(Sort::Zooms),
            Tab::Text => Some(Sort::Texts),
            Tab::Sound => Some(Sort::Songs),
            _ => None,
        }
    }
}

impl Sort {
    /// From where to where each is.
    pub fn spans(self, edit: &Edit) -> Vec<(f64, f64)> {
        match self {
            Sort::Zooms => edit.zooms.iter().map(|z| (z.from, z.to)).collect(),
            Sort::Texts => edit.texts.iter().map(|t| (t.from, t.to)).collect(),
            Sort::Songs => edit.songs.iter().map(|s| (s.from, s.to)).collect(),
        }
    }

    fn set(self, edit: &mut Edit, k: usize, (from, to): (f64, f64), length: f64) {
        match self {
            Sort::Zooms => edit.zooms.get_mut(k).into_iter().for_each(|z| (z.from, z.to) = (from, to)),
            Sort::Texts => edit.texts.get_mut(k).into_iter().for_each(|t| (t.from, t.to) = (from, to)),
            Sort::Songs => edit.set_song(k, (from, to), length),
        }
    }

    /// A new one; returns which it is.
    fn add(self, edit: &mut Edit, (from, to): (f64, f64)) -> usize {
        match self {
            Sort::Zooms => {
                let k = edit.zooms.iter().take_while(|z| z.from < from).count();
                edit.zooms.insert(k, Zoom { from, to, ..Zoom::default() });
                k
            }
            Sort::Texts => {
                // Not on another that is there then.
                let taken = |y: &f64| edit.texts.iter().any(|t| t.from < to && t.to > from && (t.y - y).abs() < 0.12);
                let y = [0.8, 0.2, 0.5, 0.65, 0.35].into_iter().find(|y| !taken(y)).unwrap_or(0.5);
                edit.texts.push(Text { from, to, y, ..Text::default() });
                edit.texts.len() - 1
            }
            // (That is chosen first: `choose_song`.)
            Sort::Songs => 0,
        }
    }

    fn remove(self, edit: &mut Edit, k: usize) {
        match self {
            Sort::Zooms if k < edit.zooms.len() => drop(edit.zooms.remove(k)),
            Sort::Texts if k < edit.texts.len() => drop(edit.texts.remove(k)),
            Sort::Songs if k < edit.songs.len() => drop(edit.songs.remove(k)),
            _ => {}
        }
    }

    /// Between where and where the one that would be `k` can be, given that
    /// what is there now stays: the picture cannot be closer to two places.
    fn room(self, spans: &[(f64, f64)], k: usize, length: f64) -> (f64, f64) {
        if self.stack() {
            return (0.0, length);
        }
        let before = k.checked_sub(1).and_then(|k| spans.get(k)).map_or(0.0, |s| s.1);
        let after = spans.get(k + 1).map_or(length, |s| s.0);
        (before, after)
    }

    /// There can be several at a time.
    fn stack(self) -> bool {
        self != Sort::Zooms
    }

    /// How high its lane is.
    pub fn high(self) -> u32 {
        if self == Sort::Texts { 44 } else { 30 }
    }

    /// The same with what is on it now: two songs need room for both.
    pub fn high_with(self, edit: &Edit) -> u32 {
        if self == Sort::Songs && rows(&self.spans(edit)).1 > 1 { 52 } else { self.high() }
    }

    fn name(self, edit: &Edit, k: usize) -> String {
        match self {
            Sort::Zooms => edit.zooms.get(k).map_or(String::new(), |z| format!("{:.4}", z.by).trim_end_matches('0').trim_end_matches('.').to_string() + "\u{d7}"),
            Sort::Texts => edit.texts.get(k).map_or(String::new(), |t| t.text.replace('\n', " ")),
            Sort::Songs => edit.songs.get(k).map_or(String::new(), |s| s.name()),
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Sort::Zooms => "Click here, or drag over a part, to go closer for a moment",
            Sort::Texts => "Click here, or drag over a part, to write something",
            Sort::Songs => "Click here to add a song of your own from there on",
        }
    }
}

impl Panel {
    /// The one that is picked, as it is now.
    pub(super) fn picked_span(&self, of: &Source) -> Option<(usize, (f64, f64))> {
        let k = self.block?;
        Some((k, *self.tab.sort()?.spans(&self.edit(of)).get(k)?))
    }

    /// Lets it be from `from` to `to`, as far as there is room.
    fn set_span(&mut self, k: usize, from: f64, to: f64) {
        let Some(sort) = self.tab.sort() else { return };
        self.change(|e, of| {
            let room = sort.room(&sort.spans(e), k, of.length);
            let (from, to) = (from.max(room.0), to.min(room.1));
            if to - from >= LEAST - 1e-9 {
                sort.set(e, k, (from, to), of.length);
            }
        });
    }

    /// Moves it to begin at `from`, as long as it is; its ends keep to edges
    /// near them.
    pub(super) fn move_block(&mut self, k: usize, from: f64, track: Rect) {
        let (Some(sort), Some(of)) = (self.tab.sort(), self.source()) else { return };
        let spans = sort.spans(&self.edit(&of));
        let Some(&(a, b)) = spans.get(k) else { return };
        let (long, room) = (b - a, sort.room(&spans, k, of.length));
        let start = self.snapped(from, track, &[a, b]);
        let end = self.snapped(from + long, track, &[a, b]);
        self.snap = start.or(end);
        let from = start.or(end.map(|e| e - long)).unwrap_or(from);
        let from = from.min(room.1 - long).max(room.0);
        self.set_span(k, from, from + long);
    }

    /// Pulls its start, or its end, to `at`.
    pub(super) fn pull_block(&mut self, k: usize, start: bool, at: f64) {
        let (Some(sort), Some(of)) = (self.tab.sort(), self.source()) else { return };
        let Some(&(a, b)) = sort.spans(&self.edit(&of)).get(k) else { return };
        match start {
            true => self.set_span(k, at.min(b - LEAST), b),
            false => self.set_span(k, a, at.max(a + LEAST)),
        }
    }

    /// Puts a new one at `from`, up to `to` or as long as is usual, and picks
    /// it; the one that is there is picked instead.
    pub(super) fn add_block(&mut self, from: f64, to: Option<f64>) {
        let (Some(sort), Some(of)) = (self.tab.sort(), self.source()) else { return };
        let spans = sort.spans(&self.edit(&of));
        if let (Some(k), None, false) = (spans.iter().position(|s| (s.0..s.1).contains(&from)), to, sort.stack()) {
            self.block = Some(k);
            return;
        }
        if sort == Sort::Songs {
            return;
        }
        let usual = (self.shown(&of).length() * NEW).clamp(LEAST.max(0.5), NEW_MOST);
        let k = if sort.stack() { spans.len() } else { spans.iter().take_while(|s| s.0 < from).count() };
        // Before the one that comes after, as that is not there yet.
        let after = spans.get(k).map_or(of.length, |s| s.0);
        let before = k.checked_sub(1).filter(|_| !sort.stack()).map_or(0.0, |k| spans[k].1);
        let to = to.unwrap_or(from + usual).min(after);
        let from = from.min(to - LEAST).max(before);
        if to - from < LEAST - 1e-9 {
            self.note = "There is no room for another".into();
            return;
        }
        let mut new = 0;
        self.change(|e, _| new = sort.add(e, (from, to)));
        self.block = Some(new);
    }

    /// One is drawn from `from` to `to`: a new one, once it is long enough,
    /// then that.
    pub(super) fn draw_block(&mut self, from: f64, to: f64) {
        match self.block {
            Some(k) => self.set_span(k, from, to),
            None if to - from >= LEAST => self.add_block(from, Some(to)),
            None => {}
        }
    }

    /// Takes out the one that is picked.
    pub(super) fn remove_block(&mut self) {
        if let (Some(k), Some(sort)) = (self.block.take(), self.tab.sort()) {
            self.change(|e, _| sort.remove(e, k));
        }
    }
}

/// In which row each is, so that none is over another, and how many there are.
fn rows(spans: &[(f64, f64)]) -> (Vec<usize>, usize) {
    let mut ends: Vec<Vec<(f64, f64)>> = Vec::new();
    let place = |s: &(f64, f64)| {
        let free = |row: &Vec<(f64, f64)>| row.iter().all(|o| o.1 <= s.0 + 1e-6 || o.0 >= s.1 - 1e-6);
        let k = ends.iter().position(free).unwrap_or(ends.len()).min(MOST_ROWS - 1);
        ends.resize_with(ends.len().max(k + 1), Vec::new);
        ends[k].push(*s);
        k
    };
    let all: Vec<usize> = spans.iter().map(place).collect();
    let count = all.iter().max().map_or(1, |k| k + 1);
    (all, count)
}

/// The lane, and what is on it.
pub fn draw(page: &mut Page, p: &Panel, of: &Source, shape: &Shape) {
    let (Some(sort), r) = (p.tab.sort(), shape.lane) else { return };
    let edit = p.edit(of);
    page.panel(r, N::hover_tint(), 8.0);
    let spans = sort.spans(&edit);
    if spans.is_empty() {
        let color = if page.over(Act::Blocks) { N::fg() } else { N::dim() };
        page.text(r, sort.hint(), color, 12.0, HAlign::Center);
    }
    let span = shape.span(of);
    let (row, count) = rows(&spans);
    let high = ((r.h - 4) / count as u32).min(26);
    let top = r.y + (r.h - high * count as u32) / 2;
    // The one that is picked is on top of others.
    let mut order: Vec<usize> = (0..spans.len().min(255)).collect();
    order.sort_by_key(|k| p.block != Some(*k));
    for (k, (from, to)) in order.into_iter().map(|k| (k, spans[k])) {
        let part = shape.part(of, from, to);
        if part.w == 0 {
            continue;
        }
        let at = Rect::new(part.x, top + row[k] as u32 * high, part.w, if count > 1 { high - 1 } else { high });
        let (act, picked) = (Act::Block(k as u8), p.block == Some(k));
        let ends = [(true, from, at.x), (false, to, at.right().saturating_sub(10))];
        let over = page.over(act) || ends.iter().any(|e| page.over(Act::BlockEnd(k as u8, e.0)));
        let fill = if picked { N::accent() } else if over { N::dot() } else { N::press_tint() };
        page.panel(at, fill, 6.0);
        let ink = if picked { N::on_accent() } else { N::fg_on(&[fill]) };
        if sort == Sort::Songs {
            music::wave(page, p, of, shape, k, at, ink);
        }
        if at.w >= 44 {
            page.text(Rect::new(at.x + 12, at.y, at.w - 24, at.h), &sort.name(&edit, k), ink, if at.h < 16 { 10.0 } else { 12.0 }, HAlign::Center);
        }
        for (start, t, x) in ends {
            // An end out of sight is not there to be pulled.
            if span.holds(t) && at.w >= 24 {
                page.panel(Rect::new(x + 4, at.y + at.h / 4, 2, at.h - 2 * (at.h / 4)), ink, 1.0);
                page.hit(Rect::new(x, at.y, 10, at.h), r, Act::BlockEnd(k as u8, start));
            }
        }
        page.hit(at, r, act);
    }
    let now = p.place();
    if span.holds(now) {
        let x = shape.part(of, now, now).x;
        page.panel(Rect::new(x.max(1) - 1, r.y - 6, 2, r.h + 8), [255, 255, 255, 240], 1.0);
    }
    page.hit(r, r, Act::Blocks);
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, edit_of, pull};
    use super::*;

    fn framing() -> AppState {
        let mut app = app(1);
        app.xlip_act(Tab::Picture.act());
        app
    }

    fn spans(app: &AppState) -> Vec<(f64, f64)> {
        let round = |t: f64| (t * 10.0).round() / 10.0;
        Sort::Zooms.spans(&edit_of(app)).into_iter().map(|(a, b)| (round(a), round(b))).collect()
    }

    #[test]
    fn one_is_put_there_with_a_click_and_drawn_with_a_drag() {
        let mut app = framing();
        pull(&mut app, Act::Blocks, 6.0, 6.0);
        assert_eq!((spans(&app), app.xlip.panel.as_ref().unwrap().block), (vec![(6.0, 9.0)], Some(0)));
        pull(&mut app, Act::Blocks, 20.0, 15.0);
        assert_eq!((spans(&app), app.xlip.panel.as_ref().unwrap().block), (vec![(6.0, 9.0), (15.0, 20.0)], Some(1)));
        // Between two there is only so much room.
        pull(&mut app, Act::Blocks, 13.0, 13.0);
        assert_eq!(spans(&app), [(6.0, 9.0), (13.0, 15.0), (15.0, 20.0)]);
        // Each was one thing done.
        app.xlip_key(Key::Undo);
        app.xlip_key(Key::Undo);
        assert_eq!(spans(&app), [(6.0, 9.0)]);
    }

    #[test]
    fn it_is_pulled_along_and_by_its_ends_and_never_over_another() {
        let mut app = framing();
        for at in [6.0, 15.0] {
            pull(&mut app, Act::Blocks, at, at);
        }
        pull(&mut app, Act::Block(0), 7.0, 9.0);
        assert_eq!(spans(&app), [(8.0, 11.0), (15.0, 18.0)]);
        pull(&mut app, Act::Block(0), 9.0, 25.0);
        assert_eq!(spans(&app), [(12.0, 15.0), (15.0, 18.0)]);
        pull(&mut app, Act::BlockEnd(0, true), 12.0, 3.0);
        pull(&mut app, Act::BlockEnd(1, false), 18.0, 40.0);
        assert_eq!(spans(&app), [(3.0, 15.0), (15.0, 30.0)]);
        // An end stops short of the other.
        pull(&mut app, Act::BlockEnd(0, false), 15.0, 0.0);
        assert_eq!(spans(&app), [(3.0, 3.2), (15.0, 30.0)]);
        app.xlip_key(Key::Delete);
        assert_eq!(spans(&app), [(15.0, 30.0)]);
    }

    #[test]
    fn those_at_the_same_time_are_in_rows() {
        assert_eq!(rows(&[(0.0, 3.0), (3.0, 5.0), (1.0, 4.0), (4.0, 6.0)]), (vec![0, 0, 1, 1], 2));
        assert_eq!(rows(&[(0.0, 9.0); 5]), (vec![0, 1, 2, 2, 2], 3));
        assert_eq!(rows(&[]), (vec![], 1));
    }

    #[test]
    fn texts_go_over_each_other_and_a_click_beside_one_is_another() {
        let mut app = app(1);
        app.xlip_act(Tab::Text.act());
        for (from, to) in [(5.0, 5.0), (15.0, 20.0)] {
            pull(&mut app, Act::Blocks, from, to);
        }
        pull(&mut app, Act::Block(0), 6.0, 17.0);
        let texts: Vec<_> = Sort::Texts.spans(&edit_of(&app)).into_iter().map(|(a, b)| (a.round(), b.round())).collect();
        assert_eq!(texts, [(16.0, 19.0), (15.0, 20.0)]);
        app.xlip_key(Key::Delete);
        assert_eq!(edit_of(&app).texts.len(), 1);
    }

    #[test]
    fn its_ends_keep_to_what_is_near() {
        let mut app = framing();
        app.xlip.panel.as_mut().unwrap().change(|e, _| {
            e.cut(10.0, 12.0);
        });
        pull(&mut app, Act::Blocks, 3.0, 3.0);
        pull(&mut app, Act::Block(0), 4.0, 7.95);
        assert_eq!(edit_of(&app).zooms[0].to, 10.0);
    }
}
