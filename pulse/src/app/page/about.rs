//! More about the chosen program, or one process of it: what it does right now, what it did over
//! the day, what it is, and what it holds.

use std::sync::Arc;

use qxtui::Color;
use qxtui::core::theme::Theme;
use qxtui::render::width;

use super::super::errand::much;
use super::super::ink::{self, flows, heat, warmth};
use super::super::vivid::{SPAN, Trail, Vivid};
use super::super::{Pulse, curve};
use super::{Act, Bit, Curve, Line, List, Sheet, Tile, Visit};
use crate::about::About;
use crate::body::{REST, UNKNOWN, beats};
use crate::day::{Day, Minute};
use crate::words::{ago, bytes, clock, day as day_of, hour, lasted, pace};

/// Columns for what each fact is about.
const NAMES: usize = 10;
/// Units across from one point of a day's curve to the next, for columns of two units.
const DAY: f32 = 200.0;

/// Beats as the list says them.
fn few(beats: f32) -> String {
    if beats >= 9.95 { format!("+{beats:.0}") } else { format!("+{:.1}", beats.max(0.0)) }
}

pub(super) fn many(count: u32, one: &str, more: &str) -> String {
    if count == 1 { format!("one {one}") } else { format!("{count} {more}") }
}

/// Bytes a second from a thousand to a thousand million: each step up is ten times as much.
fn flow(pace: f32) -> f32 {
    ((pace.max(1.0) / 1e3).log10() / 6.0).clamp(0.0, 1.0)
}

/// What the page says of it is said in these inks.
struct Say<'a> {
    app: &'a Pulse,
    theme: &'a Theme,
}

impl<'a> Say<'a> {
    fn dim(&self, words: impl Into<String>) -> Bit {
        (words.into(), self.theme.dim, false)
    }

    fn plain(&self, words: impl Into<String>) -> Bit {
        (words.into(), self.theme.text, false)
    }

    fn beats(&self, beats: f32, bold: bool) -> Bit {
        (few(beats), self.ink(beats), bold)
    }

    fn ink(&self, beats: f32) -> Color {
        heat(self.theme, REST + beats * 2.2)
    }

    fn hour(&self, at: f64) -> String {
        let zone = &self.app.zone;
        hour(zone.show(at), zone.show(self.app.seen()))
    }
}

