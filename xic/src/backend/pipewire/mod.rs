//! A video stream given to PipeWire: the socket, the memory shared with the
//! server and a viewer, and starting each turn. What is said is the
//! `pipewire` crate's; the pictures, and what they are drawn by, are the
//! caller's. Every viewer linked to the stream is handed the same pictures.
//! The other way, `ears` takes in what programs play.

mod ears;
mod link;
#[allow(unsafe_code)]
mod shared;
mod viewers;

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use pipewire::message;
use pipewire::parameter::{Agreed, Buffers, Picture};
use pipewire::record::{Record, Turn};
use pipewire::stream::{Effect, Names, Stream};

use crate::backend::poll::PollSet;
use link::Link;
use shared::Shared;
use viewers::Viewers;

pub use ears::Ears;
pub use viewers::Plane;

/// How long a turn may take: one a viewer never ends is given up.
const LONGEST_TURN: Duration = Duration::from_millis(100);

/// What the caller hears of.
#[derive(Debug, PartialEq, Eq)]
pub enum News {
    /// Viewers find the stream as this node.
    Named(u32),
    /// Choose a layout among these and [`Feed::settle`].
    Choose(Vec<u64>),
    /// Say what buffers of this are like ([`Feed::describe`]).
    Agreed(Agreed),
    /// Make this many buffers and [`Feed::provide`] them.
    Make(usize),
    /// The buffers are given back.
    Unset,
    /// Whether pictures are wanted.
    Running(bool),
}

/// A node that runs after ours.
struct Follower {
    node: u32,
    signal: File,
    record: Shared,
}

pub struct Feed {
    link: Link,
    stream: Stream,
    /// What the server shared, by its number.
    memory: HashMap<u32, OwnedFd>,
    /// Our own record, and the signal that it is our turn.
    own: Option<(Shared, File)>,
    followers: Vec<Follower>,
    viewers: Viewers,
    running: bool,
    /// When the stream's first and last turn began.
    first: Duration,
    last: Duration,
}

fn broken(what: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("PipeWire: {what}"))
}

/// Where the server listens: `remote` in the runtime directory unless it is
/// a path.
pub fn socket_path(remote: Option<&str>, runtime: Option<&str>) -> io::Result<PathBuf> {
    let name = PathBuf::from(remote.filter(|r| !r.is_empty()).unwrap_or("pipewire-0"));
    match (name.is_absolute(), runtime) {
        (true, _) => Ok(name),
        (false, Some(runtime)) => Ok(PathBuf::from(runtime).join(name)),
        (false, None) => Err(broken("no runtime directory to look for it in")),
    }
}

/// A connection to the server the environment names.
pub fn connect() -> io::Result<UnixStream> {
    let variable = |name| std::env::var(name).ok();
    let (remote, runtime) = (variable("PIPEWIRE_REMOTE"), variable("XDG_RUNTIME_DIR"));
    UnixStream::connect(socket_path(remote.as_deref(), runtime.as_deref())?)
}

fn nanoseconds(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)
}

fn signal(to: &File) {
    // Full only if nobody has read it in ages: then it is signalled already.
    let _ = (&mut &*to).write(&1u64.to_ne_bytes());
}

impl Feed {
    /// Offers `picture` in `layouts` and in shared memory.
    pub fn new(
        socket: UnixStream,
        names: Names<'_>,
        picture: Picture,
        layouts: Vec<u64>,
    ) -> io::Result<Self> {
        let mut out = Vec::new();
        let stream = Stream::new(names, picture, layouts, &mut out);
        let mut link = Link::new(socket)?;
        link.say(out, Vec::new())?;
        Ok(Feed {
            link,
            stream,
            memory: HashMap::new(),
            own: None,
            followers: Vec::new(),
            viewers: Viewers::default(),
            running: false,
            first: Duration::ZERO,
            last: Duration::ZERO,
        })
    }

    /// Watches what [`Feed::hear`] and [`Feed::wake`] read.
    pub fn watch(&self, polled: &mut PollSet) {
        polled.watch(self.link.as_fd(), self.link.unsent());
        if let Some((_, start)) = &self.own {
            polled.watch(start.as_fd(), false);
        }
    }

