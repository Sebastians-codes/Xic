//! What comes and goes on a lane under the strip: what is written on the
//! picture, parts in which that is closer, and music. One is put there with a
//! click or drawn with a drag, and pulled along or by an end.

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

impl Sort {
    /// As their lanes are under each other.
    pub const ALL: [Sort; 3] = [Sort::Texts, Sort::Zooms, Sort::Songs];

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

    /// How many rows its lane has with what is on it now.
    pub fn rows(self, edit: &Edit) -> u32 {
        rows(&self.spans(edit)).1 as u32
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
            Sort::Zooms => "Click to go closer for a moment",
            Sort::Texts => "Click to write something on the picture",
            Sort::Songs => "Click to add a song of your own",
        }
    }

    /// What it is called, and what puts one there where one looks.
    fn called(self) -> (&'static str, Act) {
        match self {
            Sort::Zooms => ("Zoom in", Act::AddZoom),
            Sort::Texts => ("Text", Act::AddText),
            Sort::Songs => ("Music", Act::AddMusic),
        }
    }
}

impl Panel {
    /// The one on a lane that is picked, as it is now.
    pub(super) fn picked_span(&self, of: &Source) -> Option<(f64, f64)> {
        let Pick::Block(sort, k) = self.pick else { return None };
        sort.spans(&self.edit(of)).get(k).copied()
    }

