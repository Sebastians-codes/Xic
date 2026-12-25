//! Writing on the picture: what is written is seen in the player as it will
//! be in the copy, and is moved and made larger there.

use std::sync::Arc;

use super::view::Page;
use super::*;
use crate::services::xlip::title::{self, Drawn, Looks, Text, COLOURS, LONGEST, SIZES};
use crate::ui::scene::HAlign;

/// Its middle this near to the picture's is meant to be there.
const MIDDLE_PX: f64 = 8.0;

/// The texts as they are drawn, and the player's picture with them on it.
#[derive(Default)]
pub struct Titles {
    drawn: HashMap<Looks, Option<Arc<Drawn>>>,
    on: Option<On>,
}

/// One on the picture: its looks, where, and how much of it is there.
type Put = (Looks, (i32, i32), u8);

struct On {
    /// The picture without them.
    bare: Pixels,
    puts: Vec<Put>,
    with: Pixels,
}

impl Panel {
    /// The picture the player shows, before anything is written on it.
    fn bare(&self) -> Option<&(Pixels, (u32, u32))> {
        self.skim.frame().or(self.frame.as_ref())
    }

    /// Draws what is written at this moment on the player's picture, if that
    /// is not done yet.
    pub(super) fn write_on(&mut self) {
        let puts = self.puts();
        let Some((bare, size)) = self.bare().cloned().filter(|_| !puts.is_empty()) else {
            self.titles.on = None;
            return;
        };
        let same = |on: &On| Arc::ptr_eq(&on.bare, &bare) && on.puts == puts;
        if self.titles.on.as_ref().is_some_and(same) {
            return;
        }
        let mut with = bare.to_vec();
        for (looks, at, there) in &puts {
            if let Some(Some(drawn)) = self.titles.drawn.get(looks) {
                title::put(&mut with, size, drawn, *at, *there as f64 / 255.0);
            }
        }
        self.titles.on = Some(On { bare, puts, with: Arc::new(with) });
    }

    /// What is written now, each drawn once for as long as it is there.
    fn puts(&mut self) -> Vec<Put> {
        let (Some(of), Some((_, size))) = (self.source(), self.bare()) else { return Vec::new() };
        let (size, at) = (*size, self.looked_at());
        let edit = self.edit(&of);
        if self.frames() || edit.texts.is_empty() {
            self.titles.drawn.clear();
            return Vec::new();
        }
        let all: Vec<Looks> = edit.texts.iter().map(|t| t.looks(size)).collect();
        self.titles.drawn.retain(|looks, _| all.contains(looks));
        let mut puts = Vec::new();
        for (k, (text, looks)) in edit.texts.iter().zip(all).enumerate() {
            // The one worked on is there, however little of it is just now.
            let works = self.tab == Tab::Edit && self.block(Sort::Texts) == Some(k) && !self.playing;
            let there = if works && (text.from..=text.to).contains(&at) { 1.0 } else { text.there(at) };
            if there <= 0.0 {
                continue;
            }
            let drawn = self.titles.drawn.entry(looks.clone()).or_insert_with(|| title::draw(&looks).map(Arc::new));
            if let Some(drawn) = drawn {
                puts.push((looks, text.place(drawn, size), (there * 255.0).round() as u8));
            }
        }
        puts
    }

    /// The player's picture, with what is written on it.
    pub(super) fn picture(&self) -> Option<(Pixels, (u32, u32))> {
        let (bare, size) = self.bare()?;
        let with = self.titles.on.as_ref().filter(|on| Arc::ptr_eq(&on.bare, bare));
        Some((with.map_or(bare, |on| &on.with).clone(), *size))
    }

