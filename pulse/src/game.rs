//! The game on the screen: when each of its frames was shown, which xic tells over its control
//! socket, and what that says of how it runs.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;

use crate::xic;

/// Seconds of its frames that are kept.
pub const KEPT: f64 = 12.0;
/// Seconds its rate is counted over: long enough to be a whole number that stands still.
const RATE: f64 = 2.0;
/// Without a new frame for so many seconds it does not run, and after so many it is forgotten.
const STILL: f64 = 8.0;
const GONE: f64 = 60.0;
/// A wait is a stutter that is so many times the usual one, and can be seen at all, in seconds.
const LATE: f32 = 2.5;
const SEEN: f32 = 0.025;
/// How much one wait differs from the next, as a part of the usual one, when it is uneven.
const UNEVEN: f32 = 0.35;
/// Looks to leave out after nobody answered, and after a xic that knows nothing of games did.
const NOBODY: u32 = 10;
const UNKNOWN: u32 = 120;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// When it was shown, in seconds since 1970.
    pub at: f64,
    /// How long after the one before, in seconds. None where the game was not seen in between.
    pub wait: Option<f32>,
    /// How many the game drew for it: a display shows no more than it refreshes.
    pub drawn: u16,
}

/// A game as xic tells of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    pub name: Arc<str>,
    /// Refreshes a second of its display, 0 if that is not known.
    pub refresh: f32,
    /// The oldest first, each with when it was by xic's own clock, in microseconds: by that one
    /// knows it again.
    pub frames: Vec<(f64, Frame)>,
}

/// A text as Rust writes it between quotes, and what follows it.
fn quoted(text: &str) -> Option<(String, &str)> {
    let mut inside = String::new();
    let mut letters = text.strip_prefix('"')?.char_indices();
    while let Some((at, letter)) = letters.next() {
        match letter {
            '"' => return Some((inside, &text[at + 2..])),
            '\\' => match letters.next()?.1 {
                'u' => {
                    let code: String =
                        letters.by_ref().map(|(_, c)| c).take_while(|c| *c != '}').collect();
                    let code = u32::from_str_radix(code.strip_prefix('{')?, 16).ok()?;
                    inside.push(char::from_u32(code)?);
                }
                'n' | 'r' | 't' | '0' => inside.push(' '),
                other => inside.push(other),
            },
            other => inside.push(other),
        }
    }
    None
}

/// The games in an answer that was given when the clock on the wall said `wall`.
pub fn parse(said: &str, wall: f64) -> Vec<Game> {
    let mut lines = said.lines();
    let first = lines.next().and_then(|line| line.strip_prefix("now ")?.parse::<f64>().ok());
    let Some(now) = first else { return Vec::new() };
    let mut games = Vec::new();
    while let Some(line) = lines.next() {
        let Some(names) = line.strip_prefix("game ") else { continue };
        let named = quoted(names).and_then(|(id, rest)| Some((id, quoted(rest.trim_start())?.0)));
        let Some((id, title)) = named else { continue };
        let of = |line: Option<&str>, what: &str| {
            line.and_then(|line| line.strip_prefix(what).map(str::to_owned))
        };
        let refresh = of(lines.next(), "refresh ").and_then(|ns| ns.parse::<f32>().ok());
        let Some(shown) = of(lines.next(), "shown ") else { continue };
        let mut words = shown.split(' ');
        // it has gone out of sight where that is 0
        let last = words.next().and_then(|at| at.parse::<f64>().ok()).filter(|at| *at > 0.0);
        let Some(mut told) = last else { continue };
        let mut frames = Vec::new();
        for word in words.rev() {
            let (wait, drawn) = word.split_once('x').unwrap_or((word, "1"));
            let (Ok(wait), Ok(drawn)) = (wait.parse::<u32>(), drawn.parse()) else { break };
            let seen = wait > 0;
            let at = wall - (now - told) / 1e6;
            frames.push((told, Frame { at, wait: seen.then_some(wait as f32 / 1e6), drawn }));
            if !seen {
                break;
            }
            told -= f64::from(wait);
        }
        frames.reverse();
        let name = [title.trim(), id.trim(), "a game"].into_iter().find(|name| !name.is_empty());
        let refresh = refresh.filter(|ns| *ns > 0.0).map_or(0.0, |ns| 1e9 / ns);
        games.push(Game { name: name.unwrap_or_default().into(), refresh, frames });
    }
    games
}

