//! What can be done with a program, in a line that unfolds where one looks: right below its row,
//! beside its hill on the field, or below its name on its page. What is asked then, and what came of
//! it, is said in the same line.

use std::ops::Range;

use qxtui::core::canvas::Canvas;
use qxtui::core::{App, Toast, ToastKind, Ui};
use qxtui::render::drawing::Units;
use qxtui::render::{Anchor, TextStyle, width};
use qxtui::terminal::{Key, KeyEvent};
use qxtui::{Color, Point};

use super::glide::{between, go, quick};
use super::list::Row;
use super::page::Kind;
use super::sketch::{At, Sketch};
use super::{Msg, Pulse};

/// Seconds in which one goes, and the next one comes.
const TURN: f32 = 0.09;
/// Seconds for which it is seen what came of something.
const SAID: f64 = 4.0;
/// Columns between two answers.
const APART: i32 = 3;

/// Where it unfolds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum On {
    #[default]
    Row,
    Field,
    Page,
}

enum What {
    /// All that can be done.
    Menu,
    /// Something has to be known first.
    Question,
    /// What came of it, until so late.
    Said(f64, ToastKind),
}

pub struct Answer {
    words: &'static str,
    /// The key that gives it: a letter of the words, which stands out.
    pub key: char,
    msg: Msg,
}

impl Answer {
    pub fn new(words: &'static str, key: char, msg: Msg) -> Self {
        Self { words, key, msg }
    }

    /// Where its key is in the words.
    fn letter(&self) -> Range<usize> {
        self.words.find(self.key).map_or(0..0, |at| at..at + self.key.len_utf8())
    }
}

pub struct Offer {
    of: Row,
    on: On,
    what: What,
    /// What stands before the answers.
    lead: &'static str,
    answers: Vec<Answer>,
    /// What there is to know beside them.
    words: String,
    /// The answer that has the light.
    at: usize,
}

/// Where its parts stand, in columns from its beginning and rows from its first.
#[derive(Default)]
pub struct Laid {
    answers: Vec<(i32, [i32; 2])>,
    words: Vec<(i32, i32, String)>,
    pub rows: usize,
}

impl Laid {
    /// The answer at a place.
    pub fn answer(&self, at: Point) -> Option<usize> {
        let is_on =
            |(row, [from, to]): &(i32, [i32; 2])| *row == at.y && (*from..*to).contains(&at.x);
        self.answers.iter().position(is_on)
    }

    /// The columns it takes.
    pub fn wide(&self) -> i32 {
        let answers = self.answers.iter().map(|(_, [_, to])| *to);
        let words = self.words.iter().map(|(_, from, words)| from + width::of_text(words));
        answers.chain(words).max().unwrap_or(0)
    }

    pub fn answers(&self) -> impl Iterator<Item = (i32, [i32; 2])> {
        self.answers.iter().copied()
    }
}

/// Words in lines of at most so many columns, the first of which has fewer.
fn wrap(words: &str, first: i32, wide: i32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in words.split_whitespace() {
        let room = if lines.is_empty() { first } else { wide };
        let gap = if line.is_empty() { "" } else { " " };
        if width::of_text(&line) + width::of_text(gap) + width::of_text(word) <= room {
            line = line + gap + word;
        } else {
            lines.push(std::mem::replace(&mut line, word.to_owned()));
        }
    }
    lines.push(line);
    lines
}

impl Offer {
    fn new(of: Row, on: On, what: What) -> Self {
        let (answers, words) = (Vec::new(), String::new());
        Self { of, on, what, lead: "", answers, words, at: 0 }
    }

    /// Where all of it stands in so many columns.
    fn lay(&self, wide: i32) -> Laid {
        let mut laid = Laid::default();
        let (mut x, mut row) = (0, 0);
        if !self.lead.is_empty() {
            x += width::of_text(self.lead) + APART;
        }
        for answer in &self.answers {
            let long = width::of_text(answer.words);
            if x + long > wide && x > 0 {
                (x, row) = (0, row + 1);
            }
            laid.answers.push((row, [x, x + long]));
            x += long + APART;
        }
        if !self.words.is_empty() {
            // all in one piece if that is possible
            let whole = x == 0 || x + width::of_text(&self.words) <= wide;
            let first = if whole { wide - x } else { 0 };
            for (nth, line) in wrap(&self.words, first, wide).into_iter().enumerate() {
                let from = if nth == 0 { x } else { 0 };
                if !line.is_empty() {
                    laid.words.push((row + nth as i32, from, line));
                }
            }
        }
        let last = laid.words.last().map_or(row, |(row, ..)| *row);
        laid.rows = last as usize + 1;
        laid
    }

