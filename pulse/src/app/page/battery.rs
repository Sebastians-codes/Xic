//! What the battery went to since the cable was pulled.

use std::rc::Rc;

use qxtui::Color;
use qxtui::core::theme::Theme;

use super::super::ink::warmth;
use super::super::{Pulse, curve};
use super::about::many;
use super::{Act, Bit, Curve, Line, List, Sheet, Tile, Visit};
use crate::drain::Spent;
use crate::read::vitals::Charge;
use crate::words::{hour, lasted};

/// Watts at which the machine is flat out on its battery, for the colour.
const HARD: f32 = 60.0;
/// Parts of a hundred from which on it is low.
const LOW: f32 = 25.0;
/// Columns from which a page has lists beside what it went to.
const WIDE: i32 = 114;
/// A program that took less of it is one of the others.
const LEAST: f32 = 0.01;

pub fn sheet<'a>(app: &'a Pulse, theme: &'a Theme, wide: i32, tall: bool) -> Sheet<'a> {
    let (dim, text) = (theme.dim, theme.text);
    let battery = app.live().0.signs.battery;
    let mut title = vec![("Battery".to_owned(), text, true)];
    let mut figure = None;
    if let Some(battery) = battery {
        let low = battery.charge == Charge::Draining && battery.full < 25;
        let low = if low { 1.0 - f32::from(battery.full) / 25.0 } else { 0.0 };
        let color = if low > 0.0 { warmth(theme, 0.4 + low * 0.6) } else { text };
        figure = Some((format!("{}%", battery.full), color));
        let how = match battery.charge {
            Charge::Resting => "   on the cable".to_owned(),
            Charge::Filling => "   it is charged".to_owned(),
            Charge::Draining => match battery.left {
                Some(left) => format!("   {} left", lasted(left.as_secs_f64())),
                None => String::new(),
            },
        };
        title.push((how, dim, false));
    }
    let Some(Some(spent)) = &app.pages.battery else {
        let words = match battery {
            None => "There is no battery here.",
            Some(battery) if battery.charge == Charge::Draining => {
                "It is in use since a moment ago. What it goes to stands here soon."
            }
            Some(_) => "It was not in use in the last day. Pull the cable, and this fills.",
        };
        let notes = vec![vec![(words.to_owned(), dim, false)]];
        return Sheet { figure, title, notes, ..Sheet::default() };
    };

    let now = app.zone.show(app.seen());
    let [from, to] = [spent.from, spent.to].map(|at| hour(app.zone.show(at), now));
    let [full, left] = spent.full;
    let when = if spent.now { format!("since {from}") } else { format!("from {from} to {to}") };
    let hours = lasted(spent.to - spent.from);
    let first = vec![
        (format!("{full}% to {left}%"), text, false),
        (format!(" {when}, in {hours}: "), dim, false),
        (format!("{:.1} Wh", spent.all), text, false),
    ];
    let guess = "a guess: what it took beyond its calmest, by how much each did then";
    let notes = vec![first, vec![(guess.to_owned(), dim, false)]];

    // a third for what it is, the rest for what it went to
    let room = if wide >= WIDE { wide - wide / 3 } else { wide };
    let (programs, bars) = programs(app, theme, room, spent);
    let charge = charge(app, theme, wide, spent);
    let tiles = takes(app, theme, wide, spent).into_iter().chain(charge).collect();
    let lists = [now_list(app, theme), cell(app, theme, spent)];
    let lists = if wide >= WIDE {
        let [now, cell] = lists.map(|(lines, bars)| List { lines, bars });
        // without the first the other one stands in its place
        let (now, cell) = if now.lines.is_empty() { (cell, now) } else { (now, cell) };
        vec![List { lines: programs, bars }, now, List::default(), cell]
    } else {
        let mut lines = programs;
        for (nth, (more, _)) in
            lists.into_iter().enumerate().filter(|(_, (more, _))| !more.is_empty())
        {
            lines.push(Line::of(format!("gap {nth}"), Vec::new()));
            lines.extend(more);
        }
        vec![List { lines, bars }]
    };
    Sheet { figure, title, notes, tiles, lists, first_wide: true, stacked: tall }
}

type Lines = (Vec<Line>, Option<[i32; 2]>);

