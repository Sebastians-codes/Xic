//! What takes longer than a frame is done beside the screen: asking about a program, reading a
//! day's record through, and having systemd or xiq do something. One thread does all of it, one
//! after the other.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use qxtui::core::{Toast, ToastKind};

use super::Msg;
use super::vivid::Who;
use crate::about::{self, About, Question};
use crate::away::{Event, Events};
use crate::body::LOOK;
use crate::day::Day;
use crate::drain::{Drain, Spent};
use crate::end::Target;
use crate::home;
use crate::links::Links;
use crate::live::{self, Live};
use crate::read::vitals::{self, Cell};
use crate::record::Shared;
use crate::session::{Book, Session};
use crate::{slow, xic};

/// How often what a page shows is looked at again, and a program that is looked at: that is live.
const AGAIN: Duration = Duration::from_secs(1);
const LIVE: Duration = Duration::from_millis((LOOK * 1e3) as u64);
/// Two looks make the first figures: the second one comes soon.
const SOON: Duration = Duration::from_millis(150);
/// Of so many looks at a program one reads what hardly changes, and one what it did that day.
const FACTS: u32 = 4;
const DAYS: u32 = 10;
/// Frames that are read while nobody else can use the record.
const MANY: usize = 400;
/// And what happened, which the timeline shows, while nothing else does.
const NOW_AND_THEN: Duration = Duration::from_secs(60);
/// The file that says when somebody was last here.
const HERE: &str = "here";

/// What a page shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Want {
    About(Question),
    Away,
    Battery,
    Games,
}

#[derive(Debug)]
pub enum Errand {
    /// What is shown now, and is to be told again and again; or nothing.
    Show(Option<Want>),
    /// To the window of a program, or the next one of it.
    Window(Question),
    /// A program is to have so many hundredths of a thread at most, or as much as it likes.
    Hold { name: Arc<str>, targets: Vec<Target>, limit: Option<u32> },
    /// Somebody is here at this time.
    Here(f64),
    /// Somebody is back who was last here then.
    Back(f64),
    /// The record was read for the first time.
    Read,
}

/// What a page is told.
#[derive(Debug)]
pub enum Told {
    /// Nothing, if that program runs no more.
    About(Who, Option<Box<About>>),
    Day(Day),
    /// What it did just now, at a time on the wall.
    Live(Who, f64, Box<Live>),
    Away(Vec<Event>),
    /// What happened since a time.
    Missed(f64, Vec<Event>),
    /// What was taken of it, and what it is like.
    Battery(Option<Spent>, Option<Cell>),
    Games(Vec<Session>),
}

pub struct Runner<P: FnMut(Msg) -> bool> {
    pub proc: PathBuf,
    /// The folder of the record.
    pub folder: Option<PathBuf>,
    pub record: Shared,
    /// Where the battery says how large it is.
    pub sys: Option<PathBuf>,
    /// The folder that is written as `~`.
    pub home: Option<String>,
    /// The sockets of xic and xiq.
    pub xic: Option<PathBuf>,
    pub xiq: Option<PathBuf>,
    /// Takes an answer, and says whether anybody is still there for it.
    pub post: P,
    past: Past,
    day: Option<(Day, f64)>,
    want: Option<Want>,
    /// The program that is looked at, how often it was, and when what is shown is next.
    watch: live::Watch,
    links: Links,
    looks: u32,
    next: Instant,
    began: Instant,
    /// The record is there, and who is back waits for it.
    read: bool,
    back: Option<f64>,
    /// The window that was last gone to.
    gone: Option<u32>,
}

/// What is known of the record, as far as it was read.
#[derive(Default)]
struct Past {
    upto: f64,
    events: Events,
    drain: Drain,
    cell: Option<Cell>,
    book: Option<Book>,
}