    /// Writes one row of it, which may be between two of cells. `lit` is the answer with the
    /// light, `seen` how much of it all is there.
    fn write(
        &self,
        canvas: &mut Canvas<'_>,
        (laid, row): (&Laid, i32),
        [x, y]: At,
        (lit, seen): (Option<usize>, f32),
        bg: Color,
    ) {
        let theme = canvas.theme();
        let ground = theme.overlay_ground();
        let ink = |fg: Color, bold| TextStyle { fg: fg.faded(ground, 1.0 - seen), bg, bold };
        let mut put = |at: i32, text: &str, style: TextStyle| {
            let at = [x + at as f32, y];
            if text.is_empty() {
            } else if at.iter().all(|at| (at - at.round()).abs() < 0.02) {
                canvas.text(at[0].round() as i32, at[1].round() as i32, text, style);
            } else {
                canvas.free_text(at, text, style, Anchor::Start);
            }
        };
        if row == 0 {
            put(0, self.lead, ink(theme.text, false));
        }
        for (nth, (answer, (on, [from, _]))) in self.answers.iter().zip(&laid.answers).enumerate() {
            if *on != row {
                continue;
            }
            let lit = lit == Some(nth);
            let (word, key) = match lit {
                true => (theme.accent, theme.accent),
                false => (theme.dim, theme.text),
            };
            let (letter, mut at) = (answer.letter(), *from);
            let (start, end) = (letter.start, letter.end);
            for (part, fg, bold) in [
                (&answer.words[..start], word, false),
                (&answer.words[start..end], key, false),
                (&answer.words[end..], word, false),
            ] {
                put(at, part, ink(fg, bold));
                at += width::of_text(part);
            }
        }
        let fg = match self.what {
            What::Said(_, ToastKind::Warning | ToastKind::Error) => theme.warning,
            What::Said(..) => theme.text,
            _ => theme.dim,
        };
        for (_, from, words) in laid.words.iter().filter(|(on, ..)| *on == row) {
            put(*from, words, ink(fg, false));
        }
    }
}

/// The one that is there, and the one that is to come in its place.
#[derive(Default)]
pub struct Offers {
    shown: Option<Offer>,
    next: Option<Offer>,
    goes: bool,
    /// Where the last one was wanted: what comes of it is said there too.
    place: On,
    /// How much of it is seen, 0 to 1, and how much of what always stands on a page.
    lit: f32,
    idle: f32,
    /// Where its parts are, and the light between two columns of a row.
    laid: Laid,
    beam: Option<(i32, [f32; 2])>,
    moving: bool,
    pub pixel: f32,
}

impl Offers {
    /// The one that hears the keys.
    fn current(&self) -> Option<&Offer> {
        self.next.as_ref().or(self.shown.as_ref().filter(|_| !self.goes))
    }

    fn current_mut(&mut self) -> Option<&mut Offer> {
        self.next.as_mut().or(self.shown.as_mut().filter(|_| !self.goes))
    }

    pub fn leave(&mut self) {
        (self.next, self.goes) = (None, self.shown.is_some());
    }

    /// The row it hangs below, and how many it takes.
    pub fn below(&self) -> Option<(&Row, usize)> {
        Some((self.on(On::Row)?, self.laid.rows))
    }

    pub fn is_on(&self, on: On) -> bool {
        self.on(on).is_some()
    }

    /// The one that is there, if it is in that place: what it is of.
    pub fn on(&self, on: On) -> Option<&Row> {
        self.shown.as_ref().filter(|shown| shown.on == on).map(|shown| &shown.of)
    }

    /// How much of it is seen, 0 to 1.
    pub fn seen(&self) -> f32 {
        between(self.lit, 0.0, 1.0)
    }