    /// Reads what the server says; [`Feed::hear`] takes it in.
    pub fn read(&mut self) -> io::Result<()> {
        self.link.flush()?;
        self.link.read()
    }

    /// Takes in what was read up to the next news. What is to be done about
    /// it is done before asking for more: next the server may ask whether we
    /// are through with it, and goes on without what is said later.
    pub fn hear(&mut self) -> io::Result<Option<News>> {
        while let Some((bytes, descriptors)) = self.link.next()? {
            let message = message::parse(&bytes).map_err(broken)?;
            let (mut out, mut effects) = (Vec::new(), Vec::new());
            let heard = self.stream.hear(message, &mut out, &mut effects);
            heard.map_err(broken)?;
            self.link.say(out, Vec::new())?;
            let mut descriptors: Vec<Option<OwnedFd>> = descriptors.into_iter().map(Some).collect();
            let mut take = |index: usize| {
                let found = descriptors.get_mut(index).and_then(Option::take);
                found.ok_or_else(|| broken("a descriptor that did not come"))
            };
            // A message has one effect at most.
            for effect in effects {
                if let Some(news) = self.act(effect, &mut take)? {
                    return Ok(Some(news));
                }
            }
        }
        Ok(None)
    }

    fn act(
        &mut self,
        effect: Effect,
        take: &mut dyn FnMut(usize) -> io::Result<OwnedFd>,
    ) -> io::Result<Option<News>> {
        match effect {
            Effect::Named(node) => return Ok(Some(News::Named(node))),
            Effect::AddMemory { id, descriptor, .. } => {
                self.memory.insert(id, take(descriptor)?);
            }
            Effect::RemoveMemory { id } => drop(self.memory.remove(&id)),
            Effect::Transport { start, area, .. } => {
                let record = self.map(area)?;
                let known = Record::new(record.words());
                let known = known.ok_or_else(|| broken("its version is not one xic knows"))?;
                known.join();
                self.own = Some((record, File::from(take(start)?)));
            }
            Effect::Driver(area) => self.follow(area)?,
            Effect::Follower { node, signal, area } => {
                let record = self.map(area)?;
                Record::new(record.words()).ok_or_else(|| broken("an unknown viewer"))?;
                let signal = File::from(take(signal)?);
                self.followers.push(Follower {
                    node,
                    signal,
                    record,
                });
            }
            Effect::FollowerGone { node } => self.followers.retain(|f| f.node != node),
            Effect::Choose(layouts) => return Ok(Some(News::Choose(layouts))),
            Effect::Agreed(agreed) => return Ok(Some(News::Agreed(agreed))),
            Effect::Unset => {
                self.viewers.clear();
                return Ok(Some(News::Unset));
            }
            Effect::Buffers { mix, buffers } => return self.buffers(mix, buffers),
            Effect::Exchange { mix, double, area } => {
                let place = area.map(|area| self.map(area)).transpose()?;
                self.viewers.exchange(mix, place, double);
            }
            Effect::Run(running) => {
                self.running = running;
                if let Some(record) = self.record() {
                    record.run(running);
                }
                return Ok(Some(News::Running(running)));
            }
            Effect::Failed(why) => return Err(broken(why)),
        }
        Ok(None)
    }

    fn map(&self, area: pipewire::event::Area) -> io::Result<Shared> {
        let memory = self.memory.get(&area.memory);
        let memory = memory.ok_or_else(|| broken("memory it never shared"))?;
        Shared::map(memory.as_fd(), area)
    }

