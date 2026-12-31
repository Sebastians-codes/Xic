//! Plays a video or a sound. ffmpeg decodes it, one child for each of the two, and a clock kept
//! here says when a frame is shown and when a piece of sound goes to the player.
//!
//! The clock waits until everything that plays is ready, at the start, after a jump and after a
//! pause, so sound and picture begin together. Whoever falls behind leaves something out; the
//! clock waits for nobody once it runs, unless there is only the picture.

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use qxtui::Size;
use qxtui::terminal::pictures::{Frames, Wait};
use rustix::io::ioctl_fionread;

use super::blend::{Laid, Pixels};
use super::kind::Format;
use super::media::{self, Fit, UNREADABLE};
use super::tool::{self, Failed};

/// Pictures and sound, as places in [`State::parts`].
const VIDEO: usize = 0;
const SOUND: usize = 1;

/// How long the clock waits for a part that isn't ready before it runs without it.
const PATIENCE: Duration = Duration::from_millis(2000);
/// How often something at rest looks after what it left on the screen.
const REST: Duration = Duration::from_millis(500);
/// What a part starts ahead of a clock that runs already, in seconds: about what it takes to
/// start.
const HEAD_START: f64 = 0.1;
/// Behind by this much, in seconds, nothing is caught up with by leaving frames out.
const LOST: f64 = 1.0;

const RATE: usize = 48_000;
/// A piece of sound: 20 ms of two channels of two bytes.
const PIECE: usize = RATE / 50 * 4;
const PIECE_SECONDS: f64 = 0.02;
/// How far ahead of the clock sound is handed on, in seconds: less and a busy moment is heard,
/// more and a change of the volume comes late.
const LEAD: f64 = 0.08;

/// What is played.
pub struct Source {
    pub path: PathBuf,
    pub format: Format,
}

/// Where its frames go, `rate` of them a second.
pub struct Screen {
    pub frames: Frames,
    pub rate: f64,
}

/// A program that takes sound on its input: two channels of 16 bits, 48000 times a second.
#[derive(Clone, Copy, Debug)]
pub struct Player {
    pub program: &'static str,
    pub arguments: &'static [&'static str],
}

/// The desktop's own, the first of which that works is taken.
pub const PLAYERS: &[Player] = &[
    Player {
        program: "pw-play",
        arguments: &[
            "--raw",
            "--format=s16",
            "--rate=48000",
            "--channels=2",
            "--latency=40ms",
            "--properties={ application.name = files media.name = Preview }",
            "-",
        ],
    },
    Player {
        program: "paplay",
        arguments: &[
            "--raw",
            "--format=s16le",
            "--rate=48000",
            "--channels=2",
            "--latency-msec=40",
            "--client-name=files",
        ],
    },
    Player {
        program: "aplay",
        arguments: &["-q", "-t", "raw", "-f", "S16_LE", "-r", "48000", "-c", "2"],
    },
];

/// Something happened that the screen has to follow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// The first frame is there.
    Seen,
    /// The bar's body is back in its frames.
    Bar,
    /// It came to its end, or its sound can't be heard.
    Changed,
}

/// How it stands with what plays.
#[derive(Clone, Debug, PartialEq)]
pub struct Standing {
    /// Seconds.
    pub at: f64,
    pub paused: bool,
    /// It played to its end.
    pub over: bool,
    /// Why no sound of it is heard.
    pub silent: Option<Failed>,
}

/// One file being played, steered from the frame thread. None of its functions but
/// [`Run::play`] waits for anything.
pub struct Run {
    state: Mutex<State>,
    changed: Condvar,
}

struct State {
    stopped: bool,
    paused: bool,
    over: bool,
    /// Where the clock stands, in seconds, or stood when it began to run.
    from: f64,
    /// Since when it runs.
    since: Option<Instant>,
    /// Until when it waits for those that aren't ready.
    patience: Instant,
    parts: [Part; 2],
    fit: Option<Fit>,
    /// What is laid over its frames, and whether that is new.
    laid: Laid,
    relaid: bool,
    /// Whether the frame on the screen has the bar's body.
    has_bar: bool,
    /// Of 100.
    volume: i32,
    muted: bool,
    player: Option<Child>,
    /// The player was ended: sound needs a new one.
    hushed: bool,
    silent: Option<Failed>,
}