    /// Where each text that is seen now is, on the player's picture at `r`.
    pub(super) fn title_boxes(&self, r: Rect) -> Vec<(usize, Rect)> {
        let (Some(of), Some(on), Some((_, size))) = (self.source(), &self.titles.on, self.bare()) else { return Vec::new() };
        let edit = self.edit(&of);
        let one = r.w as f64 / size.0.max(1) as f64;
        let place = |at: i32, most: u32| (at as f64 * one).round().clamp(0.0, most as f64) as u32;
        let boxed = |(k, text): (usize, &Text)| {
            let looks = text.looks(*size);
            let drawn = self.titles.drawn.get(&looks)?.as_ref()?;
            let (x, y) = text.place(drawn, *size);
            on.puts.iter().find(|p| p.0 == looks && p.1 == (x, y))?;
            let (x0, y0) = (place(x, r.w), place(y, r.h));
            let (x1, y1) = (place(x + drawn.w as i32, r.w), place(y + drawn.h as i32, r.h));
            (x1 > x0 && y1 > y0).then(|| (k, Rect::new(r.x + x0, r.y + y0, x1 - x0, y1 - y0)))
        };
        edit.texts.iter().enumerate().filter_map(boxed).collect()
    }

    /// Changes the text that is picked.
    pub(super) fn change_text(&mut self, change: impl FnOnce(&mut Text)) {
        let k = self.block(Sort::Texts);
        self.change(|e, _| {
            if let Some(text) = k.and_then(|k| e.texts.get_mut(k)) {
                change(text);
            }
        });
    }

    pub(super) fn text(&self) -> Option<Text> {
        let of = self.source()?;
        self.edit(&of).texts.get(self.block(Sort::Texts)?).cloned()
    }

    /// No more is written; nothing is left of one with nothing in it.
    pub(super) fn end_writing(&mut self) {
        if self.writing.take().is_some() && self.text().is_some_and(|t| t.is_blank()) {
            self.remove_block();
        }
    }

    /// With something else than what is written pressed, that is done, and what
    /// is pressed may be called something else for it.
    pub(super) fn wrote(&mut self, act: Act) -> Act {
        let of_text = matches!(act, Act::AddText | Act::Write | Act::TextSize(_) | Act::TextLook(_) | Act::TextColour(_) | Act::TextFade(_) | Act::Title(_) | Act::TitleCorner(_));
        let (Some(_), Some(now), false) = (self.writing, self.block(Sort::Texts), of_text) else { return act };
        let on_lane = match act {
            Act::Block(Sort::Texts, k) | Act::BlockEnd(Sort::Texts, k, _) => Some(k as usize),
            _ => None,
        };
        if on_lane == Some(now) {
            return act;
        }
        let gone = self.text().is_some_and(|t| t.is_blank());
        self.end_writing();
        let less = |k: u8| if gone && k as usize > now { k - 1 } else { k };
        match act {
            Act::Block(Sort::Texts, k) => Act::Block(Sort::Texts, less(k)),
            Act::BlockEnd(Sort::Texts, k, start) => Act::BlockEnd(Sort::Texts, less(k), start),
            _ => act,
        }
    }

    /// The text `k` is taken hold of, or its corner.
    pub(super) fn grab_title(&mut self, act: Act, r: Rect, x: f64, y: f64) -> Option<Hold> {
        let (Act::Title(k) | Act::TitleCorner(k)) = act else { return None };
        let (mut k, was) = (k as usize, self.block(Sort::Texts));
        let again = was == Some(k);
        if !again {
            let before = self.text().is_some_and(|t| t.is_blank()) && self.writing.is_some();
            self.end_writing();
            k -= usize::from(before && was.is_some_and(|was| was < k));
        }
        self.pick = Pick::Block(Sort::Texts, k);
        let text = self.text()?;
        let (mx, my) = (r.x as f64 + text.x * r.w as f64, r.y as f64 + text.y * r.h as f64);
        Some(match act {
            Act::Title(_) => Hold::Title { dx: mx - x, dy: my - y, x, y, moved: false, again },
            _ => Hold::TitleCorner { mx, my, far: (x - mx).hypot(y - my).max(1.0), size: text.size },
        })
    }
}

