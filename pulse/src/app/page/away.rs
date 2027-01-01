//! What happened in the last day, and which of it since somebody was last here.

use qxtui::core::theme::Theme;

use super::super::Pulse;
use super::super::ink::{heat, warmth};
use super::{Act, Bit, Line, List, Sheet};
use crate::away::{Event, What};
use crate::words::{bytes, hour, lasted};

/// Columns for the time of each.
const TIMES: usize = 17;

/// An event in words, its figure in the colour of how bad it was.
pub fn say(theme: &Theme, event: &Event) -> Vec<Bit> {
    let (dim, text) = (theme.dim, theme.text);
    let who = || (event.name.as_deref().unwrap_or("something").to_owned(), text, false);
    let plain = |words: &str| (words.to_owned(), dim, false);
    let hot = |words: String, by: f32| (words, warmth(theme, by), true);
    match event.what {
        What::Hot(heat) => {
            let by = ((heat - 80.0) / 15.0).clamp(0.3, 1.0);
            let much = hot(format!("{heat:.0}°"), by);
            vec![plain("the processor ran hot, "), much, plain(", mostly from "), who()]
        }
        What::Busy(rate) => {
            let much = (format!("{rate:.0}"), heat(theme, rate), true);
            vec![plain("it beat at "), much, plain(", mostly for "), who()]
        }
        What::Full(left) => {
            let much = hot(bytes(left), 1.0);
            vec![plain("memory was nearly full, "), much, plain(" left, mostly of "), who()]
        }
        What::Stuck => vec![who(), plain(" kept a whole thread busy")],
        What::Grew(more) => {
            vec![who(), plain(" took "), hot(bytes(more as u64), 0.45), plain(" more memory")]
        }
        What::Stuttered(times) => {
            vec![who(), plain(" stuttered "), hot(times.to_string(), 0.5), plain(" times")]
        }
        What::Drained(from, to) => {
            let to = (format!("{to}%"), text, false);
            vec![
                plain("the battery went from "),
                (format!("{from}%"), text, false),
                plain(" to "),
                to,
            ]
        }
        What::Off => vec![plain("it was asleep or off")],
    }
}

pub fn sheet<'a>(app: &'a Pulse, theme: &'a Theme) -> Sheet<'a> {
    let (dim, text) = (theme.dim, theme.text);
    let title = vec![("While you were away".to_owned(), text, true)];
    let events = app.pages.events.as_deref().unwrap_or_default();
    let wall = app.seen();
    let now = app.zone.show(wall);
    let line = |event: &Event| {
        let time = hour(app.zone.show(event.from), now);
        let mut bits = vec![(format!("{time:TIMES$}"), dim, false)];
        bits.extend(say(theme, event));
        let long = (lasted(event.to - event.from), dim, false);
        // where nobody recorded there is nothing to go to
        let act = (event.what != What::Off).then(|| Act::Visit(event.peak, event.name.clone()));
        let what = std::mem::discriminant(&event.what);
        let key = format!("{:.0} {what:?} {:?}", event.from, event.name);
        Line { key, bits, ends: vec![(0, long)], act, bar: None }
    };
    let mut lines = Vec::new();
    let since = app.pages.since.unwrap_or(f64::INFINITY);
    let (new, old): (Vec<_>, Vec<_>) = events.iter().partition(|event| event.to > since);
    let head = |words: &str| Line::of(words, vec![(words.to_owned(), dim, false)]);
    let mut notes = Vec::new();
    let mut figure = None;
    if app.pages.since.is_some() {
        let minutes = ((wall - since) / 60.0).max(0.0) as u64;
        figure = Some((format!("{}:{:02}", minutes / 60, minutes % 60), text));
        let count = match new.len() {
            0 => "nothing happened".to_owned(),
            1 => "one thing happened".to_owned(),
            count => format!("{count} things happened"),
        };
        let from = hour(app.zone.show(since), now);
        notes.push(vec![(count, text, false), (format!(" since {from}"), dim, false)]);
        if !new.is_empty() {
            lines.extend(new.iter().map(|event| line(event)));
            lines.push(Line::of("gap", Vec::new()));
        }
        if !old.is_empty() {
            lines.push(head("before that"));
        }
    }
    lines.extend(old.iter().map(|event| line(event)));
    notes.push(vec![match events.is_empty() {
        true => ("Nothing in the last day is worth a word.".to_owned(), dim, false),
        false => ("what ran hot, grew, got stuck or was busy for long".to_owned(), dim, false),
    }]);
    Sheet { figure, title, notes, lists: vec![List { lines, bars: None }], ..Sheet::default() }
}