/// All of it, and in a `tall` window what it talks to and its processes by themselves.
pub fn sheet<'a>(app: &'a Pulse, theme: &'a Theme, tall: bool) -> Sheet<'a> {
    let say = Say { app, theme };
    let Some((name, only)) = app.who() else {
        let title = vec![say.dim("Choose a program to read about it")];
        return Sheet { title, ..Sheet::default() };
    };
    let load = app.load(&name);
    let part = load.zip(only).and_then(|(load, pid)| load.parts.iter().find(|p| p.pid == pid));
    let vivid = Some(&app.pages.vivid).filter(|vivid| vivid.is_of(&(name.clone(), only)));
    // of what was there is the record, which knows less
    let then = app.then().map(|then| then.at);
    let now = vivid.filter(|_| then.is_none());
    let about = app.pages.about.as_ref().filter(|((of, pid), _)| *of == name && *pid == only);
    let about = about.and_then(|(_, about)| about.as_deref());

    let mut title = vec![(name.to_string(), theme.accent, true)];
    title.extend(only.map(|pid| say.dim(format!("   process {pid}"))));
    let (paused, limit) = match (part, load) {
        (Some(part), _) => (part.paused, part.limit),
        (None, Some(load)) => (load.is_paused(), load.limit()),
        _ => (false, None),
    };
    let state = match limit {
        _ if paused => Some("stands still".to_owned()),
        Some(limit) => Some(format!("gets at most {}", much(limit))),
        None => None,
    };
    title.extend(state.map(|state| (format!("   {state}"), theme.warning, false)));

    let mut first = Vec::new();
    match (part, load) {
        (Some(part), _) => first.push(say.plain(many(part.threads, "thread", "threads"))),
        (None, Some(_)) if &*name == UNKNOWN => {
            first.push(say.dim("programs that came and went between two looks"));
        }
        (None, Some(load)) if only.is_none() => {
            let threads: u32 = load.parts.iter().map(|part| part.threads).sum();
            first.push(say.plain(many(load.count as u32, "process", "processes")));
            if threads > 0 {
                first.push(say.plain(format!(", {}", many(threads, "thread", "threads"))));
            }
        }
        _ if then.is_some() => first.push(say.dim("it did not run")),
        _ => first.push(say.dim("it does not run")),
    }
    if let Some(about) = about.filter(|_| then.is_none()) {
        first.push(say.dim(format!("   runs for {}", lasted(app.seen() - about.began))));
    }
    let mut notes = vec![first];
    if let Some(then) = then {
        let [then, now] = [then, app.seen()].map(|at| app.zone.show(at));
        let when = format!("{} at {}", day_of(then, now), clock(then));
        notes.push(vec![say.dim("as it was "), say.plain(when)]);
    }
    if let Some(vivid) = now {
        let wakes = vivid.wakes.seen;
        let waits = (vivid.waits.seen * 100.0).round();
        let waited = if waits >= 5.0 { warmth(theme, waits / 100.0) } else { theme.text };
        notes.push(vec![
            say.dim("woken "),
            say.plain(format!("{wakes:.0}")),
            say.dim(" times a second   waits "),
            (format!("{waits:.0}%"), waited, false),
            say.dim(" of the time for a core"),
        ]);
    }

    let adds = match (vivid, part, load) {
        (Some(vivid), ..) => vivid.beats.seen,
        (_, Some(part), _) => beats(part.share),
        (.., load) => load.map_or(0.0, |load| load.beats()),
    };
    let day = app.pages.day.as_ref().filter(|day| day.name == name && only.is_none());
    let mut tiles = Vec::new();
    if let Some(vivid) = vivid {
        tiles.extend(live(&say, vivid, about));
    }
    tiles.extend(day.and_then(|day| minutes(&say, day, app.pages.fresh_day)));

    let mut lists = Vec::new();
    // each keeps its place while one goes back and on
    lists.push(match now {
        Some(vivid) => workers(&say, vivid),
        None => List {
            lines: vec![Line::of("", vec![say.dim("threads   not recorded")])],
            ..List::default()
        },
    });
    lists.push(facts(&say, about, now, day, (&name, only, tall)));
    if tall {
        lists.push(now.map(|vivid| talks(&say, vivid)).unwrap_or_default());
        lists.push(now.map(|vivid| members(&say, vivid, about, &name)).unwrap_or_default());
    }
    Sheet {
        figure: Some((few(adds), say.ink(adds))),
        title,
        notes,
        tiles,
        lists,
        ..Sheet::default()
    }
}