    /// Lets the one that is `k` be from `from` to `to`, as far as there is room.
    fn set_span(&mut self, (sort, k): (Sort, usize), from: f64, to: f64) {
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
    pub(super) fn move_block(&mut self, (sort, k): (Sort, usize), from: f64, track: Rect) {
        let Some(of) = self.source() else { return };
        let spans = sort.spans(&self.edit(&of));
        let Some(&(a, b)) = spans.get(k) else { return };
        let (long, room) = (b - a, sort.room(&spans, k, of.length));
        let start = self.snapped(from, track, &[a, b]);
        let end = self.snapped(from + long, track, &[a, b]);
        self.snap = start.or(end);
        let from = start.or(end.map(|e| e - long)).unwrap_or(from);
        let from = from.min(room.1 - long).max(room.0);
        self.set_span((sort, k), from, from + long);
    }

    /// Pulls its start, or its end, to `at`.
    pub(super) fn pull_block(&mut self, (sort, k): (Sort, usize), start: bool, at: f64) {
        let Some(of) = self.source() else { return };
        let Some(&(a, b)) = sort.spans(&self.edit(&of)).get(k) else { return };
        match start {
            true => self.set_span((sort, k), at.min(b - LEAST), b),
            false => self.set_span((sort, k), a, at.max(a + LEAST)),
        }
    }

    /// Puts a new one at `from`, up to `to` or as long as is usual, and picks
    /// it; the one that is there is picked instead.
    pub(super) fn add_block(&mut self, sort: Sort, from: f64, to: Option<f64>) {
        let Some(of) = self.source() else { return };
        let spans = sort.spans(&self.edit(&of));
        if let (Some(k), None, false) = (spans.iter().position(|s| (s.0..s.1).contains(&from)), to, sort.stack()) {
            self.pick = Pick::Block(sort, k);
            return;
        }
        if sort == Sort::Songs {
            return;
        }
        let k = if sort.stack() { spans.len() } else { spans.iter().take_while(|s| s.0 < from).count() };
        // Before the one that comes after, as that is not there yet.
        let after = spans.get(k).map_or(of.length, |s| s.0);
        let before = k.checked_sub(1).filter(|_| !sort.stack()).map_or(0.0, |k| spans[k].1);
        let to = to.unwrap_or(from + usual(self.shown(&of).length())).min(after);
        let from = from.min(to - LEAST).max(before);
        if to - from < LEAST - 1e-9 {
            self.note = "There is no room for another".into();
            return;
        }
        let mut new = 0;
        self.change(|e, _| new = sort.add(e, (from, to)));
        self.pick = Pick::Block(sort, new);
    }

    /// One is drawn from `from` to `to`: a new one, once it is long enough,
    /// then that.
    pub(super) fn draw_block(&mut self, sort: Sort, from: f64, to: f64) {
        match self.block(sort) {
            Some(k) => self.set_span((sort, k), from, to),
            None if to - from >= LEAST => self.add_block(sort, from, Some(to)),
            None => {}
        }
    }

    /// Takes out the one that is picked.
    pub(super) fn remove_block(&mut self) {
        if let Pick::Block(sort, k) = self.pick {
            self.pick = Pick::Nothing;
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

/// How long a new one is where so much is shown.
fn usual(shown: f64) -> f64 {
    (shown * NEW).clamp(LEAST.max(0.5), NEW_MOST)
}

/// Which part of the timeline is not in the copy.
pub fn left_out(edit: &Edit, of: &Source) -> Vec<(f64, f64)> {
    let ends = [(0.0, edit.start), (edit.end, of.length)];
    ends.into_iter().chain(edit.cuts.iter().map(|c| (c.from, c.to))).filter(|s| s.1 > s.0).collect()
}

/// What is before a lane: its name, and a way to put something there.
pub fn head(page: &mut Page, sort: Sort, r: Rect) {
    let (name, act) = sort.called();
    let add = Rect::new(r.right() - 44, r.y, 44, r.h.min(22));
    page.text(Rect { w: r.w - 50, h: r.h.min(22), ..r }, name, N::fg(), 12.5, HAlign::Left);
    page.button(add, "+", act, false);
}

/// The lane of `sort` at `r`, and what is on it.
pub fn draw(page: &mut Page, p: &Panel, of: &Source, shape: &Shape, (sort, r): (Sort, Rect)) {
    let edit = p.edit(of);
    page.panel(r, N::hover_tint(), 6.0);
    for (a, b) in left_out(&edit, of) {
        page.panel(Rect { y: r.y, h: r.h, ..shape.part(of, a, b) }, [0, 0, 0, 90], 0.0);
    }
    let spans = sort.spans(&edit);
    let span = shape.span(of);
    let new = p.skim.at().filter(|_| page.over(Act::Blocks(sort)) && p.hold.is_none());
    if let Some(at) = new {
        // What a click puts there.
        let to = (at + usual(span.length())).min(of.length);
        let to = spans.iter().map(|s| s.0).filter(|from| *from > at && !sort.stack()).fold(to, f64::min);
        let part = shape.part(of, at, to);
        page.panel(Rect::new(part.x, r.y, part.w.max(4), r.h), N::press_tint(), 6.0);
        page.text(Rect::new(part.x + 6, r.y, (part.w.max(70)).min(r.right() - part.x) - 6, r.h), &format!("+ {}", sort.called().0), N::fg(), 11.5, HAlign::Left);
    } else if spans.is_empty() {
        page.text(Rect { x: r.x + 10, w: r.w - 20, ..r }, sort.hint(), N::dot(), 11.5, HAlign::Left);
    }
    let (row, count) = rows(&spans);
    let high = r.h / count as u32;
    // The one that is picked is on top of others.
    let mut order: Vec<usize> = (0..spans.len().min(255)).collect();
    order.sort_by_key(|k| p.block(sort) != Some(*k));
    for (k, (from, to)) in order.into_iter().map(|k| (k, spans[k])) {
        let part = shape.part(of, from, to);
        if part.w == 0 {
            continue;
        }
        let at = Rect::new(part.x, r.y + row[k] as u32 * high, part.w, if count > 1 { high - 1 } else { high });
        let (act, picked) = (Act::Block(sort, k as u8), p.block(sort) == Some(k));
        let ends = [(true, from, at.x), (false, to, at.right().saturating_sub(10))];
        let over = page.over(act) || ends.iter().any(|e| page.over(Act::BlockEnd(sort, k as u8, e.0)));
        let fill = if picked { N::accent() } else if over { N::dot() } else { N::press_tint() };
        page.panel(at, fill, 6.0);
        let ink = if picked { N::on_accent() } else { N::fg_on(&[fill]) };
        if sort == Sort::Songs {
            music::wave(page, p, of, shape, k, at, ink);
            beats::draw(page, p, of, shape, k, at, ink);
        }
        if at.w >= 44 {
            page.text(Rect::new(at.x + 12, at.y, at.w - 24, at.h), &sort.name(&edit, k), ink, if at.h < 16 { 10.0 } else { 12.0 }, HAlign::Center);
        }
        for (start, t, x) in ends {
            // An end out of sight is not there to be pulled.
            if span.holds(t) && at.w >= 24 {
                page.panel(Rect::new(x + 4, at.y + at.h / 4, 2, at.h - 2 * (at.h / 4)), ink, 1.0);
                page.hit(Rect::new(x, at.y, 10, at.h), r, Act::BlockEnd(sort, k as u8, start));
            }
        }
        page.hit(at, r, act);
    }
    page.hit(r, r, Act::Blocks(sort));
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, edit_of, pull};
    use super::*;

    fn framing() -> AppState {
        let mut app = app(1);
        app.xlip_act(Tab::Edit.act());
        app
    }

    fn spans(app: &AppState) -> Vec<(f64, f64)> {
        let round = |t: f64| (t * 10.0).round() / 10.0;
        Sort::Zooms.spans(&edit_of(app)).into_iter().map(|(a, b)| (round(a), round(b))).collect()
    }

    #[test]
    fn one_is_put_there_with_a_click_and_drawn_with_a_drag() {
        let mut app = framing();
        pull(&mut app, Act::Blocks(Sort::Zooms), 6.0, 6.0);
        assert_eq!((spans(&app), app.xlip.panel.as_ref().unwrap().pick), (vec![(6.0, 9.0)], Pick::Block(Sort::Zooms, 0)));
        pull(&mut app, Act::Blocks(Sort::Zooms), 20.0, 15.0);
        assert_eq!((spans(&app), app.xlip.panel.as_ref().unwrap().pick), (vec![(6.0, 9.0), (15.0, 20.0)], Pick::Block(Sort::Zooms, 1)));
        // Between two there is only so much room.
        pull(&mut app, Act::Blocks(Sort::Zooms), 13.0, 13.0);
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
            pull(&mut app, Act::Blocks(Sort::Zooms), at, at);
        }
        pull(&mut app, Act::Block(Sort::Zooms, 0), 7.0, 9.0);
        assert_eq!(spans(&app), [(8.0, 11.0), (15.0, 18.0)]);
        pull(&mut app, Act::Block(Sort::Zooms, 0), 9.0, 25.0);
        assert_eq!(spans(&app), [(12.0, 15.0), (15.0, 18.0)]);
        pull(&mut app, Act::BlockEnd(Sort::Zooms, 0, true), 12.0, 3.0);
        pull(&mut app, Act::BlockEnd(Sort::Zooms, 1, false), 18.0, 40.0);
        assert_eq!(spans(&app), [(3.0, 15.0), (15.0, 30.0)]);
        // An end stops short of the other.
        pull(&mut app, Act::BlockEnd(Sort::Zooms, 0, false), 15.0, 0.0);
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
        app.xlip_act(Tab::Edit.act());
        for (from, to) in [(5.0, 5.0), (15.0, 20.0)] {
            pull(&mut app, Act::Blocks(Sort::Texts), from, to);
        }
        pull(&mut app, Act::Block(Sort::Texts, 0), 6.0, 17.0);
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
        pull(&mut app, Act::Blocks(Sort::Zooms), 3.0, 3.0);
        pull(&mut app, Act::Block(Sort::Zooms, 0), 4.0, 7.95);
        assert_eq!(edit_of(&app).zooms[0].to, 10.0);
    }
}