/// What it went to since the cable was pulled.
fn programs(app: &Pulse, theme: &Theme, wide: i32, spent: &Spent) -> Lines {
    let (dim, text) = (theme.dim, theme.text);
    let battery = app.live().0.signs.battery;
    let battery = battery.filter(|battery| battery.charge == Charge::Draining);
    let left = battery.and_then(|battery| battery.left).map(|left| left.as_secs_f32());
    let more_fits = wide > 80 && left.is_some();
    let most = spent.loads.first().map_or(0.0, |(_, hours)| *hours).max(spent.rest).max(1e-3);
    let mut lines = Vec::new();
    let mut line = |name: &str, hours: f32, act: Option<Act>, more: Option<f32>| {
        let part = hours / spent.all.max(1e-3);
        let mut ends = vec![
            (0, (format!("{:.0}%", part * 100.0), text, false)),
            (6, (format!("{hours:.1} Wh"), dim, false)),
        ];
        if let Some(more) = more.filter(|more| *more >= 60.0 && more_fits) {
            ends.push((17, (format!("{} longer without", lasted(f64::from(more))), dim, false)));
        }
        // what belongs to no program has no heat of its own
        let own = act.is_some();
        let color = if own { warmth(theme, part.min(1.0)) } else { dim.mix(text, 0.4) };
        let bits = vec![(name.to_owned(), if own { text } else { dim }, false)];
        let bar = Some((hours / most, color));
        lines.push(Line { key: name.to_owned(), bits, ends, act, bar });
    };
    let (told, others): (Vec<_>, Vec<_>) =
        spent.loads.iter().partition(|(_, hours)| *hours >= spent.all * LEAST);
    for (name, hours) in told {
        let more = left.map(|left| spent.without(*hours, left));
        line(name, *hours, Some(Act::Choose(name.clone())), more);
    }
    let others: f32 = others.iter().map(|(_, hours)| hours).sum();
    if others >= 0.05 {
        line("all others", others, None, None);
    }
    line("the machine at its calmest", spent.rest, None, None);
    (lines, Some([29, if more_fits { 42 } else { 17 }]))
}

/// What each part of the machine takes right now: that is measured.
fn now_list(app: &Pulse, theme: &Theme) -> Lines {
    let (dim, text) = (theme.dim, theme.text);
    let Some((all, parts)) = app.pages.watts.split_first().filter(|(_, parts)| !parts.is_empty())
    else {
        return Default::default();
    };
    let head = vec![(0, (format!("of {:.1} W", all.seen), dim, false))];
    let mut lines =
        vec![Line { ends: head, ..Line::of("right now", vec![("right now".into(), dim, false)]) }];
    let told: f32 = parts.iter().map(|part| part.seen).sum();
    let rest = ("the screen and the rest", (all.seen - told).max(0.0));
    for (name, watts) in parts.iter().map(|part| (&*part.name, part.seen)).chain([rest]) {
        let part = watts / all.seen.max(watts).max(1.0);
        let color = if name == rest.0 { dim.mix(text, 0.4) } else { warmth(theme, watts / HARD) };
        lines.push(Line {
            ends: vec![(0, (format!("{watts:.1} W"), text, false))],
            bar: Some((part, color)),
            ..Line::of(format!("now {name}"), vec![(name.to_owned(), text, false)])
        });
    }
    (lines, Some([24, 8]))
}

/// How long it lasts, and how worn it is.
fn cell(app: &Pulse, theme: &Theme, spent: &Spent) -> Lines {
    let (dim, text) = (theme.dim, theme.text);
    let mut lines = Vec::new();
    let mut fact = |what: &'static str, value: String| {
        let bits = vec![(format!("{what:10}"), dim, false), (value, text, false)];
        lines.push(Line::of(what, bits));
    };
    let cell = app.pages.cell;
    if let Some(battery) = app.live().0.signs.battery.filter(|_| spent.now) {
        if let Some(left) = battery.left {
            let now = app.zone.show(app.seen());
            let at = hour(app.zone.show(app.seen() + left.as_secs_f64()), now);
            fact("empty", format!("at {at}, as it goes now"));
        }
        if let Some(whole) = cell.map(|cell| cell.whole).filter(|_| spent.calm > 0.0) {
            let hours = f64::from(whole) * f64::from(battery.full) / 100.0 / f64::from(spent.calm);
            fact("or lasts", format!("{} at its calmest", lasted(hours * 3600.0)));
        }
    }
    if let Some(cell) = cell {
        let new = cell.new.filter(|new| *new > 0.0);
        let of = new.map(|new| format!(", {:.0}% of when it was new", cell.whole / new * 100.0));
        fact("holds", format!("{:.0} Wh{}", cell.whole, of.unwrap_or_default()));
        if let Some(cycles) = cell.cycles {
            fact("filled", format!("{} so far", many(cycles, "time", "times")));
        }
    }
    (lines, None)
}

