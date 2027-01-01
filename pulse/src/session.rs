//! Each time a game was played, so that one can be held against the others: frames in, sessions
//! out. They are kept in a file of their own, which outlives the record of a day: a line each,
//! and only ever added to.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::record::{Frame, GAP};

/// Seconds without the game after which it was another time, and for which one is worth keeping.
const PAUSE: f64 = 900.0;
const SHORT: f64 = 120.0;
const FILE: &str = "games";

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub name: Arc<str>,
    /// By the clock on the wall.
    pub from: f64,
    pub to: f64,
    /// Seconds it was seen to run.
    pub played: f64,
    /// Frames a second, and how many by the slowest one in a hundred.
    pub rate: f32,
    pub low: f32,
    pub stutters: u32,
    /// The processor's degrees on the average.
    pub heat: Option<f32>,
    /// How busy the busiest graphics card was, 0 to 1, and its degrees.
    pub card: Option<f32>,
    pub warmth: Option<f32>,
}

impl Session {
    /// Stutters in ten minutes.
    pub fn stutter(&self) -> f32 {
        self.stutters as f32 / (self.played / 600.0).max(0.1) as f32
    }

    /// Whether the two are of the same time.
    fn is(&self, other: &Self) -> bool {
        self.name == other.name && self.from < other.to && other.from < self.to
    }

    fn line(&self) -> String {
        let maybe = |of: Option<f32>| of.map_or("-".to_owned(), |of| format!("{of:.3}"));
        let Self { from, to, played, rate, low, stutters, .. } = self;
        let (heat, card, warmth) = (maybe(self.heat), maybe(self.card), maybe(self.warmth));
        // the name last, as it may hold anything but the end of a line
        let name = self.name.replace(['\n', '\r'], " ");
        format!(
            "{from:.0} {to:.0} {played:.0} {rate:.1} {low:.1} {stutters} {heat} {card} {warmth} {name}\n"
        )
    }

    fn parse(line: &str) -> Option<Self> {
        let mut words = line.splitn(10, ' ');
        let mut word = || words.next();
        fn number<T: std::str::FromStr>(word: Option<&str>) -> Option<T> {
            word?.parse().ok()
        }
        let maybe = |word: Option<&str>| match word? {
            "-" => Some(None),
            word => word.parse().ok().map(Some),
        };
        Some(Self {
            from: number(word())?,
            to: number(word())?,
            played: number(word())?,
            rate: number(word())?,
            low: number(word())?,
            stutters: number(word())?,
            heat: maybe(word())?,
            card: maybe(word())?,
            warmth: maybe(word())?,
            name: word()?.into(),
        })
    }
}

/// A mean of what is known.
#[derive(Debug, Default)]
struct Mean(f64, u32);

impl Mean {
    fn add(&mut self, of: Option<f32>) {
        if let Some(of) = of {
            (self.0, self.1) = (self.0 + f64::from(of), self.1 + 1);
        }
    }

    fn get(&self) -> Option<f32> {
        (self.1 > 0).then(|| (self.0 / f64::from(self.1)) as f32)
    }
}

/// One that may still go on.
#[derive(Debug)]
struct Open {
    name: Arc<str>,
    from: f64,
    to: f64,
    played: f64,
    stutters: u32,
    rate: Mean,
    low: Mean,
    heat: Mean,
    card: Mean,
    warmth: Mean,
}

impl Open {
    fn session(&self) -> Option<Session> {
        (self.played >= SHORT).then(|| Session {
            name: self.name.clone(),
            from: self.from,
            to: self.to,
            played: self.played,
            rate: self.rate.get().unwrap_or(0.0),
            low: self.low.get().unwrap_or(0.0),
            stutters: self.stutters,
            heat: self.heat.get(),
            card: self.card.get(),
            warmth: self.warmth.get(),
        })
    }
}

/// Follows the frames, and answers each time a game was played when that is over.
#[derive(Debug, Default)]
pub struct Tally {
    open: Vec<Open>,
    last: f64,
}

impl Tally {
    pub fn take(&mut self, frame: &Frame) -> Vec<Session> {
        let over = self.open.extract_if(.., |open| frame.at - open.to > PAUSE);
        let over = over.filter_map(|open| open.session()).collect();
        let passed = frame.at - self.last;
        let passed = if passed > GAP { 0.0 } else { passed };
        self.last = frame.at;
        let busiest = frame.cards.iter().filter_map(|(_, doing)| *doing);
        let busiest = busiest.max_by_key(|doing| doing.busy);
        for game in &frame.games {
            let known = self.open.iter().position(|open| open.name == game.name);
            let known = known.unwrap_or_else(|| {
                let mean = Mean::default;
                self.open.push(Open {
                    name: game.name.clone(),
                    from: frame.at,
                    to: frame.at,
                    played: 0.0,
                    stutters: 0,
                    rate: mean(),
                    low: mean(),
                    heat: mean(),
                    card: mean(),
                    warmth: mean(),
                });
                self.open.len() - 1
            });
            let open = &mut self.open[known];
            (open.to, open.played) = (frame.at, open.played + passed);
            open.stutters += game.stutters;
            open.rate.add(Some(game.rate));
            open.low.add(Some(game.low));
            open.heat.add(frame.heat);
            open.card.add(busiest.and_then(|card| card.busy).map(|busy| f32::from(busy) / 100.0));
            open.warmth.add(busiest.and_then(|card| card.heat).map(|heat| heat as f32 / 1000.0));
        }
        over
    }

    /// Those that may still go on, as far as they went.
    pub fn open(&self) -> Vec<Session> {
        self.open.iter().filter_map(Open::session).collect()
    }
}