/// What it does right now, and did in the last minute; or what it did at the moment that is shown, and
/// in the minute before.
fn live<'a>(say: &Say<'a>, vivid: &'a Vivid, about: Option<&About>) -> Vec<Tile<'a>> {
    let (app, theme) = (say.app, say.theme);
    let dim = theme.dim;
    let past = app.then().is_some();
    let to = app.pages.until.seen();
    let times = [to - SPAN, to];
    let seen = vivid.there;
    let when = move |at: f64| {
        let told = if past { clock(app.zone.show(at)) } else { ago((to - at) as f32) };
        (format!("   {told}"), dim, false)
    };
    let none = || Vec::new();
    let ink = move |beats: f32| heat(theme, REST + beats * 2.2);

    let share = vivid.beats.seen / beats(1.0) * 100.0;
    let high = vivid.beats.high();
    let processor = Tile {
        name: "processor",
        said: vec![say.beats(vivid.beats.seen, true), say.dim(format!("   {share:.1}% of it all"))],
        end: none(),
        times,
        curves: vec![Curve {
            points: vivid.beats.points(|beats| beats / high),
            color: Box::new(move |part| ink(part * high)),
            fills: true,
        }],
        at: Box::new(move |at| {
            let beats = vivid.beats.at(at);
            let told = beats.map(|beats| (few(beats), ink(beats), true));
            told.into_iter().chain([when(at)]).collect()
        }),
        visit: Visit::Nowhere,
        seen,
    };

    let held = ink::memory(theme);
    let high = vivid.held.high();
    let more = vivid.held.more();
    let holds = vivid.held.seen >= 1.0;
    let grew = match bytes(more.abs() as u64) {
        _ if !holds => say.dim(""),
        _ if more.abs() < 1e6 => say.dim("steady"),
        told if more > 0.0 => say.dim(format!("{told} more in a minute")),
        told => say.dim(format!("{told} less in a minute")),
    };
    let memory = Tile {
        name: "memory",
        said: vec![if holds {
            (bytes(vivid.held.seen as u64), held, true)
        } else {
            say.dim("none")
        }],
        end: vec![grew],
        times,
        curves: vec![Curve {
            points: vivid.held.points(|held| held / high),
            color: Box::new(move |_| dim.mix(held, 0.8)),
            fills: true,
        }],
        at: Box::new(move |at| {
            let told = vivid.held.at(at).map(|much| (bytes(much as u64), held, true));
            told.into_iter().chain([when(at)]).collect()
        }),
        visit: Visit::Nowhere,
        seen,
    };

    let inks = flows(theme);
    let two = |trails: &'a [Trail; 2], signs: [&'static str; 2]| {
        let told = move |nth: usize, by: f32| {
            let some = (by / 2000.0).clamp(0.0, 1.0);
            let ink = dim.mix(inks[nth], some);
            let sign = (signs[nth].to_owned(), ink, by >= 1e6);
            // the second one stays where it is, whatever the first one is
            let long = 11 - width::of_text(signs[nth]) as usize;
            [sign, (format!("{:long$}", format!(" {}", pace(by))), ink, by >= 1e6)]
        };
        let both = move |a: f32, b: f32| {
            let space = (" ".to_owned(), dim, false);
            told(0, a).into_iter().chain([space]).chain(told(1, b))
        };
        let said = both(trails[0].seen, trails[1].seen).collect();
        let curve = |nth: usize| Curve {
            points: trails[nth].points(flow),
            color: Box::new(move |part| dim.mix(inks[nth], 0.45 + part * 0.55)),
            fills: nth == 0,
        };
        let at = move |at: f64| {
            let pair = trails[0].at(at).zip(trails[1].at(at));
            let told = pair.into_iter().flat_map(|(a, b)| both(a, b));
            told.chain([when(at)]).collect()
        };
        (said, vec![curve(0), curve(1)], Box::new(at) as Box<dyn Fn(f64) -> Vec<Bit> + 'a>)
    };
    let tile = |name, (said, curves, at), end| {
        let visit = Visit::Nowhere;
        Tile { name, said, end, times, curves, at, visit, seen }
    };
    let untold = |name, why: &str| {
        let (_, _, at) = two(&vivid.disk, ["", ""]);
        tile(name, (vec![say.dim(why)], Vec::new(), at), none())
    };
    let disk = match (vivid.knows_traffic, vivid.knows_disk) {
        (_, true) => tile("disk", two(&vivid.disk, ["r", "w"]), none()),
        (true, _) => untold("disk", "only the system may know"),
        _ => untold("disk", "not recorded then"),
    };
    // what goes by UDP is not told by the kernel, and that is said
    let end = match vivid.connections {
        _ if past => none(),
        0 => vec![say.dim("no TCP")],
        count => vec![say.dim(format!("{count} by TCP"))],
    };
    let network = match vivid.knows_traffic {
        true => tile("network", two(&vivid.links, ["↓", "↑"]), end),
        false => untold("network", "not recorded then"),
    };

    let mut tiles = vec![processor, memory, disk, network];
    let cards = about.map(|about| &about.cards[..]).unwrap_or_default();
    if vivid.knows_card {
        let busy = vivid.card.seen;
        let high = vivid.card.high();
        let held = cards.iter().map(|(card, held)| format!("{} of {card}", bytes(*held)));
        let held = held.collect::<Vec<_>>().join(", ");
        let told = move |busy: f32| (format!("{:.0}%", busy * 100.0), warmth(theme, busy), true);
        tiles.push(Tile {
            name: "graphics",
            said: vec![told(busy)],
            end: vec![say.dim(held)],
            times,
            curves: vec![Curve {
                points: vivid.card.points(|busy| busy / high),
                color: Box::new(move |part| warmth(theme, part * high)),
                fills: true,
            }],
            at: Box::new(move |at| {
                vivid.card.at(at).map(told).into_iter().chain([when(at)]).collect()
            }),
            visit: Visit::Nowhere,
            seen,
        });
    }
    tiles
}