    /// One is there, or is about to be.
    pub fn is_for(&self, on: On) -> bool {
        self.is_on(on) || self.next.as_ref().is_some_and(|next| next.on == on)
    }

    pub fn laid(&self) -> &Laid {
        &self.laid
    }

    pub fn is_moving(&self) -> bool {
        self.moving
    }

    /// Something that is another number when it looks otherwise.
    pub fn stamp(&self) -> usize {
        self.shown.as_ref().map_or(0, |shown| 1 + shown.at)
    }

    /// Finds where all of it stands in so many columns, and has the light go on.
    pub fn lay(&mut self, wide: i32, seconds: f32) {
        let Some(shown) = &self.shown else { return };
        self.laid = shown.lay(wide.max(1));
        let Some(&(row, to)) = self.laid.answers.get(shown.at) else {
            self.beam = None;
            return;
        };
        let to = to.map(|x| x as f32);
        // it comes up where it is wanted, and does not cross rows
        let (was, beam) = self.beam.get_or_insert((row, to));
        if *was != row {
            (*was, *beam) = (row, to);
        }
        let part = quick(seconds);
        self.moving |= go(&mut beam[0], to[0], part, 0.02) | go(&mut beam[1], to[1], part, 0.02);
    }

    /// The pointer is on an answer.
    pub fn point(&mut self, nth: usize) {
        if let Some(offer) = self.current_mut().filter(|offer| nth < offer.answers.len()) {
            offer.at = nth;
        }
    }

    /// Paints one row of it, at a place that may be between two rows of cells.
    pub fn paint(&self, canvas: &mut Canvas<'_>, row: usize, at: At, seen: f32, bg: Color) {
        let Some(shown) = &self.shown else { return };
        let seen = seen * if canvas.has_shapes() { self.seen() } else { 1.0 };
        let lit = (!shown.answers.is_empty()).then_some(shown.at);
        shown.write(canvas, (&self.laid, row as i32), at, (lit, seen), bg);
    }

    /// The light below the answer that is chosen, for the row at a place in units.
    pub fn shine(
        &self,
        sketch: &mut Sketch,
        row: usize,
        [x, y]: At,
        units: Units,
        ink: (Color, f32),
    ) {
        let Some((_, [from, to])) = self.beam.filter(|(on, _)| *on == row as i32) else { return };
        let ([from, to], foot) = ([from, to].map(|at| x + at * 2.0), y + units.row * 0.95);
        let (color, light) = (ink.0, ink.1 * self.seen());
        let place = [[from, y + units.row * 0.2], [to, foot]];
        sketch.pool(place, 2.0, (color, 0.22 * light), self.pixel);
        sketch.line([from, foot], [to, foot], 0.3, color, 0.9 * light);
    }
}

impl Pulse {
    /// The list knows first what is chosen: keys may come faster than it is painted.
    fn follow_list(&mut self, ui: &Ui<Self>) {
        let Some(list) = ui.get(self.parts.list) else { return };
        let chosen = list.chosen().map(|row| (row.load().clone(), row.process()));
        let (name, process) = chosen.map_or((None, None), |(name, pid)| (Some(name), pid));
        if (&name, process) != (&self.chosen, self.process) {
            (self.chosen, self.process) = (name, process);
            self.ask();
        }
    }

    /// The row that is chosen.
    fn row(&self) -> Option<Row> {
        let (name, process) = self.who()?;
        Some(process.map_or(Row::Load(name.clone()), |pid| Row::Part(name, pid)))
    }

    /// Where somebody looks: at the page about it, else at its row.
    fn eye(&self) -> On {
        let paged = self.pages.wanted() == Some(Kind::About);
        self.offers.current().map_or(if paged { On::Page } else { On::Row }, |offer| offer.on)
    }

    fn put_offer(&mut self, offer: Offer) {
        self.offers.goes = false;
        // on the page all of it stood there already
        let same = offer.on == On::Page && matches!(offer.what, What::Menu);
        if same && self.offers.shown.is_none() {
            (self.offers.shown, self.offers.lit) = (Some(offer), self.offers.idle);
        } else {
            self.offers.next = Some(offer);
        }
    }