/// Asks the xic one is in.
#[derive(Default)]
pub struct Asker {
    socket: Option<PathBuf>,
    /// Looks it leaves out yet.
    rest: u32,
}

impl Asker {
    pub fn new(socket: Option<PathBuf>) -> Self {
        Self { socket, rest: 0 }
    }

    /// The games it knows. `wall` is asked for the time once there is an answer.
    pub fn ask(&mut self, wall: impl Fn() -> f64) -> Vec<Game> {
        let Some(socket) = &self.socket else { return Vec::new() };
        if self.rest > 0 {
            self.rest -= 1;
            return Vec::new();
        }
        match xic::ask(socket, "frames") {
            Ok(Some(said)) => return parse(&said, wall()),
            Ok(None) => self.rest = UNKNOWN,
            Err(_) => self.rest = NOBODY,
        }
        Vec::new()
    }
}

/// How evenly its frames come.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Gait {
    #[default]
    Even,
    Uneven,
    Stutters,
}

impl Gait {
    pub const ALL: [Self; 3] = [Self::Even, Self::Uneven, Self::Stutters];

    pub fn name(self) -> &'static str {
        match self {
            Self::Even => "even",
            Self::Uneven => "uneven",
            Self::Stutters => "stutters",
        }
    }
}

/// How a game runs, by its last seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Play {
    pub name: Arc<str>,
    pub refresh: f32,
    /// Frames a second it draws, and how many it would if all were as late as the slowest one in
    /// a hundred.
    pub rate: f32,
    pub low: f32,
    /// The wait that half of them stay under, in seconds.
    pub usual: f32,
    pub gait: Gait,
    /// The newest last.
    pub frames: VecDeque<Frame>,
    /// It is out of sight, or shows nothing new: all of this is from when it did.
    pub away: bool,
    /// When the newest was by xic's clock.
    known: f64,
}

impl Play {
    fn new(name: Arc<str>) -> Self {
        let (refresh, rate, low, usual, known) = (0.0, 0.0, 0.0, 0.0, f64::MIN);
        let (gait, frames) = (Gait::Even, VecDeque::new());
        Self { name, refresh, rate, low, usual, gait, frames, away: false, known }
    }

    /// The games that are played now, after those before: each keeps its place.
    pub fn follow_all(before: Vec<Self>, mut games: Vec<Game>, now: f64) -> Vec<Self> {
        let known = before.into_iter().filter_map(|play| {
            let found = games.iter().position(|game| game.name == play.name);
            let game = found.map(|found| games.remove(found));
            Self::follow(Some(play), game, now)
        });
        let mut all: Vec<Self> = known.collect();
        all.extend(games.into_iter().filter_map(|game| Self::follow(None, Some(game), now)));
        all
    }

    /// What is played now, after what was before. One that went out of sight is kept for a while:
    /// who looks at pulse on the same screen wants to know how it ran.
    fn follow(before: Option<Self>, game: Option<Game>, now: f64) -> Option<Self> {
        let newest = game.as_ref().and_then(|game| game.frames.last());
        let Some(&(newest, last)) = newest.filter(|(_, last)| last.at > now - STILL) else {
            let seen = |play: &Self| play.frames.back().is_some_and(|last| last.at > now - GONE);
            return before.filter(seen).map(|play| Self { away: true, ..play });
        };
        let game = game?;
        let same = before.filter(|play| play.name == game.name);
        let mut play = same.unwrap_or_else(|| Self::new(game.name));
        // its waits are cut to whole microseconds, so one it knows may be off by some of them
        let fresh = game.frames.iter().filter(|(told, _)| *told > play.known + 1000.0);
        play.frames.extend(fresh.map(|(_, frame)| *frame));
        (play.refresh, play.known, play.away) = (game.refresh, newest, false);
        play.frames.retain(|frame| frame.at > last.at.min(now) - KEPT);
        play.judge(now);
        Some(play)
    }