#[derive(Default)]
struct Part {
    /// Whether the file has it and it still plays.
    here: bool,
    ready: bool,
    ended: bool,
    /// Counts the places it was sent to. Whoever plays an earlier one leaves off.
    leg: u32,
    decoder: Option<Child>,
}

/// A place a part was sent to, to play on from there.
struct Leg {
    number: u32,
    from: f64,
    fit: Option<Fit>,
}

/// The frame on the screen: as it was decoded, and with what is laid over it.
#[derive(Default)]
struct Plate<'a> {
    notice: Option<&'a (dyn Fn(Note) + Sync)>,
    size: Size,
    /// Of the frames to come, and of all that are put from now on.
    asked: Size,
    frame: Vec<u8>,
    covered: Vec<u8>,
    laid: Laid,
}

impl Plate<'_> {
    /// Takes the next frame, and gives the memory of this one for the one after.
    fn take(&mut self, next: &mut Vec<u8>, size: Size) {
        if self.size != size {
            self.frame = vec![0; next.len()];
            self.size = size;
        }
        std::mem::swap(next, &mut self.frame);
    }

    /// Puts it on the screen; `false` while there is no memory free for that.
    fn put(&mut self, run: &Run, frames: &mut Frames) -> bool {
        let laid = run.state().laid;
        let stride = self.size.w as usize * 4;
        let shown = if laid.of == self.size {
            self.covered.clone_from(&self.frame);
            laid.paint(&mut Pixels { bytes: &mut self.covered, size: self.size });
            &self.covered
        } else {
            &self.frame
        };
        let is_put = frames.put(shown, stride);
        if is_put {
            self.laid = laid;
            let has_bar = laid.of == self.size && laid.has_bar();
            let had_bar = std::mem::replace(&mut run.state().has_bar, has_bar);
            if let Some(notice) = self.notice.filter(|_| has_bar && !had_bar) {
                notice(Note::Bar);
            }
        }
        is_put
    }

    /// While it stands still: here it is noticed when the terminal lost the frame it had, and
    /// when something else is to lie over it.
    fn rest(&mut self, run: &Run, frames: &mut Frames) {
        _ = frames.wait(Duration::ZERO);
        let laid = run.state().laid;
        if laid != self.laid && laid.of == self.size && self.asked == self.size {
            self.put(run, frames);
        }
    }
}

/// What a part does next.
#[derive(Debug, PartialEq)]
enum Next {
    /// The moment is there: the clock says so much.
    Due(f64),
    /// The clock waits for this part.
    GetReady,
    /// This leg is over.
    Leave,
}

impl State {
    fn at(&self, now: Instant) -> f64 {
        self.from + self.since.map_or(0.0, |since| (now - since).as_secs_f64())
    }

    /// Lets the clock run once everybody is ready, or was waited for long enough.
    fn tend(&mut self, now: Instant) {
        let ready = self.parts.iter().all(|part| !part.here || part.ended || part.ready);
        if self.since.is_none() && !self.paused && !self.over && (ready || now >= self.patience) {
            self.since = Some(now);
        }
    }

    /// Stops the clock at `at` until everybody is ready again.
    fn hold(&mut self, at: f64) {
        self.from = at;
        self.since = None;
        self.patience = Instant::now() + PATIENCE;
    }

    fn go(&mut self, to: f64) {
        self.hold(to);
        self.over = false;
        for (which, part) in self.parts.iter_mut().enumerate() {
            part.leg = part.leg.wrapping_add(1);
            part.ended = false;
            // a frame on its way is let through: else a quick drag would show none at all
            if part.ready || which == SOUND {
                kill(&mut part.decoder);
            }
            part.ready = false;
        }
    }

    /// Ends the player, so that nothing more is heard. The next one is started when needed.
    fn hush(&mut self) {
        kill(&mut self.player);
        self.hushed = true;
        self.parts[SOUND].ready = false;
    }
}

/// Ends it without waiting for that: whoever reads from it takes it in.
fn kill(child: &mut Option<Child>) {
    if let Some(child) = child {
        _ = child.kill();
    }
}

fn reap(child: Option<Child>) {
    if let Some(mut child) = child {
        _ = child.kill();
        _ = child.wait();
    }
}