impl AppState {
    /// The pointer goes to `x`, `y` with a text, or its corner, on the picture
    /// at `r`.
    pub(super) fn title_motion(&mut self, hold: Hold, r: Rect, x: f64, y: f64) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        match hold {
            Hold::Title { dx, dy, x: x0, y: y0, moved, again } => {
                if !moved && (x - x0).hypot(y - y0) < DRAG_PX {
                    return;
                }
                p.hold = Some((Hold::Title { dx, dy, x: x0, y: y0, moved: true, again }, r));
                let share = |at: f64, from: u32, long: u32| {
                    let at = at - from as f64;
                    let middle = long as f64 / 2.0;
                    if (at - middle).abs() < MIDDLE_PX { 0.5 } else { (at / long.max(1) as f64).clamp(0.0, 1.0) }
                };
                let (to_x, to_y) = (share(x + dx, r.x, r.w), share(y + dy, r.y, r.h));
                p.change_text(|t| (t.x, t.y) = (to_x, to_y));
            }
            Hold::TitleCorner { mx, my, far, size } => {
                let to = size as f64 * (x - mx).hypot(y - my) / far;
                p.change_text(|t| t.size = (to.round() as u32).clamp(SIZES[0], SIZES[SIZES.len() - 1]));
            }
            _ => {}
        }
        self.dirty_xlip();
    }

    pub(super) fn text_act(&mut self, act: Act) {
        if act == Act::AddText {
            self.show_tab(Tab::Edit);
            self.xlip.panel.iter_mut().for_each(Panel::end_writing);
        }
        let Some(p) = self.xlip.panel.as_mut() else { return };
        match act {
            Act::AddText => {
                p.pick = Pick::Nothing;
                p.add_block(Sort::Texts, p.at, None);
                p.writing = p.block(Sort::Texts).map(|_| true);
            }
            Act::Write => p.writing = if p.writing.is_some() { None } else { Some(false) },
            Act::TextSize(up) => p.change_text(|t| t.size = stepped(&SIZES, Some(t.size), up).unwrap_or(SIZES[0])),
            Act::TextLook(k) => p.change_text(|t| t.look = k),
            Act::TextColour(k) => p.change_text(|t| t.colour = k),
            Act::TextFade(up) => p.change_text(|t| t.fade = stepped(&title::FADES, Some(t.fade), up).unwrap_or(0)),
            _ => {}
        }
        // It is worked on where it can be seen.
        self.pause();
    }

    /// The keys while something is written; true if it is.
    pub(super) fn writing_key(&mut self, key: &Key) -> bool {
        let more = self.keyboard.shift();
        let Some(p) = self.xlip.panel.as_mut() else { return false };
        let (Some(fresh), Some(_)) = (p.writing, p.text()) else { return false };
        // What is there first is only there to be written over.
        let add = |p: &mut Panel, new: &str| {
            p.change_text(|t| {
                if fresh {
                    t.text.clear();
                }
                if t.text.chars().count() + new.chars().count() <= LONGEST {
                    t.text.push_str(new);
                }
            });
            p.writing = Some(false);
        };
        match key {
            Key::Text(t) => add(p, t),
            Key::Enter if more => add(p, "\n"),
            Key::Backspace if !fresh => p.change_text(|t| {
                t.text.pop();
            }),
            Key::BackWord if !fresh => p.change_text(|t| {
                let left = t.text.trim_end();
                t.text = left.rfind(char::is_whitespace).map_or(String::new(), |at| left[..=at].into());
            }),
            Key::Backspace | Key::BackWord | Key::BackAll => {
                p.change_text(|t| t.text.clear());
                p.writing = Some(false);
            }
            Key::Enter | Key::Escape => p.end_writing(),
            Key::Undo | Key::Redo => {
                p.end_writing();
                return false;
            }
            _ => {}
        }
        true
    }
}

/// What `text` says, to be changed by a press.
pub fn field(page: &mut Page, p: &Panel, text: &Text, r: Rect) {
    let (written, writes) = (text.text.replace('\n', " "), p.writing.is_some());
    let shown = if writes { format!("{written}\u{2502}") } else { written };
    page.panel(r, if writes { N::field_tint() } else if page.over(Act::Write) { N::press_tint() } else { N::track() }, 8.0);
    // The end of it is where one writes.
    let mut end = shown.as_str();
    while page.fonts.measure(Family::Sans, end, 13.0, 0.0) > r.w - 16 {
        let Some((k, _)) = end.char_indices().nth(1) else { break };
        end = &end[k..];
    }
    page.text(Rect::new(r.x + 8, r.y, r.w - 12, r.h), if writes { end } else { &shown }, N::fg(), 13.0, HAlign::Left);
    page.hit(r, r, Act::Write);
}

