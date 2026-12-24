//! A feed against a server of ours: real sockets, shared memory and signals,
//! no PipeWire.

use std::os::fd::AsRawFd;

use pipewire::message::Speaker;
use pipewire::parameter::{self, Count, Layouts, Memory};
use pipewire::pod::Writer;
use pipewire::request::object;

use super::*;
use crate::backend::shm;

mod ears;

const US: u32 = 33;
const VIEWER: u32 = 36;
/// How long a node's record is, and where in it things are.
const RECORD: u32 = 2312;
const SERVER_VERSION: usize = 544;
const ACTIVE_DRIVER: usize = 548;
const CLOCK: u32 = 560;

const SCREEN: Picture = Picture {
    width: 64,
    height: 32,
    rate: 60,
};

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn eventfd() -> File {
    let fd = crate::backend::pipewire::shared::eventfd().unwrap();
    File::from(fd)
}

fn signalled(fd: &File) -> bool {
    (&mut &*fd).read(&mut [0; 8]).is_ok()
}

/// The server's side: what it shares, and what it says.
pub(crate) struct Server {
    link: Link,
    speaker: Speaker,
    ours: OwnedFd,
    theirs: OwnedFd,
    /// Room for four buffers of 64 bytes, then the place for pictures.
    buffers: OwnedFd,
    start: File,
    viewer: File,
}

fn area(memory: i32, offset: u32, size: u32) -> [i32; 3] {
    [memory, offset as i32, size as i32]
}

fn whole(memory: &OwnedFd, size: u32) -> Shared {
    let (memory_id, offset) = (0, 0);
    let area = pipewire::event::Area {
        memory: memory_id,
        offset,
        size,
    };
    Shared::map(memory.as_fd(), area).unwrap()
}

fn record(id: u32, version: u32) -> OwnedFd {
    let memory = shm::anonymous(RECORD.into()).unwrap();
    let shared = whole(&memory, RECORD);
    let words = shared.words();
    words.set(SERVER_VERSION, version);
    words.set(CLOCK as usize + 4, id);
    // Each waits for one signal.
    words.set(12, 1);
    memory
}

impl Server {
    /// The server alone, and the socket to it.
    pub(crate) fn alone(version: u32) -> (Self, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let server = Server {
            link: Link::new(theirs).unwrap(),
            speaker: Speaker::default(),
            ours: record(US, version),
            theirs: record(VIEWER, 1),
            buffers: shm::anonymous(512).unwrap(),
            start: eventfd(),
            viewer: eventfd(),
        };
        (server, ours)
    }

    fn new(version: u32) -> (Self, Feed) {
        let (server, ours) = Server::alone(version);
        let names = Names {
            application: "xic",
            stream: "a screen",
        };
        let feed = Feed::new(ours, names, SCREEN, vec![7]).unwrap();
        (server, feed)
    }

    /// Agrees on `picture` in shared memory.
    pub(crate) fn agree(&mut self, picture: Picture) {
        self.say((object::NODE, 7), Vec::new(), |w| {
            w.int(1);
            w.int(0);
            w.id(parameter::id::FORMAT);
            w.int(0);
            parameter::offer(w, picture, Layouts::Plain);
        });
    }

    fn say(&mut self, call: (u32, u8), fds: Vec<OwnedFd>, fill: impl FnOnce(&mut Writer)) {
        let mut out = Vec::new();
        self.speaker.say(&mut out, call, fds.len(), fill);
        self.link.say(out, fds).unwrap();
    }

    fn share(&mut self, id: i32, memory: OwnedFd) {
        self.say((object::CORE, 6), vec![memory], |w| {
            w.int(id);
            w.id(2);
            w.descriptor(0);
            w.int(3);
        });
    }

