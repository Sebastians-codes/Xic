//! Each time a game was played, held against how it usually runs.

use std::sync::Arc;

use qxtui::Color;
use qxtui::core::theme::Theme;

use super::super::Pulse;
use super::super::ink::warmth;
use super::{Act, Bit, Line, List, Sheet};
use crate::session::{Session, usual};
use crate::words::{hour, lasted};

/// What is told of each, from the right: the columns it ends before, and its name.
const COLUMNS: [(i32, &str); 6] =
    [(0, "card"), (7, "CPU"), (14, "stutters"), (24, "1% low"), (32, "fps"), (39, "played")];
/// Columns from which there is room for a bar, which is as long as the game was quick.
const BAR: i32 = 88;
/// How much worse than usual is worth a colour, as a part of it, and a word.
const WORSE: f32 = 0.12;
const SAID: f32 = 0.08;

pub fn sheet<'a>(app: &'a Pulse, theme: &'a Theme, wide: i32) -> Sheet<'a> {
    let (dim, text) = (theme.dim, theme.text);
    let all = app.pages.games.as_deref().unwrap_or_default();
    let Some(newest) = all.first() else {
        let title = vec![("Games".to_owned(), text, true)];
        let words = "None was played yet for longer than two minutes since pulse counts them.";
        let notes = vec![vec![(words.to_owned(), dim, false)]];
        return Sheet { title, notes, ..Sheet::default() };
    };
    let now = app.zone.show(app.seen());
    let time = hour(app.zone.show(newest.from), now);
    let title = vec![
        (newest.name.to_string(), text, true),
        (format!("   {} long, from {time} on", lasted(newest.played)), dim, false),
    ];
    let shown = vec![
        ("pictures a second, and ".to_owned(), dim, false),
        (format!("{:.0}", newest.low), text, false),
        (" in the worst hundredth of them".to_owned(), dim, false),
    ];
    let mut names: Vec<&Arc<str>> = Vec::new();
    for session in all {
        if !names.contains(&&session.name) {
            names.push(&session.name);
        }
    }
    let mut lines = Vec::new();
    for name in names {
        let ends = COLUMNS.iter().filter(|(end, _)| wide > end + 32);
        let ends = ends.map(|(end, what)| (*end, ((*what).to_owned(), dim, false))).collect();
        let bits = vec![(name.to_string(), text, true)];
        lines.push(Line { key: name.to_string(), bits, ends, ..Line::default() });
        let own: Vec<&Session> = all.iter().filter(|session| session.name == *name).collect();
        let best = own.iter().map(|session| session.rate).fold(1.0, f32::max);
        lines.extend(own.iter().map(|session| line(app, theme, wide, all, session, best)));
        lines.push(Line::of(format!("after {name}"), Vec::new()));
    }
    lines.pop();
    let bars = (wide >= BAR).then_some([18, 51]);
    Sheet {
        figure: Some((format!("{:.0}", newest.rate), text)),
        title,
        notes: vec![shown, sum(theme, all, newest)],
        lists: vec![List { lines, bars }],
        ..Sheet::default()
    }
}

fn line(app: &Pulse, theme: &Theme, wide: i32, all: &[Session], of: &Session, best: f32) -> Line {
    let (dim, text) = (theme.dim, theme.text);
    // what is worse than usual is as warm as it is worse
    let ink = |part: Option<f32>| match part.filter(|part| *part > WORSE) {
        Some(part) => text.mix(warmth(theme, 1.0), (part * 2.0).clamp(0.4, 1.0)),
        None => text,
    };
    let less = |what: fn(&Session) -> f32| {
        usual(all, of, |of| Some(what(of))).map(|usual| 1.0 - what(of) / usual.max(1.0))
    };
    let warmer =
        |what: fn(&Session) -> Option<f32>| Some((what(of)? - usual(all, of, what)?) / 40.0);
    let more = usual(all, of, |of| Some(of.stutter()));
    let more = more.map(|usual| (of.stutter() - usual) / usual.max(4.0));
    let degrees = |heat: Option<f32>| heat.map_or("·".to_owned(), |heat| format!("{heat:.0}°"));
    let told: [(String, Color); 6] = [
        (degrees(of.warmth), ink(warmer(|of| of.warmth))),
        (degrees(of.heat), ink(warmer(|of| of.heat))),
        (of.stutters.to_string(), ink(more)),
        (format!("{:.0}", of.low), ink(less(|of| of.low))),
        (format!("{:.0}", of.rate), ink(less(|of| of.rate))),
        (lasted(of.played), dim),
    ];
    let ends = COLUMNS.iter().zip(told).filter(|((end, _), _)| wide > end + 32);
    let ends = ends.map(|((end, _), (told, color))| (*end, (told, color, false))).collect();
    let now = app.zone.show(app.seen());
    let time = (hour(app.zone.show(of.from), now), dim, false);
    // only the last day can be gone to
    let known = app.known()[0];
    let act = (of.to > known).then(|| Act::Visit(of.from.max(known), Some(of.name.clone())));
    let worse = less(|of| of.rate).filter(|part| *part > WORSE);
    let color = match worse {
        Some(part) => warmth(theme, (part * 2.0).clamp(0.4, 1.0)),
        None => dim.mix(text, 0.5),
    };
    let key = format!("{} {:.0}", of.name, of.from);
    Line { key, bits: vec![time], ends, act, bar: Some((of.rate / best, color)) }
}

/// The last time in a sentence, against the others.
fn sum(theme: &Theme, all: &[Session], of: &Session) -> Vec<Bit> {
    let (dim, text) = (theme.dim, theme.text);
    let mut words: Vec<Bit> = vec![(of.name.to_string(), text, false)];
    let Some(rate) = usual(all, of, |of| Some(of.rate)) else {
        words.push((
            " was not played often enough yet to say what is usual".to_owned(),
            dim,
            false,
        ));
        return words;
    };
    let part = of.rate / rate.max(1.0) - 1.0;
    let (told, color) = match part {
        part if part < -SAID => (format!("{:.0}% slower", -part * 100.0), warmth(theme, 0.7)),
        part if part > SAID => (format!("{:.0}% faster", part * 100.0), theme.accent),
        _ => ("as fast".to_owned(), text),
    };
    words.extend([(" last ran ".to_owned(), dim, false), (told, color, true)]);
    let as_usual = if part.abs() > SAID { " than usual" } else { " as usual" };
    words.push((as_usual.to_owned(), dim, false));
    let heat = of.heat.zip(usual(all, of, |of| of.heat)).map(|(now, usual)| now - usual);
    if let Some(heat) = heat.filter(|heat| heat.abs() >= 4.0) {
        let how = if heat > 0.0 { "hotter" } else { "cooler" };
        words.push((format!(", and the processor was {:.0}° {how}", heat.abs()), dim, false));
    }
    words
}