impl<P: FnMut(Msg) -> bool> Runner<P> {
    pub fn new(proc: PathBuf, folder: Option<PathBuf>, record: Shared, post: P) -> Self {
        let now = Instant::now();
        Self {
            watch: live::Watch::new(proc.clone()),
            proc,
            folder,
            record,
            sys: None,
            home: None,
            xic: None,
            xiq: None,
            post,
            past: Past::default(),
            day: None,
            want: None,
            links: Links::default(),
            looks: 0,
            next: now,
            began: now,
            read: false,
            back: None,
            gone: None,
        }
    }

    /// When somebody was last here, as far as that is known.
    pub fn last_here(&self) -> Option<f64> {
        let text = std::fs::read_to_string(self.folder.as_ref()?.join(HERE)).ok()?;
        text.trim().parse().ok()
    }

    pub fn run(mut self, errands: &Receiver<Errand>) {
        loop {
            let wait = self.next.saturating_duration_since(Instant::now());
            let goes_on = match errands.recv_timeout(wait) {
                Ok(first) => {
                    let mut all: VecDeque<Errand> = [first].into();
                    all.extend(errands.try_iter());
                    self.all(all)
                }
                Err(RecvTimeoutError::Timeout) => self.show(),
                Err(RecvTimeoutError::Disconnected) => false,
            };
            if !goes_on {
                return;
            }
        }
    }

    fn all(&mut self, errands: VecDeque<Errand>) -> bool {
        let shows = errands.iter().filter(|errand| matches!(errand, Errand::Show(_))).count();
        let mut before = 0;
        errands.into_iter().all(|errand| match errand {
            Errand::Show(want) => {
                before += 1;
                // of several that came meanwhile only the last one is still on the screen
                let who = |want: &Option<Want>| match want {
                    Some(Want::About(of)) => Some((of.name.clone(), of.only)),
                    _ => None,
                };
                let same = who(&want).is_some_and(|new| Some(new) == who(&self.want));
                self.want = want;
                // processes come and go: that is no other program, and it is looked at anyway
                before < shows || same || {
                    self.looks = 0;
                    self.show()
                }
            }
            Errand::Window(question) => {
                let said = self.visit(&question);
                said.is_ok() || self.say(ToastKind::Warning, said.err().unwrap_or_default())
            }
            Errand::Hold { name, targets, limit } => {
                let held = slow::hold(&self.proc, &targets, limit);
                let (kind, text) = match (held, limit) {
                    (Ok(()), Some(limit)) => {
                        (ToastKind::Success, format!("{name} gets at most {}", much(limit)))
                    }
                    (Ok(()), None) => {
                        (ToastKind::Success, format!("{name} takes what it likes again"))
                    }
                    (Err(why), _) => {
                        (ToastKind::Error, format!("{name} could not be held back: {why}"))
                    }
                };
                self.say(kind, text)
            }
            Errand::Here(at) => {
                if let Some(folder) = &self.folder {
                    // not to know it only means that less is told
                    let _ = std::fs::write(folder.join(HERE), format!("{at:.0}\n"));
                }
                true
            }
            Errand::Back(since) => {
                self.back = Some(since);
                self.greet()
            }
            Errand::Read => {
                self.read = true;
                self.greet() && (self.want.is_some() || self.show())
            }
        })
    }

    /// Tells who is back what happened meanwhile, once that is known.
    fn greet(&mut self) -> bool {
        let Some(since) = self.back.take_if(|_| self.read) else { return true };
        self.follow();
        let events = self.past.events.all().into_iter().filter(|event| event.to > since);
        self.tell(Told::Missed(since, events.collect()))
    }

    fn tell(&mut self, told: Told) -> bool {
        (self.post)(Msg::Told(told))
    }

    fn say(&mut self, kind: ToastKind, text: String) -> bool {
        (self.post)(Msg::Say(Toast { kind, text, ..Toast::default() }))
    }

