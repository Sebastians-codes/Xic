//! What can be done with the chosen copy, as words below it, and what is asked there.

use qxtui::core::canvas::Canvas;
use qxtui::core::theme::Theme;
use qxtui::render::{TextStyle, width};

use super::{Copies, Question};
use crate::words::count;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Take,
    /// Opens a picture to be drawn on.
    Edit,
    Forget,
    ForgetAll,
    Yes,
    No,
    Close,
}

/// The words as they were painted, so that one can click them.
#[derive(Default)]
pub struct Foot {
    /// From which column to which.
    laid: Vec<([i32; 2], Act)>,
}

impl Foot {
    pub fn at(&self, x: i32) -> Option<Act> {
        self.laid.iter().find(|([from, to], _)| (*from..*to).contains(&x)).map(|(_, act)| *act)
    }

    /// What can be done with such a copy, each where there is room for all before it. `on` is the one the
    /// pointer is at.
    pub fn paint(
        &mut self,
        app: &Copies,
        canvas: &mut Canvas<'_>,
        [mut x, y, end]: [i32; 3],
        on: Option<Act>,
    ) {
        self.laid.clear();
        let theme: &Theme = canvas.theme();
        let ink = |fg| TextStyle { fg, bg: theme.panel_bg, bold: false };
        let words: Vec<(&str, &str, Act)> = match app.question {
            Some(Question::ForgetAll) => {
                let all = count(app.shelf.items().len(), "copy", "copies");
                x += canvas.text(x, y, &format!("Forget all {all}?"), ink(theme.warning)) + 3;
                vec![("Enter", "yes", Act::Yes), ("Esc", "no", Act::No)]
            }
            None => {
                let edit = app.can_edit().then_some(("Ctrl E", "edit", Act::Edit));
                let forget =
                    [("Del", "forget", Act::Forget), ("Shift Del", "forget all", Act::ForgetAll)];
                let take = ("Enter", "copy again", Act::Take);
                [take].into_iter().chain(edit).chain(forget).collect()
            }
        };
        for (key, does, act) in words {
            let wide = width::of_text(key) + 1 + width::of_text(does);
            if x + wide > end {
                break;
            }
            let lit = on == Some(act);
            // what can be done is there to be read, and not to be looked at
            let [key_ink, does_ink] =
                if lit { [theme.accent, theme.text] } else { [theme.text, theme.dim] };
            canvas.text(x, y, key, ink(key_ink));
            canvas.text(x + wide - width::of_text(does), y, does, ink(does_ink));
            self.laid.push(([x, x + wide], act));
            x += wide + 3;
        }
    }
}