    fn record(&self) -> Option<Record<'_>> {
        Record::new(self.own.as_ref()?.0.words())
    }

    fn follow(&mut self, area: Option<pipewire::event::Area>) -> io::Result<()> {
        // The driver's record from its clock on: its id is the second word.
        let driver = match area {
            Some(area) => self.map(area)?.words().get(4),
            None => pipewire::event::NOTHING,
        };
        if let Some(record) = self.record() {
            record.follow(driver);
        }
        Ok(())
    }

    fn buffers(
        &mut self,
        mix: u32,
        buffers: Vec<pipewire::event::Buffer>,
    ) -> io::Result<Option<News>> {
        if buffers.is_empty() {
            self.viewers.clear();
            return Ok(Some(News::Unset));
        }
        let mut mapped = Vec::with_capacity(buffers.len());
        for buffer in buffers {
            mapped.push((self.map(buffer.area)?, buffer));
        }
        let count = mapped.len();
        self.viewers.enter(mix, mapped);
        Ok(Some(News::Make(count)))
    }

    /// Offers the layout chosen; `None` where no dmabuf can be made.
    pub fn settle(&mut self, layout: Option<u64>) -> io::Result<()> {
        let mut out = Vec::new();
        self.stream.settle(layout, &mut out);
        self.link.say(out, Vec::new())
    }

    pub fn describe(&mut self, like: Buffers) -> io::Result<()> {
        let mut out = Vec::new();
        self.stream.describe(like, &mut out);
        self.link.say(out, Vec::new())
    }

    pub fn reshape(&mut self, picture: Picture) -> io::Result<()> {
        let mut out = Vec::new();
        self.stream.reshape(picture, &mut out);
        self.link.say(out, Vec::new())
    }

    /// The buffers asked for with [`News::Make`], each its planes.
    pub fn provide(&mut self, buffers: Vec<Vec<Plane>>) -> io::Result<()> {
        let Some((mix, planes, descriptors)) = self.viewers.provide(buffers) else {
            return Ok(());
        };
        let mut out = Vec::new();
        let count = descriptors.len();
        self.stream.hand_over(mix, &planes, count, &mut out);
        self.link.say(out, descriptors)
    }

    /// A buffer to draw the next picture into, if one is wanted and free.
    pub fn take(&mut self) -> Option<usize> {
        self.running.then(|| self.viewers.take()).flatten()
    }

    /// Nothing came of the picture drawn into `index`.
    pub fn failed(&mut self, index: usize) {
        self.viewers.failed(index);
    }

    /// The picture in `index`, of the time `shown`, is drawn: it is handed
    /// over with the turn begun now, or the next.
    pub fn filled(&mut self, index: usize, shown: Duration, now: Duration) {
        self.viewers.filled(index, shown);
        self.advance(now);
    }

    /// Begins a turn if a picture waits, turns are ours to begin and the last
    /// is over.
    pub fn advance(&mut self, now: Duration) {
        let Some(own) = self.record() else { return };
        let late = now.saturating_sub(self.last) >= LONGEST_TURN;
        let free = own.finished() || late;
        if !self.running || !own.drives() || !free || !self.viewers.is_ready() {
            return;
        }
        let all: Vec<Record<'_>> = self.records().map(|(record, _)| record).collect();
        let first = match self.first.is_zero() {
            true => now,
            false => self.first,
        };
        let turn = Turn {
            now: nanoseconds(now),
            position: nanoseconds(now.saturating_sub(first)),
            duration: nanoseconds(now.saturating_sub(self.last.max(first))),
        };
        own.prepare(&all, turn);
        let picture = self.viewers.hand_over(own.odd());
        own.go(&all, nanoseconds(now), |index| self.signal(index));
        drop(all);
        self.viewers.handed(picture);
        (self.first, self.last) = (first, now);
    }

    /// The nodes of a turn with their signals: one no longer readable as a
    /// record is left out.
    fn records(&self) -> impl Iterator<Item = (Record<'_>, &File)> {
        let all = self.followers.iter();
        all.filter_map(|f| Some((Record::new(f.record.words())?, &f.signal)))
    }

    fn signal(&self, index: usize) {
        if let Some((_, to)) = self.records().nth(index) {
            signal(to);
        }
    }

    /// We were signalled: the turn we began is over, or it is our part in
    /// another's. The next picture goes at once if one waits.
    pub fn wake(&mut self, now: Duration) -> io::Result<()> {
        let Some((_, start)) = &self.own else {
            return Ok(());
        };
        match (&mut &*start).read(&mut [0; 8]) {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(e) => return Err(e),
        }
        let Some(own) = self.record() else {
            return Ok(());
        };
        if own.wake(nanoseconds(now)) {
            let picture = match own.drives() {
                true => None,
                false => self.viewers.hand_over(own.odd()),
            };
            let all: Vec<Record<'_>> = self.records().map(|(record, _)| record).collect();
            own.finish(&all, nanoseconds(now), |index| self.signal(index));
            drop(all);
            self.viewers.handed(picture);
        }
        self.advance(now);
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests;