/// The day, by the minute.
fn minutes<'a>(say: &Say<'a>, day: &'a Day, seen: f32) -> Option<Tile<'a>> {
    let (app, theme) = (say.app, say.theme);
    let dim = theme.dim;
    let first = day.minutes.iter().find(|minute| minute.there)?.at;
    let times = [first, day.minutes.last()?.at.max(first + 60.0)];
    let count = curve::points(DAY, (times[1] - times[0]) / 60.0);
    // one that did not run did nothing
    let since = day.minutes.iter().filter(|minute| minute.at >= first);
    let values = curve::spread(since.map(|minute| (minute.at, minute.beats)), times, count);
    // at least a few beats high, so that a quiet program is a quiet line
    let high = values.iter().flatten().copied().fold(4.0, f32::max) * 1.12;
    let step = (times[1] - times[0]) / (count - 1) as f64;
    let points = values.iter().enumerate();
    let points = points.map(|(at, value)| (times[0] + at as f64 * step, value.map(|v| v / high)));
    let ink = move |beats: f32| heat(theme, REST + beats * 2.2);

    let mut said = Vec::new();
    if let Some(most) = day.busiest() {
        said.extend([say.dim("usually "), say.plain(few(day.usual().unwrap_or(0.0)))]);
        said.extend([say.dim("   most "), say.beats(most.most, false)]);
        said.push(say.dim(format!(" at {}", say.hour(most.at))));
    }
    let now = app.zone.show(app.seen());
    let when = move |at: f64| hour(app.zone.show(at), now);
    let at = move |at: f64| {
        let off = |minute: &&Minute| (minute.at + 30.0 - at).abs();
        let near = day.minutes.iter().min_by(|a, b| off(a).total_cmp(&off(b)));
        match near.filter(|minute| minute.there) {
            Some(minute) => vec![
                (few(minute.beats), ink(minute.beats), true),
                (format!(" at {}   {} at most", when(at), few(minute.most)), dim, false),
            ],
            None => vec![(format!("it did not run at {}", when(at)), dim, false)],
        }
    };
    let color = Box::new(move |part| ink(part * high));
    Some(Tile {
        name: "the day",
        said,
        end: vec![say.dim(format!("from {}", when(first)))],
        times,
        curves: vec![Curve { points: points.collect(), color, fills: true }],
        at: Box::new(at),
        visit: Visit::Along,
        seen,
    })
}

