//! Writing on the picture.

use std::sync::Arc;

use qxtui::core::Ui;
use qxtui::terminal::{Key, KeyEvent};
use qxtui::widgets::{Picker, PickerEvent};

use super::{Msg, Shots, Tool};
use crate::layers::Kind;
use crate::letters::{Script, families};
use crate::marks::{Mark, What, letters};
use crate::view::{Area, At};

/// What the usual font is called among the others.
pub const USUAL: &str = "The usual one";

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
        let Some(fonts) = self.fonts.as_ref().map(|fonts| fonts.face(&self.script)) else {
            self.said = Some(("There is no font to write with".into(), true));
            return;
        };
        let wide = self.width();
        let room = fonts.room("", letters(wide));
        let script = self.script.clone();
        let at = [at[0], at[1] - room[1] / 2.0];
        let what = What::Text { at, says: String::new(), room, script };
        self.history.begin();
        let is_other = self.others[Tool::Text as usize];
        let mark = Mark { what, color: self.lay_ink(), wide, is_other };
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

    /// How the chosen text is written, or the next one will be.
    pub fn script(&self) -> &Script {
        match self.mark().filter(|_| self.has_mark()).map(|mark| &mark.what) {
            Some(What::Text { script, .. }) => script,
            _ => &self.script,
        }
    }

    /// Has it be written in another way.
    pub fn rescript(&mut self, does: impl FnOnce(&mut Script)) {
        let mut script = self.script().clone();
        does(&mut script);
        self.script = script.clone();
        if let Some(Typing { nth, .. }) = self.typing {
            // it belongs to what is being written
            self.history.also(|doc| {
                if let Some(What::Text { script: own, .. }) =
                    doc.mark_mut(nth).map(|of| &mut of.what)
                {
                    *own = script;
                }
            });
            return self.measure(nth);
        }
        self.change(|mark| {
            if let What::Text { script: own, .. } = &mut mark.what {
                *own = script;
            }
        });
    }

    /// Has one of the fonts of this machine be chosen, as soon as it is known which there are.
    pub fn ask_font(&mut self, ui: &mut Ui<Self>) {
        match self.families.is_empty() {
            true => _ = ui.spawn(|_| Msg::Fonts(families().into())),
            false => self.pick_font(ui),
        }
    }

    pub fn pick_font(&mut self, ui: &mut Ui<Self>) {
        let now = self.script().font.clone();
        let mut names = vec![USUAL.to_owned()];
        names.extend(self.families.iter().cloned());
        let nth = now.and_then(|now| names.iter().position(|name| *name == now)).unwrap_or(0);
        let mut picker = Picker::new("Font", names).search(|says, names, shown| {
            let says = says.to_lowercase();
            let has = |name: &String| {
                let name = name.to_lowercase();
                says.split_whitespace().all(|part| name.contains(part))
            };
            let those = names.iter().enumerate().filter(|(_, name)| has(name));
            shown.extend(those.map(|(nth, _)| nth as u32));
        });
        picker.set_cursor(nth);
        let (picker, of) = (ui.open(picker), Arc::clone(&self.families));
        ui.on(picker, move |event| match event {
            PickerEvent::Picked { item, .. } => {
                Some(Msg::Font(item.checked_sub(1).map(|nth| of[nth].clone())))
            }
            _ => None,
        });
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
        let What::Text { at, says, script, .. } = &mark.what else { return None };
        let caret = self.fonts.as_ref()?.face(script).caret(says, typing.caret, letters(mark.wide));
        Some(caret.map(|end| [at[0] + end[0], at[1] + end[1]]))
    }
}
