//! Finding a program: what is typed stands in the head of the list, where else `program` does.

use qxtui::Rect;
use qxtui::core::Cx;
use qxtui::core::canvas::Canvas;
use qxtui::render::drawing::Camera;
use qxtui::render::{TextStyle, width};
use qxtui::terminal::KeyEvent;
use qxtui::widgets::line_edit::{Edit, LineEdit};

use super::Pulse;
use super::head::MARGIN;
use super::list::{ListEvent, NAMES, cut};
use super::sketch::{Shelf, Sketch};

#[derive(Default)]
pub struct Find {
    edit: LineEdit,
    /// The letters go in here. Else they are commands again, and what was found stays.
    pub typing: bool,
    /// What the names are to have in them.
    low: String,
    marks: Sketch,
}

/// What a key came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Took {
    /// It is looked for something else now.
    Changed,
    Kept,
    /// It is for the list.
    Done,
}

impl Find {
    pub fn is_empty(&self) -> bool {
        self.low.is_empty()
    }

    pub fn finds(&self, name: &str) -> bool {
        name.to_lowercase().contains(&self.low)
    }

    /// A name in three: what stands before the letters that are looked for, these, and the rest.
    pub fn parts<'a>(&self, name: &'a str) -> [&'a str; 3] {
        let parts = || {
            // a few letters are longer in lower case: then it is not known where it is
            let low = Some(name.to_lowercase()).filter(|low| low.len() == name.len())?;
            let (before, rest) = name.split_at_checked(low.find(&self.low)?)?;
            let (found, after) = rest.split_at_checked(self.low.len())?;
            Some([before, found, after])
        };
        // with nothing typed yet no name is less than another
        parts().filter(|_| !self.is_empty()).unwrap_or(["", name, ""])
    }

    pub fn key(&mut self, cx: &mut Cx<'_, Pulse, ListEvent>, key: &KeyEvent, room: i32) -> Took {
        let edit = match self.edit.key(key, room) {
            Edit::Submit => return Took::Done,
            Edit::Ignored if key.ch < ' ' => return Took::Done,
            Edit::Paste => match cx.ui.read_clipboard() {
                Some(text) => self.edit.insert(&text),
                None => Edit::Used,
            },
            edit => edit,
        };
        if let Edit::Cut(text) = &edit {
            cx.ui.copy_silently(text);
        }
        self.edited()
    }

    pub fn paste(&mut self, text: &str) -> Took {
        self.edit.insert(text);
        self.edited()
    }

    fn edited(&mut self) -> Took {
        let low = self.edit.text().to_lowercase();
        let same = low == self.low;
        self.low = low;
        if same { Took::Kept } else { Took::Changed }
    }

    /// The caret goes to a column of the text.
    pub fn press(&mut self, column: i32, room: i32) {
        let index = self.edit.index_at(column, 0, room);
        self.edit.move_to(index, false);
        self.typing = true;
    }

    /// Before the column `end`; `found` of `all` have it in their names.
    pub fn paint(
        &mut self,
        app: &Pulse,
        canvas: &mut Canvas<'_>,
        end: i32,
        [found, all]: [usize; 2],
    ) {
        let (theme, units) = (canvas.theme(), canvas.units());
        let ink = |fg| TextStyle { fg, bg: theme.panel_bg, bold: false };
        canvas.text(MARGIN, 0, "/", ink(theme.accent));
        let told = format!("{found} of {all}");
        let text = self.edit.text();
        let room = room(end);
        if text.is_empty() {
            canvas.text(NAMES + i32::from(self.typing), 0, "find a program", ink(theme.dim));
        } else if width::of_text(text) + width::of_text(&told) + 2 < room {
            canvas.text(end - 1 - width::of_text(&told), 0, &told, ink(theme.dim));
        }
        let from = self.edit.scroll_to_cursor(room);
        let text = self.edit.text();
        let shown = cut(&text[from..], room);
        canvas.text(NAMES, 0, &shown, ink(theme.text));
        if let Some(chosen) = self.edit.selection().filter(|chosen| chosen.end > from) {
            let start = chosen.start.max(from);
            let x = NAMES + self.edit.columns(from..start);
            let words = cut(&text[start..chosen.end], room - (x - NAMES));
            let marked = TextStyle { fg: canvas.ink_on(theme.accent), ..ink(theme.accent) };
            canvas.text(x, 0, &words, TextStyle { bg: theme.accent, ..marked });
        }

        self.marks.begin(canvas);
        let caret = NAMES + self.edit.columns(from..self.edit.cursor());
        if self.marks.dots() {
            if self.typing {
                let on = self.edit.cursor()..self.edit.next(self.edit.cursor());
                let under = if on.is_empty() { " " } else { &text[on] };
                let ink = TextStyle { bg: theme.accent, ..ink(canvas.ink_on(theme.accent)) };
                canvas.text(caret, 0, under, ink);
            }
            return;
        }
        let across = [MARGIN, end].map(|x| units.of(x, 0)[0]);
        let light = if self.typing { 1.0 } else { 0.5 };
        self.marks.shelf(
            Shelf { across, foot: units.row * 0.92, high: units.row * 0.8 },
            theme.accent,
            light,
        );
        if self.typing {
            // it beats as the heart does
            let (x, felt) = (units.of(caret, 0)[0], app.heart.felt(app.time()));
            let (top, foot) = ([x, units.row * 0.16], [x, units.row * 0.82]);
            self.marks.line(top, foot, 0.34, theme.accent, 0.6 + 0.4 * felt);
        }
        let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
        let area = Rect::new(0, 0, canvas.width(), 1);
        canvas.drawing(area, self.marks.drawn(), still, theme.panel_bg);
    }
}

/// The columns there are for what is typed, before the column `end`.
pub fn room(end: i32) -> i32 {
    (end - NAMES - 1).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_cut_around_what_is_looked_for() {
        let mut find = Find::default();
        find.paste("CLA");
        assert!(find.finds("claude") && find.finds("xcLaw") && !find.finds("cal"));
        assert_eq!(find.parts("xcLaw"), ["x", "cLa", "w"]);
        // İ is longer in lower case, and letters may take more than a byte
        assert_eq!(find.parts("İcla"), ["", "İcla", ""]);
        assert_eq!(find.parts("é–cla"), ["é–", "cla", ""]);
        assert_eq!(Find::default().parts("é"), ["", "é", ""]);
    }
}