/// Its threads, by name, each as busy as it keeps a core.
fn workers(say: &Say<'_>, vivid: &Vivid) -> List {
    let head = vec![say.dim("threads")];
    let mut lines = vec![Line { ends: vec![(0, say.dim("of a core"))], ..Line::of("", head) }];
    let idle = vivid.workers.iter().filter(|worker| !worker.works());
    let idle: u32 = idle.map(|worker| worker.count).sum();
    lines.extend(vivid.workers.iter().filter(|worker| worker.works()).map(|worker| {
        let busy = (worker.share * 50.0).clamp(0.0, 1.0);
        let name = (worker.name.to_string(), say.theme.dim.mix(say.theme.text, busy), false);
        let count = if worker.count > 1 { format!(" ×{}", worker.count) } else { String::new() };
        let hot = warmth(say.theme, worker.share.min(1.0));
        let told = match worker.share * 100.0 {
            0.0..0.05 => say.dim("·"),
            share @ ..9.95 => {
                (format!("{share:.1}%"), say.theme.dim.mix(say.theme.text, busy), false)
            }
            share => (format!("{share:.0}%"), hot, false),
        };
        Line {
            key: worker.name.to_string(),
            bits: vec![name, say.dim(count)],
            ends: vec![(0, told)],
            act: None,
            bar: Some((worker.share, hot)),
        }
    }));
    if idle > 0 {
        let more = if lines.len() > 1 { "more " } else { "" };
        let told = match idle {
            1 => format!("one {more}does nothing"),
            idle => format!("{idle} {more}do nothing"),
        };
        // no thread has a name with a blank at its end
        lines.push(Line::of("idle ", vec![say.dim(told)]));
    }
    List { lines, bars: Some([22, 7]) }
}

/// Who it talks to by TCP, and how much comes and goes.
fn talks(say: &Say<'_>, vivid: &Vivid) -> List {
    if vivid.peers.is_empty() {
        return List::default();
    }
    let head = vec![say.dim("talks to")];
    let [into, out] = flows(say.theme).map(|color| say.theme.dim.mix(color, 0.7));
    let ends = vec![(0, ("sent".into(), out, false)), (12, ("received".into(), into, false))];
    let mut lines = vec![Line { ends, ..Line::of("", head) }];
    lines.extend(vivid.peers.iter().map(|peer| {
        let [into, out] = peer.pace;
        let ink = |by: f32| say.theme.dim.mix(say.theme.text, (by / 2000.0).clamp(0.0, 1.0));
        let told = |by: f32| match by {
            ..1.0 => say.dim("·"),
            by => (pace(by), ink(by), false),
        };
        let count = if peer.count > 1 { format!(" ×{}", peer.count) } else { String::new() };
        let name = (peer.peer.to_string(), ink(into + out), false);
        let ends = vec![(0, told(out)), (12, told(into))];
        Line { ends, ..Line::of(peer.peer.to_string(), vec![name, say.dim(count)]) }
    }));
    List { lines, bars: None }
}

/// Its processes, each of which has a page of its own.
fn members(say: &Say<'_>, vivid: &Vivid, about: Option<&About>, name: &Arc<str>) -> List {
    if vivid.members.is_empty() {
        return List::default();
    }
    let head = vec![say.dim("processes")];
    let ends = vec![(0, say.dim("of a core")), (12, say.dim("memory"))];
    let mut lines = vec![Line { ends, ..Line::of("", head) }];
    let kinds = about.map(|about| &about.kinds[..]).unwrap_or_default();
    lines.extend(vivid.members.iter().map(|member| {
        let kind = kinds.iter().find(|(pid, _)| *pid == member.pid).map(|(_, kind)| &**kind);
        let kind = match kind {
            _ if member.paused => "stands still",
            Some("") => "the first one",
            kind => kind.unwrap_or_default(),
        };
        let busy = (member.share * 50.0).clamp(0.0, 1.0);
        let ink = say.theme.dim.mix(say.theme.text, busy);
        let hot = warmth(say.theme, member.share.min(1.0));
        let told = match member.share * 100.0 {
            0.0..0.05 => say.dim("·"),
            share @ ..9.95 => (format!("{share:.1}%"), ink, false),
            share => (format!("{share:.0}%"), hot, false),
        };
        let pid = say.dim(format!("{:<9}", member.pid));
        let held = ink::memory(say.theme);
        let held = (bytes(member.held as u64), say.theme.dim.mix(held, 0.7), false);
        Line {
            ends: vec![(0, told), (12, held)],
            act: Some(Act::Process(name.clone(), member.pid)),
            bar: Some((member.share, hot)),
            ..Line::of(member.pid.to_string(), vec![pid, (kind.to_owned(), ink, false)])
        }
    }));
    List { lines, bars: Some([36, 23]) }
}