    /// All that can be done with what a row is of.
    fn menu(&self, row: Row, on: On) -> Offer {
        let (answers, words) = self.deeds(&row);
        let about = on != On::Page && self.pages.shown() != Some(Kind::About);
        let about = about.then(|| Answer::new("about it", 'i', Msg::Deed('i')));
        let answers = answers.into_iter().chain(about).collect();
        Offer { answers, words, ..Offer::new(row, on, What::Menu) }
    }

    /// Unfolds what can be done with the chosen program, or folds it if that is there. Without
    /// one it is the first.
    pub(super) fn unfold(&mut self, ui: &mut Ui<Self>, on: Option<On>) {
        self.follow_list(ui);
        if self.chosen.is_none()
            && let Some(name) = self.body.loads.first().map(|load| load.name.clone())
        {
            self.choose(ui, &name);
        }
        let Some(row) = self.row() else { return };
        let on = on.unwrap_or(self.eye());
        let is_there =
            |offer: &Offer| matches!(offer.what, What::Menu) && offer.of == row && offer.on == on;
        if self.offers.current().is_some_and(is_there) {
            return self.offers.leave();
        }
        self.offers.place = on;
        let menu = self.menu(row, on);
        if !menu.answers.is_empty() || !menu.words.is_empty() {
            self.put_offer(menu);
        }
    }

    /// Does that where somebody looks.
    pub(super) fn act(&mut self, ui: &mut Ui<Self>, what: char) {
        self.offers.place = self.eye();
        self.deed(ui, what);
    }

    /// Does what a key stands for to the chosen program, or asks first.
    pub(super) fn deed(&mut self, ui: &mut Ui<Self>, what: char) {
        self.follow_list(ui);
        if what == 'i' {
            return self.toggle(ui, Kind::About);
        }
        let Some(row) = self.row() else { return self.unfold(ui, None) };
        let done = match what {
            'x' => self.ask_end(row),
            'p' => self.pause(&row),
            'l' => self.ask_hold(row),
            _ => self.visit_window(row),
        };
        if let Err(text) = done {
            self.say(Toast { kind: ToastKind::Warning, text, ..Toast::default() });
        }
    }

    /// Something has to be known before it is done.
    pub(super) fn inquire(
        &mut self,
        of: Row,
        lead: &'static str,
        answers: Vec<Answer>,
        words: String,
    ) {
        let offer = Offer::new(of, self.offers.place, What::Question);
        self.put_offer(Offer { lead, answers, words, ..offer });
    }

    /// Says what came of something that was to be done with the chosen program.
    pub(super) fn say(&mut self, Toast { text, kind, .. }: Toast) {
        let Some(row) = self.row() else { return };
        let offer = Offer::new(row, self.offers.place, What::Said(self.now + SAID, kind));
        self.put_offer(Offer { words: text, ..offer });
    }

    /// Has one go and the next one come, a little in each frame.
    pub(super) fn turn_offer(&mut self, seconds: f32) {
        let (row, paged) = (self.row(), self.pages.wanted());
        let small = self.small;
        let now = self.now;
        let offers = &mut self.offers;
        let is_done = |offer: &Offer| {
            let late = matches!(offer.what, What::Said(until, _) if now > until);
            // it belongs to what is chosen, and to where that was
            let there = match offer.on {
                On::Row => true,
                On::Field => paged.is_none() && !small,
                On::Page => paged == Some(Kind::About),
            };
            late || !there || Some(&offer.of) != row.as_ref()
        };
        offers.next.take_if(|next| is_done(next));
        offers.goes |= offers.shown.as_ref().is_some_and(is_done);
        let step = seconds / TURN;
        let before = (offers.lit, offers.idle);
        if offers.goes || offers.next.is_some() {
            offers.lit = if offers.shown.is_some() { offers.lit - step } else { 0.0 };
            if offers.lit <= 0.0 {
                (offers.lit, offers.beam, offers.goes) = (0.0, None, false);
                offers.shown = offers.next.take();
            }
        } else if offers.shown.is_some() {
            offers.lit = (offers.lit + step).min(1.0);
        }
        let idle = if offers.is_on(On::Page) { 0.0 } else { (offers.idle + step).min(1.0) };
        offers.idle = idle;
        offers.moving = before != (offers.lit, offers.idle);
    }