/// Those that are known: by the file, and by the record of the last day.
#[derive(Debug)]
pub struct Book {
    file: PathBuf,
    tally: Tally,
    known: Vec<Session>,
}

impl Book {
    /// Of the folder that the record is in.
    pub fn open(folder: &Path) -> Self {
        let file = folder.join(FILE);
        let text = fs::read(&file).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        let known = text.lines().filter_map(Session::parse).collect();
        Self { file, tally: Tally::default(), known }
    }

    /// Takes in a frame. What is over by it is answered, if it was not known yet.
    pub fn take(&mut self, frame: &Frame) -> Vec<Session> {
        let mut over = self.tally.take(frame);
        over.retain(|over| !self.known.iter().any(|known| known.is(over)));
        self.known.extend(over.iter().cloned());
        over
    }

    /// The same, and writes it down. Only who writes the record may.
    pub fn write(&mut self, frame: &Frame) -> io::Result<()> {
        let over = self.take(frame);
        if over.is_empty() {
            return Ok(());
        }
        let mut options = OpenOptions::new();
        let mut file = options.create(true).append(true).mode(0o600).open(&self.file)?;
        over.iter().try_for_each(|session| file.write_all(session.line().as_bytes()))
    }

    /// All of them, the newest first.
    pub fn all(&self) -> Vec<Session> {
        let mut all = self.known.clone();
        let open = self.tally.open();
        all.extend(open.into_iter().filter(|open| !self.known.iter().any(|known| known.is(open))));
        all.sort_by(|a, b| b.from.total_cmp(&a.from));
        all
    }
}

/// What is usual for a game: the middle of all but one of them. None for fewer than two others.
pub fn usual(all: &[Session], of: &Session, what: impl Fn(&Session) -> Option<f32>) -> Option<f32> {
    let others = all.iter().filter(|other| other.name == of.name && other.from != of.from);
    let mut others: Vec<f32> = others.filter_map(what).collect();
    others.sort_by(f32::total_cmp);
    (others.len() > 1).then(|| others[others.len() / 2])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{Gait, Spell};
    use crate::read::tests::Folder;
    use crate::read::vitals::Doing;

    fn frame(at: f64, game: Option<(&str, f32)>) -> Frame {
        let played = |(name, rate): (&str, f32)| Spell {
            name: name.into(),
            refresh: 165.0,
            rate,
            low: rate / 2.0,
            usual: 0.01,
            gait: Gait::Even,
            stutters: 1,
            waits: vec![0.01],
        };
        let card = Doing { busy: Some(90), heat: Some(70_000), held: None, ..Doing::default() };
        let cards = vec![("AMD", None), ("NVIDIA", Some(card))];
        let games = game.map(played).into_iter().collect();
        Frame { at, heat: Some(80.0), cards, games, ..Frame::default() }
    }

    /// `minutes` of a game from `at`, and then as many without one.
    fn play(at: f64, name: &str, rate: f32, minutes: u32) -> Vec<Frame> {
        let on = (0..minutes * 12).map(|n| f64::from(n) * 5.0 + at);
        let end = at + f64::from(minutes) * 60.0;
        let on = on.map(|at| frame(at, Some((name, rate))));
        on.chain((0..200).map(|n| frame(end + f64::from(n) * 5.0, None))).collect()
    }

    #[test]
    fn a_game_s_session_is_written_once_and_read_again() {
        let folder = Folder::new("games");
        let frames = play(1000.0, "Quake II: a b", 120.0, 30);
        let mut book = Book::open(&folder.0);
        frames.iter().for_each(|frame| book.write(frame).unwrap());
        let [session] = &book.all()[..] else { panic!("{:?}", book.all()) };
        assert_eq!((session.rate, session.low, session.stutters), (120.0, 60.0, 360));
        assert_eq!(
            (session.card, session.warmth, session.heat),
            (Some(0.9), Some(70.0), Some(80.0))
        );
        assert!((session.played - 1800.0).abs() < 6.0 && (session.stutter() - 120.0).abs() < 1.0);
        // whoever comes later finds it, and the record that still has it adds no second one
        let mut again = Book::open(&folder.0);
        assert_eq!(again.all(), [Session { to: session.to, ..session.clone() }]);
        frames.iter().skip(40).for_each(|frame| again.write(frame).unwrap());
        assert_eq!(again.all().len(), 1);
        assert_eq!(fs::read_to_string(folder.0.join(FILE)).unwrap().lines().count(), 1);
    }

    #[test]
    fn a_short_look_at_a_game_is_no_session_and_a_running_one_is() {
        let folder = Folder::new("short");
        let mut book = Book::open(&folder.0);
        play(1000.0, "Quake", 60.0, 1).iter().for_each(|frame| book.write(frame).unwrap());
        assert_eq!(book.all(), []);
        play(9000.0, "Quake", 60.0, 5)[..60].iter().for_each(|frame| book.write(frame).unwrap());
        assert_eq!(book.all().len(), 1, "it still goes on");
        assert!(!folder.0.join(FILE).exists());
    }

    #[test]
    fn what_is_usual_is_told_by_the_other_times() {
        let session = |from: f64, name: &str, rate: f32| {
            let line = format!("{from} {} 600 {rate} 50.0 3 - - - {name}", from + 600.0);
            Session::parse(&line).unwrap()
        };
        let all = [
            session(5.0, "a", 30.0),
            session(4.0, "a", 100.0),
            session(3.0, "b", 10.0),
            session(2.0, "a", 120.0),
            session(1.0, "a", 110.0),
        ];
        assert_eq!(usual(&all, &all[0], |of| Some(of.rate)), Some(110.0));
        assert_eq!(usual(&all, &all[2], |of| Some(of.rate)), None);
        assert_eq!(Session::parse("what is this"), None);
    }
}
