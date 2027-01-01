//! What each key does, and the mouse. Most lines can be pressed as the key can.

use qxtui::Color;
use qxtui::core::theme::Theme;
use qxtui::render::width;

use super::super::Pulse;
use super::{Act, Line, List, Sheet, TILE};

/// Columns for the keys.
const KEYS: i32 = 14;

/// A key as it is called, what it does, and the letter that is pressed for it.
type Key = (&'static str, &'static str, Option<char>);

const PROGRAM: &[Key] = &[
    ("space", "what can be done with it", Some(' ')),
    ("w p l x", "its window, pause, hold back, end", None),
    ("i", "more about it", Some('i')),
    ("enter", "its processes", Some('\n')),
    ("/  ctrl f", "find one", Some('/')),
    ("s", "sort by something else", Some('s')),
];
const PAGES: &[Key] = &[
    ("a", "what happened", Some('a')),
    ("g", "games and how they ran", Some('g')),
    ("b", "what the battery went to", Some('b')),
    ("q", "quit", Some('q')),
];
const TIME: &[Key] = &[
    (", .", "a step back, and on", Some(',')),
    ("[ ]", "what happened before, and next", Some('[')),
    ("t", "to a time", Some('t')),
    ("+ -", "the graph shows less, or more", Some('+')),
    ("space", "stand still there, or go on", None),
    ("esc", "back to now", None),
];
const MOUSE: &[Key] = &[
    ("right click", "what can be done with a program", None),
    ("double click", "more about it", None),
    ("drag", "on the graph or the day, go there", None),
    ("wheel", "on the graph, look closer", None),
];

pub fn sheet<'a>(app: &Pulse, theme: &Theme, wide: i32) -> Sheet<'a> {
    let battery = app.live().0.signs.battery.is_some();
    let group = |name: &'static str, keys: &[Key], lines: &mut Vec<Line>| {
        if !lines.is_empty() {
            lines.push(Line::of(format!("{name} gap"), Vec::new()));
        }
        lines.push(Line::of(name, vec![(name.to_owned(), theme.text, true)]));
        for &(key, what, press) in keys.iter().filter(|(key, ..)| battery || *key != "b") {
            let pad = " ".repeat((KEYS - width::of_text(key)).max(1) as usize);
            let bit = |text: String, color: Color| (text, color, false);
            let bits = vec![bit(key.to_owned() + &pad, theme.text), bit(what.into(), theme.dim)];
            let line = Line::of(format!("{name} {key}"), bits);
            lines.push(Line { act: press.map(Act::Press), ..line });
        }
    };
    let mut lists = vec![List::default()];
    group("a program", PROGRAM, &mut lists[0].lines);
    group("pages", PAGES, &mut lists[0].lines);
    if wide >= 2 * TILE {
        lists.push(List::default());
    }
    let last = lists.len() - 1;
    group("the past", TIME, &mut lists[last].lines);
    group("the mouse", MOUSE, &mut lists[last].lines);
    let title = vec![("What the keys do".to_owned(), theme.accent, true)];
    Sheet { title, lists, ..Sheet::default() }
}
