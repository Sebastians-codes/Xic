//! Playing the board's sounds, any number at once, to two places: to those who
//! hear the microphone, linked to what they listen with, and to the user. Each
//! place has a thread and a player while something is heard there, and nothing
//! runs else.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::store::Pad;
use super::take::{self, Of, FRAME, RATE};
use super::who;

/// Frames at a time: a hundredth of a second.
const CHUNK: usize = RATE as usize / 100;
/// A sound is there, and gone, this fast: at once it would click.
const EDGE: usize = RATE as usize / 250;
/// So often it is looked who came to hear the microphone, or left.
const LOOK: Duration = Duration::from_millis(500);
/// More at once is only noise: the first of them ends.
const MOST: usize = 24;
/// No player takes longer to play what it was given last.
const DRAIN: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    /// Those who hear the microphone.
    Others,
    Own,
}

/// What is heard of the sound `id`: how far it is, and how long, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub id: u32,
    pub at: f64,
    pub lasts: f64,
}

/// Where a sound comes from.
enum Source {
    File(File),
    /// One that is not on the board is read by a program, which ends with it.
    Program(Child),
}

struct Voice {
    id: u32,
    from: Source,
    /// Frames heard so far, and of how many.
    done: u64,
    long: u64,
    gain: f32,
    /// It is to be gone after the next chunk.
    ends: bool,
}