    /// Reads what is new in the record.
    fn follow(&mut self) {
        let past = &mut self.past;
        if let Some(sys) = self.sys.as_deref().filter(|_| past.cell.is_none()) {
            past.cell = vitals::cell(sys);
            past.drain.whole = past.cell.map(|cell| cell.whole);
        }
        let book = past.book.get_or_insert_with(|| {
            Book::open(self.folder.as_deref().unwrap_or(std::path::Path::new("/nowhere")))
        });
        loop {
            let record = self.record.read().unwrap_or_else(PoisonError::into_inner);
            let frames = record.after(past.upto, MANY);
            drop(record);
            let Some(last) = frames.last() else { return };
            past.upto = last.at;
            for frame in &frames {
                past.events.take(frame);
                past.drain.take(frame);
                book.take(frame);
            }
        }
    }

    /// Tells what is shown, and says when that is next.
    fn show(&mut self) -> bool {
        let every = match &self.want {
            None => NOW_AND_THEN,
            Some(Want::About(_)) if self.looks == 0 => SOON,
            Some(Want::About(_)) => LIVE,
            Some(_) => AGAIN,
        };
        // as often as it says, however long it takes; after a sleep not all at once
        self.next = if self.looks == 0 { Instant::now() } else { self.next } + every;
        self.next = self.next.max(Instant::now());
        let looks = self.looks;
        self.looks += 1;
        let told = match self.want.clone() {
            None if !self.read => return true,
            Some(Want::About(question)) => return self.show_program(question, looks),
            Some(Want::Battery) => {
                self.follow();
                Told::Battery(self.past.drain.spent(), self.past.cell)
            }
            Some(Want::Games) => {
                self.follow();
                Told::Games(self.past.book.as_ref().map(Book::all).unwrap_or_default())
            }
            None | Some(Want::Away) => {
                self.follow();
                Told::Away(self.past.events.all())
            }
        };
        self.tell(told)
    }

    /// What is quickly known comes first.
    fn show_program(&mut self, question: Question, looks: u32) -> bool {
        let who = (question.name.clone(), question.only);
        let (at, links) = (self.began.elapsed().as_secs_f64(), self.links.all());
        let wall = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let live = self.watch.look(&question, at + 1.0, &links);
        if let Some(mut live) = live {
            live.files.iter_mut().for_each(|file| file.path = self.short(&file.path));
            if !self.tell(Told::Live(who.clone(), wall.as_secs_f64(), Box::new(live))) {
                return false;
            }
        }
        if looks.is_multiple_of(FACTS) {
            let said = self.windows().unwrap_or_default();
            let about = about::read(&self.proc, &question, &said).map(|about| {
                let (line, folder) = (self.short(&about.line), self.short(&about.folder));
                Box::new(About { line, folder, ..about })
            });
            if !self.tell(Told::About(who, about)) {
                return false;
            }
        }
        // the record knows programs, and not which process did what
        let day = question.only.is_none() && looks.is_multiple_of(DAYS);
        !day || self.show_day(question.name)
    }

    /// A path as people write it.
    fn short(&self, path: &str) -> String {
        match self.home.as_deref().and_then(|home| path.strip_prefix(home)) {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
            _ => path.to_owned(),
        }
    }

    fn show_day(&mut self, name: Arc<str>) -> bool {
        let same = self.day.take().filter(|(day, _)| day.name == name);
        let (mut day, mut upto) = same.unwrap_or_else(|| (Day::of(name), 0.0));
        loop {
            let record = self.record.read().unwrap_or_else(PoisonError::into_inner);
            let frames = record.after(upto, MANY);
            drop(record);
            let Some(last) = frames.last() else { break };
            upto = last.at;
            frames.iter().for_each(|frame| day.take(frame));
        }
        self.day = Some((day.clone(), upto));
        self.tell(Told::Day(day))
    }

    /// What xic says of its windows.
    fn windows(&self) -> Option<String> {
        xic::ask(self.xic.as_ref()?, "windows").ok()?
    }