impl Run {
    /// Begins at `from` seconds, once [`Run::play`] is called; paused it shows the frame there.
    /// `fit` says how its frames are made if there are any.
    pub fn new(fit: Option<Fit>, sound: bool, from: f64, paused: bool) -> Self {
        let part = |here| Part { here, ..Part::default() };
        let state = State {
            stopped: false,
            paused,
            over: false,
            from,
            since: None,
            patience: Instant::now() + PATIENCE,
            parts: [part(fit.is_some()), part(sound)],
            fit,
            laid: Laid::default(),
            relaid: false,
            has_bar: false,
            volume: 100,
            muted: false,
            player: None,
            hushed: true,
            silent: None,
        };
        Self { state: Mutex::new(state), changed: Condvar::new() }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn with<T>(&self, call: impl FnOnce(&mut State) -> T) -> T {
        let answer = call(&mut self.state());
        self.changed.notify_all();
        answer
    }

    /// Ends all of it at once.
    pub fn stop(&self) {
        self.with(|state| {
            state.stopped = true;
            state.parts.iter_mut().for_each(|part| kill(&mut part.decoder));
            state.hush();
        });
    }

    /// Pauses it or lets it go on; from the start if it was over.
    pub fn toggle(&self) {
        let paused = self.with(|state| {
            if state.over {
                state.go(0.0);
                state.paused = true;
            }
            state.paused
        });
        self.pause(!paused);
    }

    pub fn pause(&self, pause: bool) {
        self.with(|state| {
            if state.paused == pause {
                return;
            }
            let at = state.at(Instant::now());
            state.paused = pause;
            state.hold(at);
            if pause {
                state.hush();
            }
        });
    }

    /// Goes to `to` seconds, and shows the frame there also while paused.
    pub fn seek(&self, to: f64) {
        self.with(|state| state.go(to.max(0.0)));
    }

    /// Makes the frames anew from now on, for another room; once it is over, when it is played
    /// again.
    pub fn refit(&self, fit: Fit) {
        self.with(|state| {
            if state.fit.is_none_or(|old| old == fit) {
                return;
            }
            state.fit = Some(fit);
            if !state.over {
                state.parts[VIDEO].leg = state.parts[VIDEO].leg.wrapping_add(1);
                kill(&mut state.parts[VIDEO].decoder);
            }
        });
    }

    /// Whether the frame on the screen has the bar's body, all of it.
    pub fn has_bar(&self) -> bool {
        self.state().has_bar
    }

    /// Lays something else over its frames from now on, also over the one that stands still.
    pub fn lay(&self, laid: Laid) {
        if self.state().laid != laid {
            self.with(|state| (state.laid, state.relaid) = (laid, true));
        }
    }

    /// `volume` is of 100.
    pub fn set_volume(&self, volume: i32, muted: bool) {
        let mut state = self.state();
        (state.volume, state.muted) = (volume.clamp(0, 100), muted);
    }

    pub fn standing(&self) -> Standing {
        let state = self.state();
        Standing {
            at: state.at(Instant::now()),
            paused: state.paused,
            over: state.over,
            silent: state.silent.clone(),
        }
    }

    // ---- what plays ------------------------------------------------------------------------

    /// Plays it until [`Run::stop`], also past its end, from where it can be sent back.
    /// `notice` is called from the threads that play.
    pub fn play(
        &self,
        source: &Source,
        screen: Option<Screen>,
        players: &[Player],
        notice: &(dyn Fn(Note) + Sync),
    ) -> Result<(), Failed> {
        thread::scope(|scope| {
            let sound = self.state().parts[SOUND].here;
            match screen {
                Some(screen) => {
                    if sound {
                        scope.spawn(|| self.sound(source, players, notice));
                    }
                    let shown = self.show(source, screen, notice);
                    if shown.is_err() {
                        self.stop();
                    }
                    shown
                }
                None => {
                    self.sound(source, players, notice);
                    Ok(())
                }
            }
        })
    }

    fn sleep<'a>(&self, state: MutexGuard<'a, State>, limit: Duration) -> MutexGuard<'a, State> {
        self.changed.wait_timeout(state, limit).unwrap_or_else(PoisonError::into_inner).0
    }

    /// Waits for a leg after `last`; sound also until it isn't paused. `None` when it is
    /// stopped. `idle` is called now and then meanwhile.
    fn leg(&self, which: usize, last: Option<u32>, mut idle: impl FnMut()) -> Option<Leg> {
        let mut state = self.state();
        loop {
            if state.stopped {
                return None;
            }
            let number = state.parts[which].leg;
            if last != Some(number) && !(which == SOUND && state.paused) {
                let head_start = if state.since.is_some() { HEAD_START } else { 0.0 };
                let from = state.at(Instant::now()) + head_start;
                return Some(Leg { number, from, fit: state.fit });
            }
            state = self.sleep(state, REST);
            drop(state);
            idle();
            state = self.state();
        }
    }

    /// Waits until the clock stands at `when`.
    fn until(&self, which: usize, leg: u32, when: f64, mut idle: impl FnMut()) -> Next {
        let mut state = self.state();
        loop {
            if state.stopped || state.parts[which].leg != leg {
                return Next::Leave;
            }
            let now = Instant::now();
            state.tend(now);
            if !state.paused && !state.parts[which].ready {
                return Next::GetReady;
            }
            let at = state.at(now);
            let limit = match state.since {
                Some(_) if at >= when => return Next::Due(at),
                Some(_) => Duration::from_secs_f64(when - at),
                None if state.paused => REST,
                None => state.patience.saturating_duration_since(now),
            };
            state = self.sleep(state, limit.min(REST));
            if state.since.is_none() || std::mem::take(&mut state.relaid) {
                drop(state);
                idle();
                state = self.state();
            }
        }
    }

    fn ready(&self, which: usize, leg: u32) {
        self.with(|state| {
            // a pause has ended the player meanwhile
            let hushed = which == SOUND && state.hushed;
            let part = &mut state.parts[which];
            part.ready |= part.leg == leg && !hushed;
            state.tend(Instant::now());
        });
    }

    /// The leg is played to its end; `false` if it isn't the last one any more.
    fn ended(&self, which: usize, leg: u32) -> bool {
        self.with(|state| {
            if state.parts[which].leg != leg || state.stopped {
                return false;
            }
            state.parts[which].ended = true;
            if state.parts.iter().all(|part| !part.here || part.ended) {
                let at = state.at(Instant::now());
                state.hold(at);
                state.over = true;
            }
            true
        })
    }

    /// Starts the decoder of a part and answers what it writes.
    fn decode(&self, which: usize, leg: u32, mut command: Command) -> Result<ChildStdout, Failed> {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| match error.kind() {
                io::ErrorKind::NotFound => Failed::Missing("ffmpeg"),
                _ => Failed::Hindered(format!("ffmpeg: {error}")),
            })?;
        tool::hold(&child, tool::MEDIA);
        let out = child.stdout.take().expect("asked for a pipe");
        let (old, wanted) = {
            let mut state = self.state();
            let part = &mut state.parts[which];
            let old = part.decoder.replace(child);
            let wanted = part.leg == leg;
            (old, wanted && !state.stopped)
        };
        reap(old);
        if wanted { Ok(out) } else { Err(Failed::Cancelled) }
    }

    fn end_decoder(&self, which: usize) {
        let child = self.state().parts[which].decoder.take();
        reap(child);
    }

    // ---- the picture -----------------------------------------------------------------------

    fn show(
        &self,
        source: &Source,
        Screen { mut frames, rate }: Screen,
        notice: &(dyn Fn(Note) + Sync),
    ) -> Result<(), Failed> {
        let (mut last, mut seen) = (None, false);
        let mut plate = Plate { notice: Some(notice), ..Plate::default() };
        loop {
            let Some(leg) = self.leg(VIDEO, last, || plate.rest(self, &mut frames)) else {
                return Ok(());
            };
            last = Some(leg.number);
            let Some(fit) = leg.fit else { return Ok(()) };
            plate.asked = fit.pixels;
            frames.resize(fit.pixels);
            let mut from = leg.from;
            let count = loop {
                let count =
                    self.show_leg(source, &mut frames, &mut plate, rate, &leg, fit, from, || {
                        if !std::mem::replace(&mut seen, true) {
                            notice(Note::Seen);
                        }
                    });
                match count {
                    // there is no frame so close to the end
                    Ok(0) if from > 0.0 && self.is_on(VIDEO, leg.number) => {
                        from = (from - 1.0).max(0.0);
                    }
                    Err(Failed::Cancelled) => break 0,
                    other => break other?,
                }
            };
            self.end_decoder(VIDEO);
            if self.is_on(VIDEO, leg.number) {
                if count == 0 {
                    return Err(Failed::Because(UNREADABLE.into()));
                }
                if self.ended(VIDEO, leg.number) {
                    notice(Note::Changed);
                }
            }
        }
    }

    fn is_on(&self, which: usize, leg: u32) -> bool {
        let state = self.state();
        !state.stopped && state.parts[which].leg == leg
    }

    /// Shows the frames from `from` seconds on, and answers how many there were.
    #[allow(clippy::too_many_arguments)]
    fn show_leg(
        &self,
        source: &Source,
        frames: &mut Frames,
        plate: &mut Plate<'_>,
        rate: f64,
        leg: &Leg,
        fit: Fit,
        from: f64,
        mut first: impl FnMut(),
    ) -> Result<u32, Failed> {
        let command = media::decoder(source.format, &source.path, None, fit, from, Some(rate));
        let mut out = self.decode(VIDEO, leg.number, command)?;
        let mut next = vec![0; fit.pixels.w as usize * 4 * fit.pixels.h as usize];
        let (mut count, mut put, mut unshown) = (0u32, Instant::now(), false);
        while out.read_exact(&mut next).is_ok() {
            count += 1;
            if count == 1 {
                plate.take(&mut next, fit.pixels);
                self.insist(frames, plate);
                first();
                self.ready(VIDEO, leg.number);
                continue;
            }
            let when = from + f64::from(count - 1) / rate;
            let late = match self.until(VIDEO, leg.number, when, || plate.rest(self, frames)) {
                Next::Due(at) => at - when,
                Next::GetReady | Next::Leave => return Ok(count),
            };
            // not before it is due: a pause shows again what is on the screen
            plate.take(&mut next, fit.pixels);
            // a late frame is left out, but never all of them
            unshown = late > 2.0 / rate && put.elapsed() < Duration::from_millis(100);
            if !unshown {
                unshown = !plate.put(self, frames);
                put = Instant::now();
            }
            if late > LOST {
                self.catch_up(late);
            }
        }
        if unshown {
            self.insist(frames, plate);
        }
        Ok(count)
    }

    /// The decoder is too slow for the video: with sound it goes on from where that is, else
    /// the clock waits for it.
    fn catch_up(&self, late: f64) {
        self.with(|state| {
            let sound = &state.parts[SOUND];
            if sound.here && !sound.ended {
                state.parts[VIDEO].leg = state.parts[VIDEO].leg.wrapping_add(1);
                kill(&mut state.parts[VIDEO].decoder);
            } else {
                state.from -= late;
            }
        });
    }

    /// Shows a frame that has to get there: the first, and the one that stays.
    fn insist(&self, frames: &mut Frames, plate: &mut Plate<'_>) {
        while !plate.put(self, frames) && !self.state().stopped {
            if frames.wait(Duration::from_millis(20)) == Wait::Over {
                return;
            }
        }
    }

    // ---- the sound -------------------------------------------------------------------------

    fn sound(&self, source: &Source, players: &[Player], notice: &(dyn Fn(Note) + Sync)) {
        let mut into = None;
        let mut last = None;
        while let Some(leg) = self.leg(SOUND, last, || ()) {
            last = Some(leg.number);
            let command = media::hearer(source.format, &source.path, leg.from);
            let heard = match self.decode(SOUND, leg.number, command) {
                Ok(out) => self.sound_leg(out, &leg, players, &mut into),
                Err(failed) => Err(failed),
            };
            self.end_decoder(SOUND);
            match heard {
                Ok(()) | Err(Failed::Cancelled) => {}
                Err(failed) => {
                    self.with(|state| {
                        state.silent = Some(failed);
                        state.parts[SOUND].here = false;
                    });
                    let leg = self.state().parts[SOUND].leg;
                    self.ended(SOUND, leg);
                    notice(Note::Changed);
                    break;
                }
            }
            if self.is_on(SOUND, leg.number) {
                into = None;
                self.let_out();
                if self.ended(SOUND, leg.number) {
                    notice(Note::Changed);
                }
            }
        }
        let player = self.state().player.take();
        reap(player);
    }

    /// Hands on the sound of a leg until its end or until it is left.
    fn sound_leg(
        &self,
        mut out: ChildStdout,
        leg: &Leg,
        players: &[Player],
        into: &mut Option<ChildStdin>,
    ) -> Result<(), Failed> {
        let mut piece = [0; PIECE];
        let (mut gain, mut broken) = (0.0, 0);
        let mut when = leg.from;
        // while the decoder starts: each takes a moment before the clock can run
        if into.is_none() || self.state().hushed {
            *into = Some(self.start_player(players)?);
        }
        while fill(&mut out, &mut piece) {
            loop {
                let at = match self.until(SOUND, leg.number, when - LEAD, || ()) {
                    Next::Leave => return Ok(()),
                    Next::GetReady => {
                        if into.is_none() || self.state().hushed {
                            *into = Some(self.start_player(players)?);
                            gain = 0.0;
                        }
                        self.ready(SOUND, leg.number);
                        continue;
                    }
                    Next::Due(at) => at,
                };
                if at - when > 0.1 {
                    break;
                }
                let to = {
                    let state = self.state();
                    let volume = if state.muted { 0 } else { state.volume };
                    (volume as f32 / 100.0).powi(2)
                };
                louden(&mut piece, gain, to);
                gain = to;
                if into.as_mut().is_some_and(|into| into.write_all(&piece).is_ok()) {
                    break;
                }
                // a pause ended it, or it ended by itself
                *into = None;
                let player = {
                    let mut state = self.state();
                    state.parts[SOUND].ready = false;
                    broken += i32::from(!state.paused);
                    state.player.take()
                };
                reap(player);
                if broken > 3 {
                    return Err(Failed::Because("the sound server takes no sound".into()));
                }
            }
            when += PIECE_SECONDS;
        }
        Ok(())
    }

    /// Starts the first player that works, and waits until it takes in sound: before that the
    /// clock would run ahead of what is heard.
    fn start_player(&self, players: &[Player]) -> Result<ChildStdin, Failed> {
        let old = self.state().player.take();
        reap(old);
        for player in players {
            let mut command = Command::new(player.program);
            command.args(player.arguments);
            command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
            let Ok(mut child) = command.spawn() else { continue };
            let mut into = child.stdin.take().expect("asked for a pipe");
            let begun = Instant::now();
            let mut works = into.write_all(&[0; PIECE]).is_ok();
            while works && ioctl_fionread(&into).is_ok_and(|left| left > 0) {
                works = child.try_wait().is_ok_and(|ended| ended.is_none());
                if begun.elapsed() > PATIENCE / 2 || self.state().stopped {
                    break;
                }
                thread::sleep(Duration::from_millis(2));
            }
            if !works {
                reap(Some(child));
                continue;
            }
            let mut state = self.state();
            state.player = Some(child);
            state.hushed = false;
            if state.stopped || state.paused {
                state.hush();
            }
            return Ok(into);
        }
        let names: Vec<_> = players.iter().map(|player| player.program).collect();
        Err(Failed::Because(format!("no sound: none of {} works", names.join(", "))))
    }

    /// Lets the player say what it still has, now that its input is closed.
    fn let_out(&self) {
        let until = Instant::now() + Duration::from_millis(500);
        let mut state = self.state();
        while Instant::now() < until && !state.stopped {
            match state.player.as_mut().map(Child::try_wait) {
                Some(Ok(None)) => state = self.sleep(state, Duration::from_millis(20)),
                _ => break,
            }
        }
        let player = state.player.take();
        drop(state);
        reap(player);
    }
}

/// Fills `piece`, with silence where the sound ends in it; `false` when there is no more.
fn fill(out: &mut impl Read, piece: &mut [u8]) -> bool {
    let mut got = 0;
    while got < piece.len() {
        match out.read(&mut piece[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    piece[got..].fill(0);
    got > 0
}

/// Makes a piece as loud as said, gliding from one to the other: a step would be heard.
fn louden(piece: &mut [u8], from: f32, to: f32) {
    if from == 1.0 && to == 1.0 {
        return;
    }
    let frames = piece.as_chunks_mut::<4>().0;
    let step = (to - from) / frames.len() as f32;
    for (at, frame) in frames.iter_mut().enumerate() {
        let gain = from + step * (at + 1) as f32;
        for sample in frame.as_chunks_mut::<2>().0 {
            *sample = ((f32::from(i16::from_le_bytes(*sample)) * gain) as i16).to_le_bytes();
        }
    }
}

#[cfg(test)]
mod tests;