/// Something of each minute along time: where it stands in the minute's figures, how much the
/// height stands for, and how it is said and coloured.
struct Trail<'a> {
    nth: usize,
    high: f32,
    say: Box<dyn Fn(f32) -> String + 'a>,
    color: Box<dyn Fn(f32) -> Color + 'a>,
}

impl<'a> Trail<'a> {
    fn tile(
        self,
        app: &'a Pulse,
        theme: &'a Theme,
        (wide, spent): (i32, &'a Spent),
        (name, said): (&'static str, Vec<Bit>),
        end: String,
    ) -> Option<Tile<'a>> {
        let Trail { nth, high, say, color } = self;
        let (first, last) = (spent.trail.first()?, spent.trail.last()?);
        let times = [first.0, last.0.max(first.0 + 60.0)];
        let count = curve::points((wide * 2) as f32, (times[1] - times[0]) / 60.0);
        let values = spent.trail.iter().map(|(at, values)| (*at, values[nth]));
        let values = curve::spread(values, times, count);
        let high = high.max(values.iter().flatten().copied().fold(0.0, f32::max) * 1.12);
        let step = (times[1] - times[0]) / (count - 1) as f64;
        let points = values.iter().enumerate();
        let points =
            points.map(|(at, value)| (times[0] + at as f64 * step, value.map(|v| v / high)));
        let color = Rc::new(color);
        let (now, inked) = (app.zone.show(app.seen()), color.clone());
        let told = move |at: f64| {
            let off = |of: &&(f64, [f32; 2])| (of.0 + 30.0 - at).abs();
            let near = spent.trail.iter().min_by(|a, b| off(a).total_cmp(&off(b)));
            let value = near.map_or(0.0, |(_, values)| values[nth]);
            let time = hour(app.zone.show(at), now);
            vec![(say(value), inked(value), true), (format!(" at {time}"), theme.dim, false)]
        };
        Some(Tile {
            name,
            said,
            end: vec![(end, theme.dim, false)],
            times,
            curves: vec![Curve {
                points: points.collect(),
                color: Box::new(move |part| color(part * high)),
                fills: true,
            }],
            at: Box::new(told),
            visit: Visit::There,
            seen: 1.0,
        })
    }
}

fn takes<'a>(app: &'a Pulse, theme: &'a Theme, wide: i32, spent: &'a Spent) -> Option<Tile<'a>> {
    let from = hour(app.zone.show(spent.trail.first()?.0), app.zone.show(app.seen()));
    let said = vec![(format!("{:.1} W", spent.watts), warmth(theme, spent.watts / HARD), true)];
    let trail = Trail {
        nth: 0,
        high: 10.0,
        say: Box::new(|watts| format!("{watts:.1} W")),
        color: Box::new(move |watts| warmth(theme, watts / HARD)),
    };
    let name = if spent.now { "takes" } else { "took" };
    trail.tile(app, theme, (wide, spent), (name, said), format!("from {from}"))
}

fn charge<'a>(app: &'a Pulse, theme: &'a Theme, wide: i32, spent: &'a Spent) -> Option<Tile<'a>> {
    let [_, left] = spent.full;
    let hours = ((spent.to - spent.from) / 3600.0) as f32;
    let lost = f32::from(spent.full[0]) - f32::from(left);
    // of a few minutes it would be a guess
    let pace = if hours > 0.05 { format!("{:.0}% an hour", lost / hours) } else { String::new() };
    let trail = Trail {
        nth: 1,
        high: 100.0,
        say: Box::new(|full| format!("{full:.0}%")),
        color: Box::new(move |full| {
            if full < LOW {
                warmth(theme, 1.0 - full / LOW * 0.6)
            } else {
                theme.dim.mix(theme.text, 0.6)
            }
        }),
    };
    let said = vec![(format!("{left}%"), theme.text, true)];
    trail.tile(app, theme, (wide, spent), ("full", said), pace)
}