    /// It has the first right to the keys. Answers whether one was for it.
    pub(super) fn answers(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        let Some(offer) = self.offers.current_mut() else { return false };
        if matches!(offer.what, What::Said(..)) {
            return false;
        }
        let (asks, count) = (matches!(offer.what, What::Question), offer.answers.len());
        match key.key {
            Key::Escape => self.offers.leave(),
            Key::Left | Key::BackTab if count > 0 => offer.at = (offer.at + count - 1) % count,
            Key::Right | Key::Tab if count > 0 => offer.at = (offer.at + 1) % count,
            Key::Enter => {
                let at = offer.at;
                self.answer(ui, at);
            }
            Key::Space if !asks => self.offers.leave(),
            Key::Char => {
                let nth = offer.answers.iter().position(|answer| answer.key == key.ch);
                match nth {
                    Some(nth) => self.answer(ui, nth),
                    // while something is asked nothing else is done by mistake
                    None if asks => {}
                    None => {
                        self.offers.leave();
                        return false;
                    }
                }
            }
            Key::Space => {}
            _ => {
                self.offers.leave();
                return false;
            }
        }
        true
    }

    pub(super) fn answer(&mut self, ui: &mut Ui<Self>, nth: usize) {
        let Some(offer) = self.offers.current_mut() else { return };
        let Some(answer) = offer.answers.get_mut(nth) else { return };
        let msg = std::mem::replace(&mut answer.msg, Msg::Nothing);
        offer.at = nth;
        self.offers.place = offer.on;
        // it is seen going out, and can't be given twice
        self.offers.leave();
        self.update(ui, msg);
    }

    /// What can be done with the program of a page stands there always, if nothing else does.
    /// Paints it, and answers where its parts are and what their keys do.
    pub(super) fn paint_idle(
        &self,
        canvas: &mut Canvas<'_>,
        [x, y]: [i32; 2],
        wide: i32,
        pointed: Option<Point>,
        seen: f32,
    ) -> Vec<(i32, [i32; 2], char)> {
        let Some(row) = self.row() else { return Vec::new() };
        let menu = self.menu(row, On::Page);
        let (laid, bg) = (menu.lay(wide), canvas.theme().panel_bg);
        let over = pointed.and_then(|at| laid.answer(Point::new(at.x - x, at.y - y)));
        let seen = seen * if canvas.has_shapes() { self.offers.idle } else { 1.0 };
        for row in 0..laid.rows.min(2) as i32 {
            let at = [x as f32, (y + row) as f32];
            menu.write(canvas, (&laid, row), at, (over, seen), bg);
        }
        let answers = laid.answers.iter().zip(&menu.answers);
        answers.map(|((row, across), answer)| (*row, *across, answer.key)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_takes_as_many_rows_as_it_needs_and_leaves_no_word_out() {
        let answers = || {
            let all = [("yes, end it", 'y'), ("force it", 'f')];
            all.map(|(words, key)| Answer::new(words, key, Msg::Nothing)).into()
        };
        let row = Row::Load("loud".into());
        let words = "both processes end, and what was not saved may be lost".to_owned();
        let of = Offer::new(row, On::Row, What::Question);
        let offer = Offer { lead: "end it?", answers: answers(), words, ..of };
        let wide = offer.lay(100);
        assert_eq!((wide.rows, &wide.answers[..]), (1, &[(0, [10, 21]), (0, [24, 32])][..]));
        assert_eq!((wide.words[0].0, wide.words[0].1), (0, 35));
        let narrow = offer.lay(40);
        assert_eq!((narrow.rows, narrow.words.len()), (3, 2), "the words have rows of their own");
        let told: Vec<&str> = narrow.words.iter().map(|(.., words)| &**words).collect();
        assert_eq!(told.join(" "), offer.words);
        let small = offer.lay(12);
        assert!(small.answers.iter().all(|(_, [from, to])| *from == 0 && *to <= 12));
        assert_eq!(small.answer(Point::new(3, 2)), Some(1));
        assert_eq!(small.answer(Point::new(3, 0)), None);
    }

    #[test]
    fn the_key_of_an_answer_is_a_letter_of_it() {
        let answer = Answer::new("hold back", 'l', Msg::Nothing);
        assert_eq!(&answer.words[answer.letter()], "l");
    }
}
