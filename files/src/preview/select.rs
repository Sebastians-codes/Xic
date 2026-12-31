//! Text picked out with the pointer: what every kind of text does alike, whatever a place in it
//! is there.

use std::ops::Range;

use qxtui::core::canvas::Canvas;
use qxtui::render::{TextStyle, grapheme, width};

/// From where selecting began to where it is.
#[derive(Debug)]
pub struct Selection<P> {
    /// The same place twice after a click, for one with shift to go on from.
    ends: Option<(P, P)>,
    held: bool,
}

impl<P> Default for Selection<P> {
    fn default() -> Self {
        Self { ends: None, held: false }
    }
}

impl<P: Copy + Ord> Selection<P> {
    /// What is selected, if that is anything.
    pub fn range(&self) -> Option<Range<P>> {
        let (from, to) = self.ends?;
        (from != to).then(|| from.min(to)..from.max(to))
    }

    pub fn set(&mut self, all: Range<P>) {
        (self.ends, self.held) = (Some((all.start, all.end)), false);
    }

    /// Selects the word that two clicks are on, unless the second selected something itself:
    /// it had shift with it, or the pointer moved.
    pub fn set_word(&mut self, word: Range<P>) {
        if self.range().is_none() {
            self.set(word);
        }
    }

    /// Lets go of it. Whether there was one.
    pub fn clear(&mut self) -> bool {
        let was = self.range().is_some();
        (self.ends, self.held) = (None, false);
        was
    }

    /// Whether the button that selects is down.
    pub fn is_held(&self) -> bool {
        self.held
    }

    /// The button goes down at a place: another selection begins there, or the one there is
    /// goes on to there.
    pub fn press(&mut self, at: P, goes_on: bool) {
        let from = self.ends.filter(|_| goes_on).map_or(at, |(from, _)| from);
        (self.ends, self.held) = (Some((from, at)), true);
    }

    pub fn drag(&mut self, to: P) {
        if let Some((_, end)) = &mut self.ends {
            *end = to;
        }
    }

    /// The text has its places elsewhere now.
    pub fn carry(&mut self, to: impl Fn(P) -> P) {
        self.ends = self.ends.map(|(from, at)| (to(from), to(at)));
    }

    /// The button is let go. Whether it selected something; it was a click otherwise.
    pub fn release(&mut self) -> bool {
        self.held = false;
        self.range().is_some()
    }
}

/// How selected text looks: as in a text field, on a ground of its own. A tint of the ground it
/// has would be lost where a window can be seen through.
pub fn picked(canvas: &Canvas<'_>, plain: TextStyle) -> TextStyle {
    let ground = canvas.theme().accent;
    TextStyle { fg: canvas.ink_on(ground), bg: ground, ..plain }
}

/// The word around a byte of a text; none between two.
pub fn word_at(text: &str, byte: usize) -> Option<Range<usize>> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let start = text[..byte].trim_end_matches(is_word).len();
    let end = text.len() - text[byte..].trim_start_matches(is_word).len();
    (start < end).then_some(start..end)
}

/// The byte of the character that is seen in a column of a text; none past its end.
pub fn byte_at(text: &str, column: i32) -> Option<usize> {
    let (mut byte, mut used) = (0, 0);
    while byte < text.len() {
        let len = grapheme::first(&text[byte..]).max(1);
        used += width::of_text(&text[byte..byte + len]);
        if used > column {
            return Some(byte);
        }
        byte += len;
    }
    None
}

#[cfg(test)]
mod tests {
    use qxtui::Rect;
    use qxtui::core::theme::Theme;
    use qxtui::render::CellBuffer;

    use super::*;

    #[test]
    fn it_begins_goes_on_and_is_let_go() {
        let mut selection = Selection::default();
        selection.press(5, false);
        assert!(selection.is_held() && selection.range().is_none());
        selection.drag(2);
        assert_eq!(selection.range(), Some(2..5));
        assert!(selection.release() && !selection.is_held());
        // with shift from where it began
        selection.press(9, true);
        assert!(selection.release());
        assert_eq!(selection.range(), Some(5..9));
        // and after a click from there
        selection.press(7, false);
        assert!(!selection.release() && selection.range().is_none());
        selection.press(4, true);
        assert!(selection.release());
        assert_eq!(selection.range(), Some(4..7));
        selection.press(7, false);
        assert!(!selection.release() && !selection.clear());
        selection.set_word(1..3);
        // a second click that selected something isn't one of two
        selection.set_word(5..6);
        assert_eq!(selection.range(), Some(1..3));
        assert!(selection.clear() && selection.range().is_none());
    }

    #[test]
    fn words_and_columns_are_found_whatever_their_letters() {
        assert_eq!(word_at("a größe_2 b", 6), Some(2..11));
        assert_eq!((word_at("a  b", 2), word_at("", 0)), (None, None));
        assert_eq!([0, 1, 2, 3].map(|at| byte_at("é世x", at)), [0, 2, 2, 5].map(Some));
        assert_eq!((byte_at("ab", 2), byte_at("", 0), byte_at("ab", -3)), (None, None, Some(0)));
    }

    #[test]
    fn it_stands_out_and_can_be_read_in_every_theme() {
        for theme in [Theme::very_vague(), Theme::NIGHT, Theme::NIGHT_RGB, Theme::MONO] {
            let mut buffer = CellBuffer::new(1, 1);
            let whole = Rect::new(0, 0, 1, 1);
            let canvas = Canvas::new(&mut buffer, whole, whole, &theme);
            let plain = TextStyle { fg: theme.text, bg: theme.panel_bg, bold: true };
            let TextStyle { fg, bg, bold } = picked(&canvas, plain);
            assert!(bold && !bg.is_default());
            let light = |color: qxtui::Color| color.to_rgb().luma();
            assert!((light(bg) - light(fg)).abs() > 100, "{:?} on {:?}", fg, bg);
            // the terminal's own ground is dark in all of them
            let under = if plain.bg.is_default() { 0x12 } else { light(plain.bg) };
            assert!((light(bg) - under).abs() > 100, "{bg:?}");
        }
    }
}
