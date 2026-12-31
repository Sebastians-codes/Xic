//! The line at the bottom: what the folder holds and what is being done and, at the right, what
//! is known of the file under the cursor.

use qxtui::Color;
use qxtui::core::canvas::Canvas;
use qxtui::core::{Styled, View, Widget};
use qxtui::render::width;

use super::Files;
use super::paint::ink;

#[derive(Default)]
pub struct StatusLine {
    pub said: String,
    /// What matters most first: the others give way where the window is narrow.
    pub details: Vec<String>,
}

impl Styled for StatusLine {}

impl Widget<Files> for StatusLine {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Files>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        canvas.fill(Color::DEFAULT);
        let end = canvas.width() - 1;
        let used = canvas.text_fit(0, 0, end, &self.said, ink(theme.text, Color::DEFAULT));
        let fitting = (1..=self.details.len()).rev().map(|n| self.details[..n].join(" · "));
        let mut fitting = fitting.map(|said| (end - width::of_text(&said), said));
        if let Some((x, said)) = fitting.find(|&(x, _)| x >= used + 3) {
            canvas.text(x, 0, &said, ink(theme.dim, Color::DEFAULT));
        }
    }
}