impl Drop for Voice {
    fn drop(&mut self) {
        if let Source::Program(child) = &mut self.from {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Voice {
    /// What is to be heard of `pad`, whose file is at `path`.
    fn of(pad: &Pad, path: &Path) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let (at, long) = take::sound(&mut file)?;
        let frame = |t: f64| ((t * RATE as f64) as u64).min(long / FRAME);
        let (from, to) = (frame(pad.from), frame(pad.to));
        file.seek(SeekFrom::Start(at + from * FRAME))?;
        Ok(Voice { id: pad.id, from: Source::File(file), done: 0, long: to.saturating_sub(from), gain: pad.gain(), ends: false })
    }

    /// What a sound can be taken out of, from its beginning, as `id`.
    fn any(id: u32, of: &Of, length: f64) -> io::Result<Self> {
        let mut read = take::reader(of);
        ends_with_us(&mut read);
        Ok(Voice { id, from: Source::Program(read.spawn()?), done: 0, long: (length * RATE as f64) as u64, gain: 1.0, ends: false })
    }

    /// The next `frames` of it, or as many as there are.
    fn read(&mut self, frames: usize) -> Vec<u8> {
        let mut bytes = vec![0; (frames as u64).min(self.long - self.done) as usize * FRAME as usize];
        let mut there = 0;
        while there < bytes.len() {
            let read = match &mut self.from {
                Source::File(file) => file.read(&mut bytes[there..]),
                Source::Program(child) => child.stdout.as_mut().map_or(Ok(0), |out| out.read(&mut bytes[there..])),
            };
            match read {
                Ok(0) => break,
                Ok(n) => there += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        bytes.truncate(there / FRAME as usize * FRAME as usize);
        let read = (bytes.len() as u64) / FRAME;
        if read < frames as u64 {
            self.long = self.done + read;
        }
        self.done += read;
        bytes
    }

    /// Adds the next of it to `onto`, two channels of samples.
    fn add(&mut self, onto: &mut [f32]) {
        let before = self.done;
        let bytes = self.read(onto.len() / 2);
        let count = bytes.len() / FRAME as usize;
        let near = |frames: u64| (frames as f32 / EDGE as f32).min(1.0);
        for (n, (frame, out)) in bytes.as_chunks::<4>().0.iter().zip(onto.as_chunks_mut::<2>().0).enumerate() {
            let left = if self.ends { count - 1 - n } else { (self.long - before) as usize - 1 - n };
            let gain = self.gain * near(before + n as u64) * near(left as u64) / 32768.0;
            out[0] += i16::from_le_bytes([frame[0], frame[1]]) as f32 * gain;
            out[1] += i16::from_le_bytes([frame[2], frame[3]]) as f32 * gain;
        }
    }

    fn is_over(&self) -> bool {
        self.ends || self.done >= self.long
    }
}

enum Order {
    Play(Voice),
    /// One, or all.
    Stop(Option<u32>),
    /// One is so many times as loud now.
    Gain(u32, f32),
}

/// What takes the sound, and plays what it still has as it is dropped.
trait Sink {
    fn put(&mut self, bytes: &[u8]) -> io::Result<()>;
}

#[derive(Default)]
struct Now {
    orders: Vec<Order>,
    volume: f32,
    running: bool,
    heard: Vec<Heard>,
}

struct Outlet {
    to: To,
    now: Mutex<Now>,
    news: Condvar,
}

impl Outlet {
    fn new(to: To) -> Arc<Self> {
        Arc::new(Outlet { to, now: Mutex::new(Now { volume: 1.0, ..Now::default() }), news: Condvar::new() })
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn order(self: &Arc<Self>, order: Order) {
        let mut now = self.now();
        if !now.running && !matches!(order, Order::Play(_)) {
            // (What a test has not played yet waits.)
            if matches!(order, Order::Stop(_)) {
                now.orders.clear();
            }
            return;
        }
        now.orders.push(order);
        self.news.notify_all();
        if !now.running && !cfg!(test) {
            let outlet = self.clone();
            let name = if self.to == To::Own { "xiq-board-own" } else { "xiq-board-play" };
            let to = self.to;
            now.running = std::thread::Builder::new().name(name.into()).spawn(move || outlet.run(|| open(to))).is_ok();
        }
    }

    /// What was ordered and is not yet done counts too.
    fn heard(&self) -> Vec<Heard> {
        let now = self.now();
        let mut heard = now.heard.clone();
        for order in &now.orders {
            match order {
                Order::Play(v) => heard.push(Heard { id: v.id, at: 0.0, lasts: v.long as f64 / RATE as f64 }),
                Order::Stop(id) => heard.retain(|h| id.is_some_and(|id| id != h.id)),
                Order::Gain(..) => {}
            }
        }
        heard
    }

    /// Does what was ordered; how loud it is to be, or that nothing is left.
    fn heed(&self, voices: &mut Vec<Voice>) -> Option<f32> {
        let mut now = self.now();
        for order in std::mem::take(&mut now.orders) {
            match order {
                Order::Play(voice) => {
                    let over = (voices.iter().filter(|v| !v.ends).count() + 1).saturating_sub(MOST);
                    voices.iter_mut().filter(|v| !v.ends).take(over).for_each(|v| v.ends = true);
                    voices.push(voice);
                }
                Order::Stop(id) => voices.iter_mut().filter(|v| id.is_none_or(|id| id == v.id)).for_each(|v| v.ends = true),
                Order::Gain(id, gain) => voices.iter_mut().filter(|v| v.id == id).for_each(|v| v.gain = gain),
            }
        }
        let seconds = |frames: u64| frames as f64 / RATE as f64;
        now.heard = voices.iter().filter(|v| !v.ends).map(|v| Heard { id: v.id, at: seconds(v.done), lasts: seconds(v.long) }).collect();
        now.running = !voices.is_empty();
        now.running.then_some(now.volume)
    }

    /// Plays what is ordered until nothing is left. With no player to be had,
    /// nobody hears it, and it goes on all the same.
    fn run(&self, mut open: impl FnMut() -> Option<Box<dyn Sink>>) {
        let (mut voices, mut sink) = (Vec::new(), None::<Box<dyn Sink>>);
        let (mut was, mut mixed, mut bytes) = (None, Vec::new(), Vec::new());
        while let Some(volume) = self.heed(&mut voices) {
            if sink.is_none() {
                sink = open();
            }
            let Some(to) = &mut sink else {
                let begun = Instant::now();
                let now = self.now();
                let wait = if now.orders.is_empty() { LOOK } else { Duration::ZERO };
                drop(self.news.wait_timeout(now, wait));
                let gone = (begun.elapsed().as_secs_f64() * RATE as f64) as usize;
                voices.iter_mut().for_each(|v| drop(v.read(gone)));
                voices.retain(|v| !v.is_over());
                continue;
            };
            mixed.clear();
            mixed.resize(CHUNK * 2, 0.0f32);
            voices.iter_mut().for_each(|v| v.add(&mut mixed));
            voices.retain(|v| !v.is_over());
            self.write(&mixed, (was.unwrap_or(volume), volume), &mut bytes);
            was = Some(volume);
            if to.put(&bytes).is_err() {
                sink = None;
            }
        }
    }

    /// The samples as the player takes them, from the volume `was` to `now`.
    fn write(&self, mixed: &[f32], (was, now): (f32, f32), bytes: &mut Vec<u8>) {
        bytes.clear();
        let frames = mixed.len() as f32 / 2.0;
        for (n, frame) in mixed.as_chunks::<2>().0.iter().enumerate() {
            let volume = was + (now - was) * (n + 1) as f32 / frames;
            let mut put = |sample: f32| bytes.extend(((sample * volume).clamp(-1.0, 1.0) * 32767.0).round().to_le_i16());
            match self.to {
                // A microphone has one channel.
                To::Others => put((frame[0] + frame[1]) / 2.0),
                To::Own => frame.iter().for_each(|s| put(*s)),
            }
        }
    }
}

trait Sample {
    fn to_le_i16(self) -> [u8; 2];
}

impl Sample for f32 {
    fn to_le_i16(self) -> [u8; 2] {
        (self as i16).to_le_bytes()
    }
}

/// It ends when the thread does that started it, however that comes.
fn ends_with_us(command: &mut Command) {
    // SAFETY: between fork and exec only a system call runs, with nothing
    // allocated, which is safe there.
    unsafe {
        command.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
}

struct Player {
    child: Arc<Mutex<Child>>,
    pipe: Option<ChildStdin>,
    /// Who watches that somebody hears it is to stop.
    _watch: Option<Sender<()>>,
}

impl Player {
    fn start(name: &str, channels: u32, more: &[&str], class: &str) -> Option<Self> {
        let mut play = Command::new("pw-cat");
        play.args(["--playback", "--raw", "--format", "s16", "--rate", &RATE.to_string(), "--channels", &channels.to_string(), "--latency", "20ms"]).args(more);
        play.args(["-P", &format!("{{ node.name = \"{name}\" application.name = xsboard media.name = Soundboard {class} }}"), "-"]);
        play.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
        ends_with_us(&mut play);
        let mut child = play.spawn().ok()?;
        let pipe = child.stdin.take()?;
        use std::os::fd::AsRawFd;
        // What is stopped is not heard for as long as what waits lasts.
        // SAFETY: a number about our own pipe.
        unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_SETPIPE_SZ, 4096) };
        Some(Player { child: Arc::new(Mutex::new(child)), pipe: Some(pipe), _watch: None })
    }

    fn child(child: &Mutex<Child>) -> MutexGuard<'_, Child> {
        child.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Sink for Player {
    fn put(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.pipe.as_mut().map_or(Err(io::ErrorKind::BrokenPipe.into()), |pipe| pipe.write_all(bytes))
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.pipe = None;
        let begun = Instant::now();
        while matches!(Self::child(&self.child).try_wait(), Ok(None)) && begun.elapsed() < DRAIN {
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut child = Self::child(&self.child);
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// A player for that place; none while nobody would hear it.
fn open(to: To) -> Option<Box<dyn Sink>> {
    Some(match to {
        To::Own => Box::new(Player::start("xsboard", 2, &[], "")?),
        To::Others => Box::new(to_others()?),
    })
}

/// One that is linked to what each program listens with that hears the
/// microphone, and to those that come later, for as long as there are any. No
/// mixer shows it, and xic's clips do not hear it a second time.
fn to_others() -> Option<Player> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    if who::look("")?.listeners.is_empty() {
        return None;
    }
    let name = format!("xsboard-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
    let mut player = Player::start(&name, 1, &["--target", "0"], "media.class = \"Stream/Output/Audio/Internal\"")?;
    let begun = Instant::now();
    // It is there a few milliseconds after it was started.
    while who::look(&name).is_none_or(|g| g.ours.is_none()) {
        if begun.elapsed() > DRAIN {
            return None;
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    if !link(&name) {
        return None;
    }
    let (over, watch) = channel();
    player._watch = Some(over);
    let child = player.child.clone();
    let look = move || {
        while watch.recv_timeout(LOOK) == Err(RecvTimeoutError::Timeout) {
            if !link(&name) {
                // Nothing moves on in a player nobody hears.
                let _ = Player::child(&child).kill();
                return;
            }
        }
    };
    std::thread::Builder::new().name("xiq-board-link".into()).spawn(look).ok()?;
    Some(player)
}

/// Links the node `name` to all who hear the microphone; whether anyone does.
fn link(name: &str) -> bool {
    let Some(graph) = who::look(name) else { return false };
    for link in graph.missing() {
        who::link(link);
    }
    !graph.listeners.is_empty()
}

/// The two places.
pub struct Engine {
    others: Arc<Outlet>,
    own: Arc<Outlet>,
}

impl Default for Engine {
    fn default() -> Self {
        Engine { others: Outlet::new(To::Others), own: Outlet::new(To::Own) }
    }
}

impl Engine {
    fn both(&self) -> [&Arc<Outlet>; 2] {
        [&self.others, &self.own]
    }

    /// How loud each place has it, in percent.
    pub fn volumes(&self, others: u32, own: u32) {
        for (outlet, percent) in self.both().into_iter().zip([others, own]) {
            outlet.now().volume = percent as f32 / 100.0;
        }
    }

    /// Plays the sound of `pad`, whose file is at `path`: to all, or only to
    /// the user. The others go on.
    pub fn play(&self, pad: &Pad, path: &Path, only_own: bool) -> io::Result<()> {
        for outlet in self.both().into_iter().filter(|o| o.to == To::Own || !only_own) {
            outlet.order(Order::Play(Voice::of(pad, path)?));
        }
        Ok(())
    }

    /// Has the user, and nobody else, hear what a sound can be taken out of,
    /// as `id`.
    pub fn listen(&self, id: u32, of: &Of, length: f64) {
        if let Ok(voice) = Voice::any(id, of, length) {
            self.own.order(Order::Play(voice));
        }
    }

    /// What is heard of `pad` is as loud as that is now.
    pub fn gain(&self, pad: &Pad) {
        self.both().iter().for_each(|o| o.order(Order::Gain(pad.id, pad.gain())));
    }

    /// Ends one, or all.
    pub fn stop(&self, id: Option<u32>) {
        self.both().iter().for_each(|o| o.order(Order::Stop(id)));
    }

    /// What is heard now. (The user hears all that the others do.)
    pub fn heard(&self) -> Vec<Heard> {
        self.own.heard()
    }

    /// The same of those who hear the microphone.
    #[cfg(test)]
    pub fn told(&self) -> Vec<u32> {
        self.others.heard().iter().map(|h| h.id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::store::tests::pad;
    use super::super::take::tests::wav;
    use super::*;

    /// Takes what is played, and fails after so many chunks.
    struct Ear(Arc<Mutex<Vec<i16>>>, usize);

    impl Sink for Ear {
        fn put(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.1 = self.1.checked_sub(1).ok_or(io::ErrorKind::BrokenPipe)?;
            self.0.lock().unwrap().extend(bytes.as_chunks::<2>().0.iter().map(|&b| i16::from_le_bytes(b)));
            Ok(())
        }
    }

    /// A file of `seconds` in which the left side is `high`, the right nothing.
    fn file(name: &str, high: i16, seconds: f64) -> std::path::PathBuf {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!("xiq-play-{name}-{}-{}.wav", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        let samples: Vec<i16> = (0..(seconds * RATE as f64) as usize).flat_map(|_| [high, 0]).collect();
        std::fs::write(&path, wav(&samples)).unwrap();
        path
    }

    fn plays(outlet: &Arc<Outlet>, chunks: usize) -> Vec<i16> {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let ear = heard.clone();
        outlet.run(move || Some(Box::new(Ear(ear.clone(), chunks))));
        let heard = heard.lock().unwrap().clone();
        heard
    }

    fn voice(high: i16, seconds: f64, id: u32) -> Voice {
        let path = file(&format!("{id}-{high}"), high, seconds);
        let voice = Voice::of(&Pad { length: seconds, to: seconds, ..pad(id, "a", None) }, &path).unwrap();
        std::fs::remove_file(path).unwrap();
        voice
    }

    #[test]
    fn two_are_heard_together_each_for_as_long_as_it_lasts() {
        let own = Outlet::new(To::Own);
        own.order(Order::Play(voice(1000, 0.1, 1)));
        own.order(Order::Play(voice(300, 0.2, 2)));
        assert_eq!(own.heard().iter().map(|h| (h.id, (h.lasts * 10.0).round())).collect::<Vec<_>>(), [(1, 1.0), (2, 2.0)]);
        let heard = plays(&own, usize::MAX);
        assert_eq!(heard.len(), RATE as usize / 5 * 2);
        let at = |t: f64| heard[(t * RATE as f64) as usize * 2];
        assert_eq!((at(0.05), at(0.15), heard[1]), (1300, 300, 0));
        // Neither begins nor ends with a click.
        assert!(at(0.0) == 0 && at(0.1).abs_diff(300) < 2 && heard[heard.len() - 2] == 0);
        assert!(own.heard().is_empty() && !own.now().running);
    }

    #[test]
    fn those_who_hear_the_microphone_hear_both_sides_as_one_and_their_own_volume() {
        let others = Outlet::new(To::Others);
        others.now().volume = 0.5;
        others.order(Order::Play(voice(1000, 0.1, 1)));
        let heard = plays(&others, usize::MAX);
        assert_eq!((heard.len(), heard[2400]), (RATE as usize / 10, 250));
    }

    #[test]
    fn a_part_is_heard_as_loud_as_it_is_set() {
        let path = file("part", 1000, 1.0);
        let set = Pad { length: 1.0, from: 0.25, to: 0.5, volume: 200, ..pad(1, "a", None) };
        let engine = Engine::default();
        engine.play(&set, &path, false).unwrap();
        assert_eq!((engine.told(), engine.heard()[0].lasts), (vec![1], 0.25));
        let heard = plays(&engine.own, usize::MAX);
        assert_eq!((heard.len(), heard[12000]), (RATE as usize / 2, 2000));
        // Only for the user.
        plays(&engine.others, usize::MAX);
        engine.play(&set, &path, true).unwrap();
        assert_eq!((engine.told().len(), engine.heard().len()), (0, 1));
        std::fs::remove_file(path).unwrap();
        assert!(engine.play(&set, Path::new("/nowhere"), false).is_err());
    }

    #[test]
    fn what_is_stopped_is_gone_within_a_chunk_and_the_others_go_on() {
        let own = Outlet::new(To::Own);
        own.now().running = true;
        for id in [1, 2] {
            own.order(Order::Play(voice(1000, 0.1, id)));
        }
        own.order(Order::Stop(Some(1)));
        assert_eq!(own.heard().iter().map(|h| h.id).collect::<Vec<_>>(), [2]);
        let heard = plays(&own, usize::MAX);
        assert_eq!((heard.len() / 2, heard[4800]), (RATE as usize / 10, 1000));
        own.now().running = true;
        own.order(Order::Play(voice(1000, 0.5, 1)));
        own.order(Order::Stop(None));
        assert_eq!(plays(&own, usize::MAX).len(), CHUNK * 2);
        // Nothing is waiting to be played after a stop while nothing was.
        own.order(Order::Stop(None));
        assert!(own.heard().is_empty());
    }

    #[test]
    fn it_goes_on_where_nobody_hears_it_and_with_another_player_when_one_is_gone() {
        let own = Outlet::new(To::Own);
        own.order(Order::Play(voice(1000, 0.05, 1)));
        let mut asked = 0;
        own.run(|| {
            asked += 1;
            None
        });
        assert!(asked > 0 && own.heard().is_empty());
        own.order(Order::Play(voice(1000, 0.1, 1)));
        // Every player takes three chunks; the one it fails at is lost.
        assert_eq!(plays(&own, 3).len(), 8 * CHUNK * 2);
    }

    #[test]
    fn of_too_many_the_first_ones_end() {
        let own = Outlet::new(To::Own);
        (0..MOST as u32 + 2).for_each(|id| own.order(Order::Play(voice(100, 0.05, id + 1))));
        let mut voices = Vec::new();
        own.heed(&mut voices);
        assert_eq!(voices.iter().filter(|v| v.ends).map(|v| v.id).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(own.heard().len(), MOST);
    }

    #[test]
    fn a_file_that_ends_early_ends_the_sound() {
        let mut v = voice(1000, 0.1, 1);
        v.long *= 5;
        let own = Outlet::new(To::Own);
        own.order(Order::Play(v));
        assert_eq!(plays(&own, usize::MAX).len(), 11 * CHUNK * 2);
    }
}