    /// All a stream hears until a viewer is linked.
    pub(crate) fn begin(&mut self) {
        let ints = |w: &mut Writer, all: &[i32]| all.iter().for_each(|&v| w.int(v));
        let copy = |fd: &dyn AsFd| fd.as_fd().try_clone_to_owned().unwrap();
        let shared = [copy(&self.ours), copy(&self.theirs), copy(&self.buffers)];
        for (id, memory) in shared.into_iter().enumerate() {
            self.share(id as i32, memory);
        }
        let (start, done) = (copy(&self.start), copy(&self.start));
        self.say((object::NODE, 0), vec![start, done], |w| {
            w.descriptor(0);
            w.descriptor(1);
            ints(w, &area(0, 0, RECORD));
        });
        self.say((object::NODE, 2), Vec::new(), |w| {
            w.id(parameter::POSITION);
            ints(w, &area(0, CLOCK, RECORD - CLOCK));
        });
        for (node, memory, signal) in [(US, 0, copy(&self.start)), (VIEWER, 1, copy(&self.viewer))]
        {
            self.say((object::NODE, 10), vec![signal], |w| {
                w.int(node as i32);
                w.descriptor(0);
                ints(w, &area(memory, 0, RECORD));
            });
        }
        let theirs = whole(&self.theirs, RECORD);
        theirs.words().set(ACTIVE_DRIVER, US);
        theirs.words().set(0, 3);
    }

    /// Four buffers with a header and a counter, and where pictures go.
    pub(crate) fn link(&mut self) {
        let ints = |w: &mut Writer, all: &[i32]| all.iter().for_each(|&v| w.int(v));
        self.say((object::NODE, 8), Vec::new(), |w| {
            ints(w, &[1, 0, -1, 1, 4]);
            for buffer in 0..4 {
                ints(w, &area(2, buffer * 64, 56));
                w.int(2);
                for (kind, size) in [parameter::HEADER, pipewire::pool::BUSY] {
                    w.id(kind);
                    w.int(size as i32);
                }
                w.int(1);
                w.id(3);
                ints(w, &[0; 4]);
            }
        });
        self.say((object::NODE, 9), Vec::new(), |w| {
            ints(w, &[1, 0, 0]);
            w.id(parameter::EXCHANGE);
            ints(w, &area(2, 256, 8));
        });
        self.command(2);
    }

    pub(crate) fn command(&mut self, number: u32) {
        self.say((object::NODE, 4), Vec::new(), |w| {
            w.object(0x30002, number, |_| {});
        });
    }

    /// The viewer runs: takes what there is, and says so. Holds it if
    /// `hold`.
    pub(crate) fn view(&self, hold: bool) -> Option<usize> {
        assert!(signalled(&self.viewer), "the viewer was not signalled");
        let shared = whole(&self.buffers, 512);
        let words = shared.words();
        let taken = (words.get(256) == 2).then(|| words.get(260) as usize);
        if let (Some(index), true) = (taken, hold) {
            words.set(index * 64 + 36, 1);
        }
        words.set(256, 1);
        let (ours, theirs) = (whole(&self.ours, RECORD), whole(&self.theirs, RECORD));
        theirs.words().set(0, 3);
        // The last to signal us.
        ours.words().less(16);
        assert!(ours.words().exchange(0, 0, 1));
        signal(&self.start);
        taken
    }
}

fn all_news(feed: &mut Feed) -> Vec<News> {
    feed.read().unwrap();
    std::iter::from_fn(|| feed.hear().unwrap()).collect()
}

fn planes() -> Vec<Plane> {
    vec![Plane {
        dmabuf: false,
        descriptor: shm::anonymous(8192).unwrap(),
        offset: 0,
        stride: 256,
        size: 8192,
    }]
}

/// A server and a feed with a viewer that wants pictures.
fn streaming() -> (Server, Feed) {
    let (mut server, mut feed) = Server::new(1);
    server.begin();
    server.link();
    let news = all_news(&mut feed);
    assert_eq!(news, [News::Make(4), News::Running(true)]);
    feed.provide((0..4).map(|_| planes()).collect()).unwrap();
    (server, feed)
}

#[test]
fn a_picture_drawn_is_there_when_the_viewer_is_signalled() {
    let (server, mut feed) = streaming();
    let index = feed.take().unwrap();
    assert!(!signalled(&server.viewer));
    feed.filled(index, ms(5), ms(6));
    assert_eq!(server.view(false), Some(index));
    let shared = whole(&server.buffers, 512);
    let at = |byte| shared.words().get(index * 64 + byte);
    assert_eq!(at(8), 5_000_000, "when it was shown");
    assert_eq!([at(44), at(48)], [8192, 256], "its size and stride");
}

