//! Writing on the picture.

use qxtui::terminal::{Key, KeyEvent};

use super::{Shots, Tool};
use crate::layers::Kind;
use crate::marks::{Mark, What, letters};
use crate::view::{Area, At};

/// The text that is written right now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Typing {
    pub nth: usize,
    /// Before which of its letters the next one goes.
    pub caret: usize,
}

/// Where the `nth` letter of a text begins.
fn place(says: &str, nth: usize) -> usize {
    says.char_indices().nth(nth).map_or(says.len(), |(at, _)| at)
}

impl Shots {
    /// A new text, its first line at a place.
    pub fn write_at(&mut self, at: At) {
        let Some(fonts) = &self.fonts else {
            self.said = Some(("There is no font to write with".into(), true));
            return;
        };
        let wide = self.width();
        let room = fonts.room("", letters(wide));
        let what = What::Text { at: [at[0], at[1] - room[1] / 2.0], says: String::new(), room };
        self.history.begin();
        let is_other = self.others[Tool::Text as usize];
        let mark = Mark { what, color: self.ink(), wide, is_other };
        let nth = self.history.now.push(Kind::Mark(mark), self.chosen);
        (self.chosen, self.typing) = (Some(nth), Some(Typing { nth, caret: 0 }));
    }

    /// Goes on with one that is there.
    pub fn write_on(&mut self, nth: usize) {
        if let Some(What::Text { says, .. }) = self.history.now.mark(nth).map(|mark| &mark.what) {
            self.typing = Some(Typing { nth, caret: says.chars().count() });
            self.history.begin();
        }
    }

    /// It is written. One without a letter is gone again.
    pub fn write_out(&mut self) {
        let Some(Typing { nth, .. }) = self.typing.take() else { return };
        if self.history.now.mark(nth).is_some_and(|mark| mark.is_slip(0.0)) {
            self.history.now.layers.remove(nth);
            self.chosen = None;
        }
        self.history.settle();
    }

    pub fn write(&mut self, text: &str) {
        let Some(typing) = self.typing else { return };
        let text: String =
            text.replace("\r\n", "\n").chars().filter(|c| *c == '\n' || !c.is_control()).collect();
        let long = text.chars().count();
        self.rewrite(typing.caret + long, |says, at| says.insert_str(at, &text));
    }

    /// Changes what is written at the caret, which is then before the letter `caret`.
    fn rewrite(&mut self, caret: usize, does: impl FnOnce(&mut String, usize)) {
        let Some(typing) = &mut self.typing else { return };
        let (nth, before) = (typing.nth, typing.caret);
        typing.caret = caret;
        if let Some(What::Text { says, .. }) =
            self.history.now.mark_mut(nth).map(|mark| &mut mark.what)
        {
            let at = place(says, before);
            does(says, at);
        }
        self.measure(nth);
    }

    fn written(&self) -> &str {
        let mark = self.typing.and_then(|typing| self.history.now.mark(typing.nth));
        match mark.map(|mark| &mark.what) {
            Some(What::Text { says, .. }) => says,
            _ => "",
        }
    }

    pub fn type_key(&mut self, key: &KeyEvent) -> bool {
        let Some(Typing { caret, .. }) = self.typing else { return false };
        let says: Vec<char> = self.written().chars().collect();
        let head = says[..caret].iter().rposition(|c| *c == '\n').map_or(0, |at| at + 1);
        let foot =
            says[caret..].iter().position(|c| *c == '\n').map_or(says.len(), |at| caret + at);
        let go = match key.key {
            Key::Enter if key.shift || key.alt => {
                self.write("\n");
                return true;
            }
            Key::Enter | Key::Escape => {
                self.write_out();
                return true;
            }
            Key::Backspace => {
                if caret > 0 {
                    self.rewrite(caret - 1, |says, at| {
                        if let Some(last) = says[..at].chars().next_back() {
                            says.remove(at - last.len_utf8());
                        }
                    });
                }
                return true;
            }
            Key::Delete => {
                if caret < says.len() {
                    self.rewrite(caret, |says, at| _ = says.remove(at));
                }
                return true;
            }
            Key::Left => caret.saturating_sub(1),
            Key::Right => (caret + 1).min(says.len()),
            Key::Home => head,
            Key::End => foot,
            // to the same letter of the line above or below
            Key::Up if head > 0 => {
                let above = says[..head - 1].iter().rposition(|c| *c == '\n');
                (above.map_or(0, |at| at + 1) + caret - head).min(head - 1)
            }
            Key::Down if foot < says.len() => {
                let next = says[foot + 1..].iter().position(|c| *c == '\n');
                (foot + 1 + caret - head).min(next.map_or(says.len(), |at| foot + 1 + at))
            }
            Key::Up | Key::Down => caret,
            Key::Space => {
                self.write(" ");
                return true;
            }
            Key::Char if !key.ctrl && !key.alt => {
                self.write(key.ch.encode_utf8(&mut [0; 4]));
                return true;
            }
            _ => return false,
        };
        if let Some(typing) = &mut self.typing {
            typing.caret = go;
        }
        true
    }

    /// Where the caret stands in the picture.
    pub fn caret(&self) -> Option<Area> {
        let typing = self.typing?;
        let mark = self.history.now.mark(typing.nth)?;
        let What::Text { at, says, .. } = &mark.what else { return None };
        let caret = self.fonts.as_ref()?.caret(says, typing.caret, letters(mark.wide));
        Some(caret.map(|end| [at[0] + end[0], at[1] + end[1]]))
    }
}