    fn judge(&mut self, now: f64) {
        let mut waits: Vec<f32> = self.frames.iter().filter_map(|frame| frame.wait).collect();
        waits.sort_by(f32::total_cmp);
        let Some(&usual) = waits.get(waits.len() / 2) else { return };
        self.usual = usual;
        let slow = &waits[waits.len() - waits.len().div_ceil(100)..];
        self.low = slow.len() as f32 / slow.iter().sum::<f32>().max(1e-4);
        let (mut drawn, mut passed) = (0u32, 0.0);
        for frame in self.frames.iter().rev().take_while(|frame| frame.at > now - RATE) {
            drawn += frame.wait.map_or(0, |_| u32::from(frame.drawn));
            passed += frame.wait.unwrap_or(0.0);
        }
        // the one that is waited for counts once it is late
        let waited = self.frames.back().map_or(0.0, |last| (now - last.at) as f32);
        passed += if waited > usual * 2.0 { waited } else { 0.0 };
        self.rate = if passed > 0.0 { drawn as f32 / passed } else { 0.0 };
        self.low = self.low.min(self.rate);
        let lately = self.frames.iter().rev().take_while(|frame| frame.at > now - 5.0);
        let lately: Vec<f32> = lately.filter_map(|frame| frame.wait).collect();
        let apart: f32 = lately.windows(2).map(|pair| (pair[0] - pair[1]).abs()).sum();
        self.gait = match apart / usual / lately.len().max(1) as f32 {
            _ if lately.iter().any(|wait| self.is_stutter(*wait)) => Gait::Stutters,
            UNEVEN.. => Gait::Uneven,
            _ => Gait::Even,
        };
    }

    pub fn is_stutter(&self, wait: f32) -> bool {
        wait >= SEEN && wait > self.usual * LATE
    }

    /// How bad a wait is, 0 to 1: as late as a stutter is half of it.
    pub fn late(&self, wait: f32) -> f32 {
        let over = (wait / self.usual.max(1e-3) - 1.4) / (LATE - 1.4);
        // what nobody can see is not bad, however much later than usual it is
        let seen = (wait / SEEN).powi(2).min(1.0);
        (over * 0.5 * seen).clamp(0.0, 1.0)
    }

    /// The stutters since a time: when each ended, and how long it was.
    pub fn stutters(&self, since: f64) -> impl Iterator<Item = (f64, f32)> {
        let frames = self.frames.iter().filter(move |frame| frame.at > since);
        let late = frames.filter_map(|frame| Some((frame.at, frame.wait?)));
        late.filter(|(_, wait)| self.is_stutter(*wait))
    }
}

/// Pieces of a second that are told apart in the record.
const PIECE: f64 = 0.25;

/// What is kept of some seconds of a game.
#[derive(Clone, Debug, PartialEq)]
pub struct Spell {
    pub name: Arc<str>,
    pub refresh: f32,
    pub rate: f32,
    pub low: f32,
    pub usual: f32,
    pub gait: Gait,
    pub stutters: u32,
    /// The longest wait that ended in each quarter of a second, in seconds; 0 where none did.
    pub waits: Vec<f32>,
}

impl Spell {
    /// Of the `long` seconds up to `at`.
    pub fn of(play: &Play, at: f64, long: f64) -> Self {
        let mut waits = vec![0.0f32; (long / PIECE) as usize];
        for frame in play.frames.iter().filter(|frame| frame.at > at - long) {
            let piece = ((frame.at - (at - long)) / PIECE) as usize;
            if let (Some(longest), Some(wait)) = (waits.get_mut(piece), frame.wait) {
                *longest = longest.max(wait);
            }
        }
        let stutters = play.stutters(at - long).take_while(|(late, _)| *late <= at).count() as u32;
        let Play { refresh, rate, low, usual, gait, .. } = *play;
        Self { name: play.name.clone(), refresh, rate, low, usual, gait, stutters, waits }
    }