#[test]
fn a_picture_drawn_during_a_turn_goes_with_the_next_at_once() {
    let (server, mut feed) = streaming();
    let first = feed.take().unwrap();
    feed.filled(first, ms(1), ms(1));
    let second = feed.take().unwrap();
    feed.filled(second, ms(2), ms(2));
    assert_eq!(server.view(true), Some(first));
    assert!(!signalled(&server.viewer));
    feed.wake(ms(3)).unwrap();
    assert_eq!(server.view(true), Some(second));
    // Both are held: neither is drawn into.
    let free: Vec<usize> = std::iter::from_fn(|| feed.take()).collect();
    assert_eq!(free.len(), 2);
    assert!(!free.contains(&first) && !free.contains(&second));
}

#[test]
fn a_viewer_that_never_ends_its_turn_does_not_stop_the_stream() {
    let (server, mut feed) = streaming();
    let first = feed.take().unwrap();
    feed.filled(first, ms(200), ms(200));
    assert!(signalled(&server.viewer));
    let second = feed.take().unwrap();
    feed.filled(second, ms(210), ms(210));
    assert!(!signalled(&server.viewer));
    feed.advance(ms(200) + LONGEST_TURN);
    assert!(signalled(&server.viewer));
}

#[test]
fn nothing_is_drawn_for_a_stopped_viewer() {
    let (mut server, mut feed) = streaming();
    server.command(1);
    assert_eq!(all_news(&mut feed), [News::Running(false)]);
    assert_eq!(feed.take(), None);
}

#[test]
fn buffers_are_described_before_the_server_hears_we_are_through() {
    let (mut server, mut feed) = Server::new(1);
    server.link.read().unwrap();
    while server.link.next().unwrap().is_some() {}
    server.agree(SCREEN);
    server.say((object::CORE, 2), Vec::new(), |w| {
        w.int(2);
        w.int(9);
    });
    feed.read().unwrap();
    let Some(News::Agreed(agreed)) = feed.hear().unwrap() else {
        panic!("no format");
    };
    assert_eq!(agreed.memory, Memory::Plain);
    let count = Count {
        usual: 4,
        least: 3,
        most: 8,
    };
    let (planes, plain) = (1, Some((8192, 256)));
    feed.describe(Buffers {
        count,
        planes,
        plain,
    })
    .unwrap();
    assert_eq!(feed.hear().unwrap(), None);
    server.link.read().unwrap();
    let mut said = Vec::new();
    while let Some((bytes, _)) = server.link.next().unwrap() {
        let message = message::parse(&bytes).unwrap();
        said.push((message.object, message.opcode));
    }
    let (update, pong) = (pipewire::request::UPDATE_PORT, pipewire::request::PONG);
    assert_eq!(said, [update, pong]);
}

#[test]
fn rejects_a_server_whose_records_are_of_another_version() {
    let (mut server, mut feed) = Server::new(2);
    server.begin();
    feed.read().unwrap();
    let error = std::iter::repeat_with(|| feed.hear()).find_map(Result::err);
    assert!(error.unwrap().to_string().contains("version"));
    let ours = whole(&server.ours, RECORD);
    assert_eq!(ours.words().get(540), 0, "nothing was written into it");
}

#[test]
fn the_server_is_where_it_is_said_to_be() {
    let path = |remote, runtime| socket_path(remote, runtime).ok();
    let run = Some("/run/user/1");
    let expected = |p: &str| Some(PathBuf::from(p));
    assert_eq!(path(None, run), expected("/run/user/1/pipewire-0"));
    assert_eq!(path(Some("mine"), run), expected("/run/user/1/mine"));
    assert_eq!(path(Some("/a/b"), None), expected("/a/b"));
    assert_eq!(path(None, None), None);
}

#[test]
fn a_feed_s_descriptors_are_watched() {
    let (server, feed) = streaming();
    let mut polled = PollSet::default();
    feed.watch(&mut polled);
    assert_eq!(polled.len(), 2);
    assert_ne!(server.start.as_raw_fd(), server.viewer.as_raw_fd());
}
