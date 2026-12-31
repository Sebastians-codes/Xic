//! The row in which words to look for are typed, and how far along the found places one is.

use qxtui::Point;
use qxtui::core::canvas::{Canvas, Part, PartState};
use qxtui::core::theme::ThemeRole;
use qxtui::render::{TextStyle, width};
use qxtui::terminal::{Key, KeyEvent};
use qxtui::widgets::line_edit::{Edit, LineEdit};

/// More places than this aren't counted: nobody walks through them.
pub const MOST: usize = 10_000;

#[derive(Debug, Default)]
pub struct Find {
    edit: LineEdit,
    /// The columns the words had when they were last painted.
    room: i32,
}

/// What a key in the field came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Typed {
    /// Something to look for, another one than before.
    Words,
    /// To the place so many further on.
    Go(isize),
    /// The clipboard's text is wanted.
    Paste,
    /// This goes to the clipboard, and the words are others now.
    Cut(String),
    Close,
    /// Nothing but how the field looks.
    Used,
    /// Not the field's key.
    Ignored,
}

impl Find {
    pub fn words(&self) -> &str {
        self.edit.text()
    }

    pub fn select_all(&mut self) {
        self.edit.select_all();
    }

    pub fn selected_text(&self) -> Option<&str> {
        self.edit.selected_text()
    }

    /// Whether it changed the words.
    pub fn insert(&mut self, text: &str) -> bool {
        self.edit.insert(text) == Edit::Changed
    }

    pub fn key(&mut self, key: &KeyEvent) -> Typed {
        match key.key {
            Key::Escape => return Typed::Close,
            Key::Enter | Key::Down if !key.shift && !key.ctrl && !key.alt => return Typed::Go(1),
            Key::Up => return Typed::Go(-1),
            Key::Enter if key.shift => return Typed::Go(-1),
            Key::Char if key.is_ctrl('f') => {
                self.edit.select_all();
                return Typed::Used;
            }
            // the content's
            Key::PageUp | Key::PageDown => return Typed::Ignored,
            _ => {}
        }
        match self.edit.key(key, self.room.max(1)) {
            Edit::Ignored => Typed::Ignored,
            Edit::Used | Edit::Moved | Edit::Submit => Typed::Used,
            Edit::Changed => Typed::Words,
            Edit::Paste => Typed::Paste,
            Edit::Cut(text) => Typed::Cut(text),
        }
    }

    /// A press on the field, at a point of the widget.
    pub fn press(&mut self, at: Point) {
        let index = self.edit.index_at(at.x - WORDS, 0, self.room.max(1));
        self.edit.move_to(index, false);
    }

    /// Paints it over the whole row `y`. `found` says which place one is at and how many there
    /// are; `None` while they are being looked for.
    pub fn paint(&mut self, canvas: &mut Canvas<'_>, y: i32, found: Option<(usize, usize)>) {
        let wide = canvas.width();
        let ground = canvas.color(ThemeRole::Field);
        let area = qxtui::Rect::new(0, y, wide, 1);
        canvas.part(Part::Field(ground), area, PartState::default());
        canvas.fill_rect(area, ground);
        let plain = TextStyle { fg: canvas.color(ThemeRole::Text), bg: ground, bold: false };
        let dim = TextStyle { fg: canvas.color(ThemeRole::Dim), ..plain };
        canvas.text(1, y, "/", dim);

        let said = match found {
            _ if self.words().is_empty() => String::new(),
            None => "…".to_owned(),
            Some((_, 0)) => "not found".to_owned(),
            Some((at, MOST)) => format!("{at} of more than {MOST}"),
            Some((at, of)) => format!("{at} of {of}"),
        };
        let missing = matches!(found, Some((_, 0)));
        let fg = if missing { canvas.color(ThemeRole::Warning) } else { dim.fg };
        let mut right = wide - 1;
        if WORDS + 8 + width::of_text(&said) < right {
            right -= canvas.text_right(y, &said, TextStyle { fg, ..plain }, 1) + 2;
        }
        self.room = (right - WORDS).max(1);
        let first = self.edit.scroll_to_cursor(self.room);
        let (text, cursor) = (self.edit.text(), self.edit.cursor());
        let mut canvas = canvas.clipped(qxtui::Rect::new(WORDS, y, self.room, 1));
        canvas.text(WORDS, y, &text[first..], plain);
        if let Some(selected) = self.edit.selection() {
            let from = selected.start.max(first);
            let accent = canvas.color(ThemeRole::Accent);
            let style = TextStyle { fg: canvas.ink_on(accent), bg: accent, bold: false };
            let x = WORDS + self.edit.columns(first..from);
            canvas.text(x, y, &text[from..selected.end.max(from)], style);
        }
        let title = canvas.color(ThemeRole::Title);
        let style = TextStyle { fg: canvas.ink_on(title), bg: title, bold: true };
        let under = if cursor < text.len() { &text[cursor..self.edit.next(cursor)] } else { " " };
        canvas.text(WORDS + self.edit.columns(first..cursor), y, under, style);
    }
}

/// The column the words begin in.
const WORDS: i32 = 3;

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(find: &mut Find, text: &str) {
        for c in text.chars() {
            assert_eq!(find.key(&KeyEvent::of_char(c)), Typed::Words);
        }
    }

    #[test]
    fn what_is_typed_is_looked_for_and_the_other_keys_walk() {
        let mut find = Find::default();
        // what closes or walks elsewhere is only a letter here
        typed(&mut find, "q j");
        assert_eq!(find.words(), "q j");
        let shift = |key| KeyEvent { shift: true, ..KeyEvent::of(key) };
        assert_eq!(find.key(&KeyEvent::of(Key::Enter)), Typed::Go(1));
        assert_eq!(find.key(&KeyEvent::of(Key::Down)), Typed::Go(1));
        assert_eq!(find.key(&shift(Key::Enter)), Typed::Go(-1));
        assert_eq!(find.key(&KeyEvent::of(Key::Up)), Typed::Go(-1));
        assert_eq!(find.key(&KeyEvent::of(Key::PageDown)), Typed::Ignored);
        assert_eq!(find.key(&KeyEvent::of(Key::Backspace)), Typed::Words);
        assert_eq!(find.words(), "q ");
        assert_eq!(find.key(&KeyEvent::of(Key::Escape)), Typed::Close);
    }
}