pub fn colours(page: &mut Page, r: Rect, now: u8) {
    let each = r.w / COLOURS.len() as u32;
    for (k, [red, green, blue]) in COLOURS.into_iter().enumerate() {
        let act = Act::TextColour(k as u8);
        let cell = Rect::new(r.x + k as u32 * each, r.y, each, r.h);
        let dot = |d: u32| Rect::new(cell.x + (each.saturating_sub(d)) / 2, cell.y + (r.h - d) / 2, d, d);
        if k as u8 == now {
            page.panel(dot(22.min(each)), N::fg(), 11.0);
            page.panel(dot(18.min(each)), N::solid(N::bg()), 9.0);
        }
        let d = if page.over(act) { 16 } else { 14 };
        page.panel(dot(d.min(each)), [red, green, blue, 255], d as f32 / 2.0);
        page.hit(cell, cell, act);
    }
}

/// Around what is written on the picture at `r`: to be moved, and by a corner
/// made larger.
pub fn draw(page: &mut Page, p: &Panel, r: Rect) {
    if let Some((Hold::Title { moved: true, .. }, _)) = p.hold {
        // Where the middle is, once it is there.
        if let Some(text) = p.text() {
            let line = |on: bool| if on { N::accent() } else { [255, 255, 255, 60] };
            page.panel(Rect::new(r.x + r.w / 2, r.y, 1, r.h), line(text.x == 0.5), 0.0);
            page.panel(Rect::new(r.x, r.y + r.h / 2, r.w, 1), line(text.y == 0.5), 0.0);
        }
    }
    let boxes = p.title_boxes(r);
    // The last one is on top: it is the one that is hit.
    for (k, at) in boxes.into_iter().rev() {
        let (act, corner) = (Act::Title(k as u8), Act::TitleCorner(k as u8));
        let picked = p.block(Sort::Texts) == Some(k);
        if picked || page.over(act) || page.over(corner) {
            let color = if picked { N::accent() } else { [255, 255, 255, 150] };
            for side in [Rect::new(at.x, at.y, at.w, 1), Rect::new(at.x, at.bottom() - 1, at.w, 1), Rect::new(at.x, at.y, 1, at.h), Rect::new(at.right() - 1, at.y, 1, at.h)] {
                page.panel(side, color, 0.0);
            }
        }
        if picked && at.w > 24 {
            let d = if page.over(corner) { 14 } else { 10 };
            let knob = Rect::new((at.right() - d / 2).min(r.right() - d), (at.bottom() - d / 2).min(r.bottom() - d), d, d);
            page.panel(knob, N::fg(), d as f32 / 2.0);
            page.hit(Rect::new(knob.x.saturating_sub(5), knob.y.saturating_sub(5), d + 8, d + 8), r, corner);
        }
        page.hit(at, r, act);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, edit_of, hit, OF};
    use super::*;

    /// With one text, from 10 on, being written.
    fn writing() -> AppState {
        let mut app = app(1);
        let p = app.xlip.panel.as_mut().unwrap();
        (p.at, p.frame, p.frame_size) = (10.0, Some((Arc::new(vec![0xFF00_0000; 640 * 400]), (640, 400))), (640, 400));
        app.xlip_key(Key::Text("t".into()));
        app.xlip_act(Act::AddText);
        app
    }

    fn text(app: &AppState) -> Text {
        edit_of(app).texts[0].clone()
    }

    fn seen(app: &mut AppState) -> Vec<u32> {
        let p = app.xlip.panel.as_mut().unwrap();
        p.write_on();
        p.picture().unwrap().0.to_vec()
    }

    #[test]
    fn it_is_there_at_once_and_written_over_by_the_first_key() {
        let mut app = writing();
        assert_eq!((text(&app).from, text(&app).to, text(&app).text), (10.0, 13.0, "Text".to_string()));
        for key in ["n", "i", " ", "t"] {
            app.xlip_key(Key::Text(key.into()));
        }
        app.xlip_key(Key::Backspace);
        app.xlip_key(Key::Text("x".into()));
        assert_eq!(text(&app).text, "ni x");
        app.xlip_key(Key::Enter);
        // Keys are what they were again.
        app.xlip_key(Key::Text("e".into()));
        assert_eq!((text(&app).text.as_str(), app.xlip.panel.as_ref().unwrap().tab), ("ni x", Tab::Edit));
        // All that was written is one thing done, as is putting it there.
        app.xlip_key(Key::Undo);
        assert_eq!(text(&app).text, "Text");
        app.xlip_key(Key::Undo);
        assert!(edit_of(&app) == Edit::none(&OF));
    }

    #[test]
    fn one_with_nothing_in_it_is_gone_when_it_is_left() {
        for leave in [Key::Escape, Key::Enter] {
            let mut app = writing();
            app.xlip_key(Key::BackAll);
            assert_eq!(edit_of(&app).texts.len(), 1);
            app.xlip_key(leave);
            assert!(edit_of(&app).texts.is_empty() && app.xlip.panel.as_ref().unwrap().tab == Tab::Edit);
        }
    }

    #[test]
    fn it_is_seen_on_the_picture_while_it_is_there_and_not_where_the_frame_is_set() {
        let mut app = writing();
        let dark = vec![0xFF00_0000; 640 * 400];
        app.xlip_key(Key::Enter);
        assert!(seen(&mut app) != dark);
        for (at, there) in [(12.0, true), (14.0, false), (9.0, false)] {
            app.xlip.panel.as_mut().unwrap().at = at;
            assert_eq!(seen(&mut app) != dark, there, "{at}");
        }
        let p = app.xlip.panel.as_mut().unwrap();
        (p.at, p.pick) = (12.0, Pick::Frame);
        assert!(seen(&mut app) == dark);
        app.xlip.panel.as_mut().unwrap().pick = Pick::Nothing;
        assert!(seen(&mut app) != dark);
    }

    #[test]
    fn it_is_pulled_over_the_picture_and_larger_by_its_corner() {
        let mut app = writing();
        app.xlip_key(Key::Enter);
        let mut pull = |act: Act, dx: f64, dy: f64| {
            seen(&mut app);
            let on = hit(&app, act);
            let (x, y) = (on.area.x as f64 + on.area.w as f64 / 2.0, on.area.y as f64 + on.area.h as f64 / 2.0);
            app.xlip_press(on, x, y);
            app.xlip_motion(x + dx * on.track.w as f64, y + dy * on.track.h as f64);
            app.xlip_release();
            text(&app)
        };
        let near = |a: f64, b: f64| (a - b).abs() < 0.01;
        let to = pull(Act::Title(0), 0.2, -0.5);
        assert!(near(to.x, 0.7) && near(to.y, 0.3), "{to:?}");
        // Near the middle it is in the middle; past the side it is at it.
        let to = pull(Act::Title(0), -0.195, 2.0);
        assert_eq!((to.x, to.y), (0.5, 1.0));
        pull(Act::Title(0), 0.0, -0.4);
        let larger = pull(Act::TitleCorner(0), 0.1, 0.1);
        assert!(larger.size > to.size && larger.x == to.x, "{larger:?}");
        assert_eq!(pull(Act::TitleCorner(0), -0.02, 3.0).size, 28);
    }

    #[test]
    fn two_can_be_there_at_a_time_and_each_is_hit() {
        let mut app = writing();
        app.xlip_key(Key::Enter);
        app.xlip.panel.as_mut().unwrap().change_text(|t| t.y = 0.3);
        app.xlip_act(Act::AddText);
        app.xlip_key(Key::Enter);
        assert_eq!(edit_of(&app).texts.len(), 2);
        // Both have come by then.
        app.xlip.panel.as_mut().unwrap().at = 11.0;
        seen(&mut app);
        let (first, second) = (hit(&app, Act::Title(0)).area, hit(&app, Act::Title(1)).area);
        assert!(first.bottom() < second.y, "{first:?} {second:?}");
        let on = hit(&app, Act::Title(0));
        app.xlip_press(on, on.area.x as f64 + 2.0, on.area.y as f64 + 2.0);
        app.xlip_release();
        app.xlip_key(Key::Delete);
        assert_eq!(edit_of(&app).texts.iter().map(|t| t.y).collect::<Vec<_>>(), [0.8]);
    }
}