    /// The longest of its stutters, in seconds; 0 where it had none.
    pub fn stutter(&self) -> f32 {
        if self.stutters == 0 { 0.0 } else { self.waits.iter().copied().fold(0.0, f32::max) }
    }

    /// Its frames as far as they are known, for the seconds up to `at`: the longest of each
    /// piece, among others as usual.
    fn frames(&self, at: f64) -> impl Iterator<Item = Frame> {
        let from = at - self.waits.len() as f64 * PIECE;
        let waits = self.waits.iter().enumerate().filter(|(_, wait)| **wait > 0.0);
        waits.flat_map(move |(piece, &longest)| {
            let all = [(0.1, self.usual), (0.5, longest), (0.9, self.usual)];
            all.map(|(part, wait)| {
                let at = from + (piece as f64 + part) * PIECE;
                Frame { at, wait: Some(wait), drawn: 1 }
            })
        })
    }

    /// The game as it ran at the last of these, each with the time it ends at.
    pub fn play<'a>(spells: impl Iterator<Item = (f64, &'a Spell)>, now: f64) -> Option<Play> {
        let mut play: Option<Play> = None;
        for (at, spell) in spells {
            let known = play.take().filter(|play| play.name == spell.name);
            let mut next = known.unwrap_or_else(|| Play::new(spell.name.clone()));
            (next.refresh, next.rate, next.low) = (spell.refresh, spell.rate, spell.low);
            (next.usual, next.gait) = (spell.usual, spell.gait);
            next.frames.extend(spell.frames(at).filter(|frame| frame.at <= now));
            play = Some(next);
        }
        play
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What xic says of a game 1 s before `now`, with these waits in microseconds.
    fn said(waits: &str) -> String {
        let names = r#""steam_app_1" "Quake \"II\" \u{200b}é""#;
        format!("now 5000000\ngame {names}\nrefresh 6060606\nshown 4000000 {waits}\n")
    }

    #[test]
    fn what_xic_says_is_read_with_the_time_on_the_wall() {
        let games = parse(&said("9 0 10000 20000x3"), 100.0);
        let [game] = &games[..] else { panic!("{games:?}") };
        assert_eq!((&*game.name, game.refresh.round()), ("Quake \"II\" \u{200b}é", 165.0));
        let frame = |at: f64, wait, drawn| (at, wait, drawn);
        let frames: Vec<_> = game
            .frames
            .iter()
            .map(|(_, f)| ((f.at * 1e3).round() / 1e3, f.wait, f.drawn))
            .collect();
        // what was before it went out of sight is no part of how it runs
        let told = [frame(98.97, None, 1), frame(98.98, Some(0.01), 1), frame(99.0, Some(0.02), 3)];
        assert_eq!(frames, told);
    }

    #[test]
    fn what_is_no_such_answer_is_no_game() {
        let hidden = said("").replace("4000000 ", "0 0 5000");
        for said in ["", "now", "now 5\n", "now 5\ngame \"a", "now 5\ngame \"a\" \"b\"", &hidden] {
            assert_eq!(parse(said, 1.0), [], "{said}");
        }
        let odd = parse("now 5\ngame \"a\" \"\"\nrefresh 0\nshown 5 0 x 7xx2 4\nmore\n", 1.0);
        assert_eq!((&*odd[0].name, odd[0].refresh, odd[0].frames.len()), ("a", 0.0, 1));
    }

    /// As they come from xic.
    fn told(frames: impl IntoIterator<Item = Frame>) -> Vec<(f64, Frame)> {
        frames.into_iter().map(|frame| (frame.at * 1e6 + 9e9, frame)).collect()
    }

    /// Looks at a game once a second that waits so long for each frame, by its number.
    fn played(seconds: u32, wait: impl Fn(u32) -> f32) -> Play {
        let (mut at, mut frames, mut number) = (0.0, Vec::new(), 0);
        let mut play = None;
        for second in 1..=seconds {
            while at < f64::from(second) {
                frames.push(Frame { at, wait: (number > 0).then(|| wait(number)), drawn: 1 });
                number += 1;
                at += f64::from(wait(number));
            }
            // xic tells the newest again and again
            let newest = frames[frames.len().saturating_sub(1000)..].to_vec();
            let game = Game { name: "Quake".into(), refresh: 165.0, frames: told(newest) };
            play = Play::follow(play, Some(game), f64::from(second));
        }
        play.unwrap()
    }

    #[test]
    fn a_game_is_judged_by_its_last_seconds() {
        let even = played(20, |_| 1.0 / 100.0);
        assert!((even.rate - 100.0).abs() < 1.0 && (even.low - 100.0).abs() < 1.0, "{even:?}");
        assert_eq!(even.gait, Gait::Even);
        let seen = even.frames.iter().filter_map(|frame| frame.wait).count();
        assert!((1190..=1210).contains(&seen), "each once, and twelve seconds of them: {seen}");
        // a hundred on a display that shows a hundred and sixty-five
        let uneven = played(
            20,
            |n| if n % 3 == 0 { 2.0 } else { 1.5 } / 165.0 * f32::from(1 + (n % 2) as u8) / 1.5,
        );
        assert_eq!(uneven.gait, Gait::Uneven);
        let stutters = played(20, |n| if n % 300 == 299 { 0.08 } else { 0.01 });
        assert_eq!(stutters.gait, Gait::Stutters);
        assert!(stutters.low < 60.0 && stutters.rate > 90.0, "{stutters:?}");
        assert!(stutters.stutters(10.0).all(|(_, wait)| wait == 0.08));
        assert_eq!(stutters.stutters(10.0).count(), 3);
    }

    #[test]
    fn one_that_is_gone_is_played_no_more_and_one_that_hangs_gets_slower() {
        let play = played(5, |_| 0.01);
        let game = Game {
            name: "Quake".into(),
            refresh: 165.0,
            frames: told(play.frames.iter().copied()),
        };
        let hung = Play::follow(Some(play.clone()), Some(game.clone()), 6.0).unwrap();
        assert!((40.0..60.0).contains(&hung.rate), "{}", hung.rate);
        // it stands still, or is out of sight: what is known of it stays for a while
        for (game, now) in [(Some(game), 14.0), (None, 5.5)] {
            let left = Play::follow(Some(play.clone()), game.clone(), now).unwrap();
            assert!(left.away && left.rate == play.rate && left.frames == play.frames);
            assert_eq!(Play::follow(Some(left), game, 66.0), None);
        }
    }

    #[test]
    fn what_is_kept_of_it_has_the_stutters_where_they_were() {
        let play = played(20, |n| if n == 1700 { 0.12 } else { 0.01 });
        let spells = [10.0, 15.0, 20.0].map(|at| (at, Spell::of(&play, at, 5.0)));
        let told = spells.each_ref().map(|(_, spell)| (spell.stutters, spell.stutter()));
        assert_eq!(told, [(0, 0.0), (0, 0.0), (1, 0.12)]);
        let again = Spell::play(spells.iter().map(|(at, spell)| (*at, spell)), 20.0).unwrap();
        assert_eq!((again.rate, again.usual), (play.rate, play.usual));
        let (then, now): (Vec<_>, Vec<_>) =
            (play.stutters(0.0).collect(), again.stutters(0.0).collect());
        assert!(
            then.len() == 1 && now.len() == 1 && (then[0].0 - now[0].0).abs() < 0.25,
            "{then:?} {now:?}"
        );
        assert_eq!(Spell::play([].into_iter(), 20.0), None);
    }
}