fn facts(
    say: &Say<'_>,
    about: Option<&About>,
    vivid: Option<&Vivid>,
    day: Option<&Day>,
    (name, only, tall): (&Arc<str>, Option<i32>, bool),
) -> List {
    let mut lines = Vec::new();
    let mut fact = |what: &str, value: String, act: Option<Act>| {
        if !value.is_empty() {
            let bits = vec![say.dim(format!("{what:NAMES$}")), say.plain(value)];
            lines.push(Line { act, ..Line::of(what, bits) });
        }
    };
    let Some(about) = about else { return List::default() };
    if only.is_some() {
        let many = say.app.load(name).map_or(1, |load| load.parts.len() as u32);
        let told = format!("{name}, {}", self::many(many, "process", "processes"));
        fact("part of", told, Some(Act::Choose(name.clone())));
    }
    for (nth, window) in about.windows.iter().take(2).enumerate() {
        let title = if window.title.is_empty() { "no title" } else { &window.title };
        let on = window.monitor.as_deref().map(|on| format!(", on {on}")).unwrap_or_default();
        let what = match (nth, window.within) {
            (0, true) => "runs in",
            (0, false) => "window",
            _ => "and",
        };
        fact(what, format!("{title}{on}"), Some(Act::Press('w')));
    }
    // what it holds is known of now only, and when it began is no news of a run before that
    let then = say.app.then().map(|then| then.at);
    let mut began = say.hour(about.began);
    if let Some((first, rest)) = about.parents.split_first() {
        began += &format!(" by {first}");
        rest.iter().for_each(|parent| began += &format!(", in {parent}"));
    }
    if let Some(unit) = &about.unit {
        began += &format!(", as the service {unit}");
    }
    if then.is_none_or(|then| then >= about.began) {
        fact("started", began, None);
    }
    let mut holds = many(about.files as u32, "file", "files") + " open";
    if about.files + about.links == 0 {
        // nobody has none at all: the system keeps that to itself
        holds = "only the system may know".to_owned();
    }
    if let Some(file) = vivid.and_then(Vivid::file) {
        let short = file.path.rsplit('/').next().unwrap_or(&file.path);
        // one that is at its end is written on
        let far = file.at as f32 / file.long.max(1) as f32 * 100.0;
        let far = if far < 99.5 { format!(", {far:.0}% through") } else { String::new() };
        holds = format!("{short}{far}, {holds}");
    }
    if then.is_none() {
        fact("files", holds, None);
    }
    if then.is_none() && !vivid.is_some_and(|vivid| vivid.knows_card) && !about.cards.is_empty() {
        let held = about.cards.iter().map(|(card, held)| format!("{} of {card}", bytes(*held)));
        // a tile with nothing in it would say less
        let told = held.collect::<Vec<_>>().join(", ") + "; how busy it keeps it is not told";
        fact("graphics", told, None);
    }
    let talks = vivid.and_then(Vivid::peer).map(|peer| peer.to_string());
    if vivid.is_some_and(|vivid| vivid.connections > 0) && !tall {
        fact("talks to", talks.unwrap_or_else(|| "nobody by TCP right now".to_owned()), None);
    }
    if let Some(all) = about.disk.filter(|all| then.is_none() && all.into + all.out > 0) {
        let told = format!("{} read and {} written so far", bytes(all.into), bytes(all.out));
        fact("disk", told, None);
    }
    fact("command", about.line.clone(), None);
    fact("folder", about.folder.clone(), None);
    if let Some(most) = day.and_then(Day::largest) {
        let told = format!("{} of memory at {}", bytes(most.held as u64), say.hour(most.at));
        fact("at most", told, Some(Act::Visit(most.at, Some(name.clone()))));
    }
    if let Some(Some(spent)) = &say.app.pages.battery
        && let Some((_, hours)) = spent.loads.iter().find(|(of, _)| of == name)
    {
        fact("battery", format!("about {hours:.1} Wh of {:.1}", spent.all), None);
    }
    List { lines, bars: None }
}