    fn visit(&mut self, question: &Question) -> Result<(), String> {
        let name = &question.name;
        let Some(said) = self.windows() else {
            return Err("pulse can go to a window only under xic".to_owned());
        };
        let pids: Vec<i32> = question.targets.iter().map(|(pid, _)| *pid).collect();
        let windows = home::windows(&self.proc, &pids, name, &said);
        if windows.is_empty() {
            return Err(format!("{name} has no window"));
        }
        let numbers: Vec<u32> = windows.iter().filter_map(|window| window.number).collect();
        let last = numbers.iter().position(|number| Some(*number) == self.gone);
        let next = last.map_or(0, |last| (last + 1) % numbers.len());
        let number =
            *numbers.get(next).ok_or("this xic is too old to say which window is which")?;
        let xiq = self.xiq.as_ref().ok_or("xiq goes to windows, and it is not there")?;
        match xic::ask(xiq, &format!("window {number}")) {
            Ok(Some(_)) => {
                self.gone = Some(number);
                Ok(())
            }
            Ok(None) => Err("this xiq is too old to go to a window".to_owned()),
            Err(_) => Err("xiq goes to windows, and it does not answer".to_owned()),
        }
    }
}

/// Some hundredths of a thread, in words.
pub fn much(limit: u32) -> String {
    match limit {
        25 => "a quarter of a thread".to_owned(),
        50 => "half a thread".to_owned(),
        100 => "one thread".to_owned(),
        limit if limit.is_multiple_of(100) => format!("{} threads", limit / 100),
        limit => format!("{limit}% of a thread"),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc;

    use super::*;
    use crate::read::tests::Folder;

    /// Somebody who answers each question with the same, and tells what was asked.
    fn answers(at: PathBuf, answer: &'static str) -> mpsc::Receiver<String> {
        let (to, asked) = mpsc::channel();
        let listener = UnixListener::bind(at).unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (mut stream, mut line) = (stream.unwrap(), [0; 64]);
                let long = stream.read(&mut line).unwrap();
                let _ = to.send(String::from_utf8_lossy(&line[..long]).trim().to_owned());
                let _ = stream.write_all(format!("ok 1\n{answer}").as_bytes());
            }
        });
        asked
    }

    #[test]
    fn each_press_goes_to_the_next_window_of_a_program() {
        let folder = Folder::new("errand");
        let said = "app_id \"web\"  title \"one\"  process 5  window 3\n\
                    app_id \"web\"  title \"two\"  process 5  window 8\n";
        let _asked = answers(folder.0.join("xic"), said);
        let went = answers(folder.0.join("xiq"), "");
        let mut runner = Runner::new(folder.0.clone(), None, Shared::default(), |_| true);
        let question = |pid| Question { name: "web".into(), targets: vec![(pid, 1)], only: None };
        assert!(runner.visit(&question(5)).is_err(), "there is no xic");
        runner.xic = Some(folder.0.join("xic"));
        runner.xiq = Some(folder.0.join("xiq"));
        (0..3).for_each(|_| runner.visit(&question(5)).unwrap());
        let went: Vec<String> = (0..3).map(|_| went.recv().unwrap()).collect();
        assert_eq!(went, ["window 3", "window 8", "window 3"]);
        assert_eq!(runner.visit(&question(6)), Err("web has no window".to_owned()));
    }

    #[test]
    fn of_several_pages_only_the_last_one_is_looked_at() {
        let folder = Folder::new("pages");
        let (to, told) = mpsc::channel();
        let post = move |msg| to.send(msg).is_ok();
        let mut runner =
            Runner::new(folder.0.clone(), Some(folder.0.clone()), Shared::default(), post);
        let wants = [Want::Away, Want::Games, Want::Battery].map(|want| Errand::Show(Some(want)));
        assert!(runner.all(wants.into()));
        assert!(matches!(told.try_recv(), Ok(Msg::Told(Told::Battery(None, None)))));
        assert!(told.try_recv().is_err());
        runner.all([Errand::Here(1234.0)].into());
        assert_eq!(runner.last_here(), Some(1234.0));
    }

    #[test]
    fn a_limit_is_said_in_words() {
        let said = [25, 50, 100, 200, 30].map(much);
        let wanted = ["a quarter of a thread", "half a thread", "one thread", "2 threads"];
        assert_eq!(said[..4], wanted);
        assert_eq!(said[4], "30% of a thread");
    }
}
