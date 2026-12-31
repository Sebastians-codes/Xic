//! A picture in a frame as large as its room: fitted, zoomed, moved about and turned. A thread
//! draws it, only when something changed, so the window never waits for a large one.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use qxtui::Size;
use qxtui::terminal::pictures::{Frames, Wait};

use super::blend::{Area, Laid, Pixels};

/// How long it takes from one zoom to the next.
const EASE: Duration = Duration::from_millis(160);
/// How often it looks after the frame it left on the screen.
const REST: Duration = Duration::from_millis(500);
/// Each step makes it larger by this.
const STEP: f32 = 1.25;
/// Four screen pixels for one of the picture's: beyond that there is nothing more to see.
const MOST: f32 = 4.0;

/// The picture at one size.
pub struct Level {
    pub size: Size,
    pub bytes: Vec<u8>,
}

/// How it is looked at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    /// Screen pixels for one of the picture's.
    pub zoom: f32,
    /// What of the picture is in the middle, in its own pixels.
    pub middle: [f32; 2],
    /// Quarter turns to the right.
    pub turn: f32,
}

/// The room a picture has: a frame of `size` pixels, the picture's middle at `home`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub size: Size,
    pub home: [f32; 2],
    /// What the terminal can tell apart: a picture at rest begins and ends on it.
    pub grid: [f32; 2],
    /// How many of its pixels are one of the screen's.
    pub scale: f32,
}

pub struct Loupe {
    /// The picture's own size.
    side: [f32; 2],
    /// For as long as it is there: another room gets a loupe of its own.
    pub room: Room,
    state: Mutex<State>,
    changed: Condvar,
}

struct State {
    over: bool,
    laid: Laid,
    want: Eye,
    /// Where it comes from, and since when.
    from: Eye,
    since: Option<Instant>,
    levels: Vec<Arc<Level>>,
    /// Fits its room, whatever that is.
    fits: bool,
    /// Whether the frame on the screen has the bar's body.
    has_bar: bool,
}

impl Loupe {
    pub fn new(side: [f32; 2], room: Room, fitted: Level, laid: Laid) -> Self {
        let eye = Eye {
            zoom: fitting(side, room, 0.0),
            middle: [side[0] / 2.0, side[1] / 2.0],
            turn: 0.0,
        };
        let state = State {
            over: false,
            laid,
            want: eye,
            from: eye,
            since: None,
            levels: vec![Arc::new(fitted)],
            fits: true,
            has_bar: false,
        };
        Self { side, room, state: Mutex::new(state), changed: Condvar::new() }
    }

    /// The same picture in another room, looked at in the same way.
    pub fn moved(&self, room: Room) -> Self {
        let state = self.state();
        let mut eye = state.want;
        eye.zoom = if state.fits {
            fitting(self.side, room, eye.turn)
        } else {
            eye.zoom * room.scale / self.room.scale
        };
        eye.middle = held(self.side, eye, room.size);
        let state = State {
            over: false,
            laid: state.laid,
            want: eye,
            from: eye,
            since: None,
            levels: state.levels.clone(),
            fits: state.fits,
            has_bar: false,
        };
        Self { side: self.side, room, state: Mutex::new(state), changed: Condvar::new() }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn with<T>(&self, call: impl FnOnce(&mut State) -> T) -> T {
        let answer = call(&mut self.state());
        self.changed.notify_all();
        answer
    }

    pub fn stop(&self) {
        self.with(|state| state.over = true);
    }

    pub fn lay(&self, laid: Laid) {
        if self.state().laid != laid {
            self.with(|state| state.laid = laid);
        }
    }

    /// Whether the frame on the screen has the bar's body, all of it.
    pub fn has_bar(&self) -> bool {
        self.state().has_bar
    }

    /// The picture made for another room, unless it is there at its own size.
    pub fn renew(&self, fitted: &Arc<Level>) {
        self.with(|state| {
            if state.levels.len() == 1 {
                state.levels = vec![Arc::clone(fitted)];
            }
        });
    }

    /// Whether it is looked at closer than what there is of it allows, or from so far away that
    /// it needs a smaller one.
    pub fn needs_more(&self) -> bool {
        let state = self.state();
        let [level] = &state.levels[..] else { return false };
        let (wide, own) = (self.side[0] * state.want.zoom, self.side[0]);
        let has = level.size.w as f32;
        (wide > has * 1.02 && has < own) || wide < has * 0.6
    }

    /// The picture at more sizes: its own, and halves of that.
    pub fn sharpen(&self, levels: &[Arc<Level>]) {
        self.with(|state| {
            state.levels.extend_from_slice(levels);
            state.levels.sort_by_key(|level| level.size.w);
        });
    }

    /// Whether it has the picture at its full size.
    pub fn is_sharp(&self) -> bool {
        self.state().levels.len() > 1
    }

    /// How large it is shown once it got there, of its own size.
    pub fn percent(&self) -> f32 {
        let state = self.state();
        state.want.zoom / self.room.scale * 100.0
    }

    /// Where the picture is within its frame, as far as that shows it, in the screen's pixels.
    pub fn seen(&self) -> Area {
        let state = self.state();
        let scale = self.room.scale;
        cut(outline(self.side, state.want, self.room), self.room.size).map(|at| at / scale)
    }

    /// What of the picture is in the middle of its room.
    #[cfg(test)]
    pub fn middle(&self) -> [f32; 2] {
        self.state().want.middle
    }

    /// Whether there is more of it than its room shows.
    pub fn is_cut(&self) -> bool {
        let state = self.state();
        let [wide, high] = turned(self.side, state.want.turn);
        let zoom = state.want.zoom;
        wide * zoom > self.room.size.w as f32 + 0.5 || high * zoom > self.room.size.h as f32 + 0.5
    }

    /// Goes to `eye`, by and by if `gently`.
    fn go(&self, state: &mut State, mut eye: Eye, gently: bool) {
        eye.middle = held(self.side, eye, self.room.size);
        let now = Instant::now();
        let from = between(state, now);
        (state.want, state.from) = (eye, from);
        state.since = (gently && from != eye).then_some(now);
        if state.since.is_none() {
            state.from = eye;
        }
    }

    /// Larger or smaller by `steps`; what is at `at`, in the screen's pixels, stays there. Stops
    /// at the picture's own size and at the one that fits on the way past them.
    pub fn step(&self, steps: i32, at: Option<[f32; 2]>, gently: bool) {
        self.with(|state| {
            let old = state.want.zoom;
            let fit = fitting(self.side, self.room, state.want.turn);
            let mut zoom = old * STEP.powi(steps);
            for stop in [self.room.scale, fit] {
                if (old < stop * 0.999 && zoom > stop) || (old > stop * 1.001 && zoom < stop) {
                    zoom = stop;
                }
            }
            self.zoom(state, zoom, at, gently);
        });
    }

    /// Its own size if it fits its room now, else that.
    pub fn toggle(&self, at: Option<[f32; 2]>, gently: bool) {
        self.with(|state| {
            let zoom = if state.fits { self.room.scale } else { 0.0 };
            self.zoom(state, zoom, at, gently);
        });
    }

    /// So many screen pixels for one of its own; 0 fits it into its room.
    pub fn set(&self, zoom: f32, gently: bool) {
        self.with(|state| self.zoom(state, zoom * self.room.scale, None, gently));
    }

    fn zoom(&self, state: &mut State, zoom: f32, at: Option<[f32; 2]>, gently: bool) {
        let old = state.want;
        let fit = fitting(self.side, self.room, old.turn);
        // a picture larger than its room is never needed smaller than that
        let scale = self.room.scale;
        let zoom = zoom.clamp(fit.min(scale), (MOST * scale).max(fit));
        state.fits = (zoom - fit).abs() < fit * 0.001;
        let away = at.map_or([0.0; 2], |at| {
            let home = self.room.home;
            back([at[0] * scale - home[0], at[1] * scale - home[1]], old.turn)
        });
        let along = |n: usize| old.middle[n] + away[n] / old.zoom - away[n] / zoom;
        self.go(state, Eye { zoom, middle: [along(0), along(1)], ..old }, gently);
    }

    /// Moves it by so many pixels of the screen.
    pub fn drag(&self, by: [f32; 2]) {
        self.with(|state| {
            let eye = state.want;
            let by = back(by, eye.turn);
            let along = |n: usize| eye.middle[n] - by[n] * self.room.scale / eye.zoom;
            self.go(state, Eye { middle: [along(0), along(1)], ..eye }, false);
        });
    }

    /// A quarter turn to the right.
    pub fn turn(&self, gently: bool) {
        self.with(|state| {
            let mut eye = Eye { turn: state.want.turn + 1.0, ..state.want };
            if state.fits {
                eye.zoom = fitting(self.side, self.room, eye.turn);
            }
            self.go(state, eye, gently);
        });
    }

    /// Draws it into `frames` until [`Loupe::stop`]. `seen` is called once there is something,
    /// and whenever the bar's body is back in it.
    pub fn show(&self, mut frames: Frames, seen: impl Fn()) {
        let mut frame: Vec<u8> = Vec::new();
        let mut shown: Option<(Eye, Laid, Room, usize)> = None;
        loop {
            let (eye, laid, room, levels, moves) = {
                let state = self.state();
                if state.over {
                    return;
                }
                let eye = between(&state, Instant::now());
                (eye, state.laid, self.room, state.levels.clone(), eye != state.want)
            };
            let new = (eye, laid, room, levels.len());
            if shown != Some(new) {
                let size = room.size;
                frames.resize(size);
                frame.clear();
                frame.resize(size.w as usize * 4 * size.h as usize, 0);
                let mut pixels = Pixels { bytes: &mut frame, size };
                let picture = draw(&mut pixels, self.side, eye, room, &levels);
                if laid.of == size {
                    // corners belong to a picture that stands straight
                    let radius = if eye.turn.fract() == 0.0 { laid.radius } else { 0.0 };
                    Laid { picture, radius, ..laid }.paint(&mut pixels);
                }
                if frames.put(&frame, size.w as usize * 4) {
                    let is_first = shown.replace(new).is_none();
                    let has_bar = laid.of == size && laid.has_bar();
                    let had_bar = std::mem::replace(&mut self.state().has_bar, has_bar);
                    if is_first || has_bar && !had_bar {
                        seen();
                    }
                }
            }
            if shown != Some(new) || moves {
                // about as often as a screen shows something new
                let rest = match frames.wait(Duration::from_millis(8)) {
                    Wait::Over => return,
                    Wait::Hidden => 50,
                    _ => 8,
                };
                std::thread::sleep(Duration::from_millis(rest));
                continue;
            }
            // here it is noticed when the terminal lost the frame it had
            if frames.wait(Duration::ZERO) == Wait::Over {
                return;
            }
            let state = self.state();
            let same = (state.want, state.laid, self.room, state.levels.len()) == new;
            if same && !state.over {
                drop(self.changed.wait_timeout(state, REST));
            }
        }
    }
}

/// Where it is on its way at `now`. The size goes along evenly as it is seen, so what is under
/// the pointer stays there all the way.
fn between(state: &State, now: Instant) -> Eye {
    let Some(since) = state.since else { return state.want };
    let part = (now - since).as_secs_f32() / EASE.as_secs_f32();
    if part >= 1.0 {
        return state.want;
    }
    let part = 1.0 - (1.0 - part).powi(3);
    let (from, to) = (state.from, state.want);
    let mix = |a: f32, b: f32| a + (b - a) * part;
    Eye {
        zoom: 1.0 / mix(1.0 / from.zoom, 1.0 / to.zoom),
        middle: [mix(from.middle[0], to.middle[0]), mix(from.middle[1], to.middle[1])],
        turn: mix(from.turn, to.turn),
    }
}

/// By how much a tiny picture is blown up at once.
fn grown([wide, high]: [f32; 2]) -> f32 {
    let longest = wide.max(high);
    if longest < 128.0 { (128.0 / longest.max(1.0)).floor() } else { 1.0 }
}

fn turned([wide, high]: [f32; 2], turn: f32) -> [f32; 2] {
    if turn.round().rem_euclid(2.0) == 0.0 { [wide, high] } else { [high, wide] }
}

/// The zoom at which all of it is in `room`; a small one keeps its size.
fn fitting(side: [f32; 2], room: Room, turn: f32) -> f32 {
    let [wide, high] = turned(side, turn);
    let most = grown(side) * room.scale;
    (room.size.w as f32 / wide).min(room.size.h as f32 / high).min(most).max(1e-4)
}

/// The size in pixels of a picture that fits `room`.
pub fn fitted(side: [f32; 2], room: Room) -> Size {
    let zoom = fitting(side, room, 0.0);
    let on = |side: f32, grid: f32, most: i32| {
        let grid = grid.max(1.0);
        (((side * zoom / grid).round().max(1.0) * grid) as i32).clamp(1, most.max(1))
    };
    let Room { size, grid, .. } = room;
    Size::new(on(side[0], grid[0], size.w), on(side[1], grid[1], size.h))
}

/// The eye's middle, held so that the picture fills its room as far as it can.
fn held(side: [f32; 2], eye: Eye, room: Size) -> [f32; 2] {
    let [wide, high] = turned([room.w as f32, room.h as f32], eye.turn);
    let along = |middle: f32, side: f32, view: f32| {
        let half = view / 2.0 / eye.zoom;
        if half * 2.0 >= side { side / 2.0 } else { middle.clamp(half, side - half) }
    };
    [along(eye.middle[0], side[0], wide), along(eye.middle[1], side[1], high)]
}

/// A way on the screen as one in the picture, turned back.
fn back([x, y]: [f32; 2], turn: f32) -> [f32; 2] {
    let (sin, cos) = quarter(turn);
    [x * cos + y * sin, y * cos - x * sin]
}

fn quarter(turn: f32) -> (f32, f32) {
    match turn.rem_euclid(4.0) {
        // exact, so that straight pictures stay straight
        0.0 => (0.0, 1.0),
        1.0 => (1.0, 0.0),
        2.0 => (0.0, -1.0),
        3.0 => (-1.0, 0.0),
        turn => (turn * std::f32::consts::FRAC_PI_2).sin_cos(),
    }
}

/// Where the picture is in its room, also outside of it.
fn outline(side: [f32; 2], eye: Eye, room: Room) -> Area {
    let [wide, high] = turned(side, eye.turn).map(|side| side * eye.zoom);
    // from its middle to the eye's
    let (sin, cos) = quarter(eye.turn);
    let away = [side[0] / 2.0 - eye.middle[0], side[1] / 2.0 - eye.middle[1]];
    let x = room.home[0] + (away[0] * cos - away[1] * sin) * eye.zoom - wide / 2.0;
    let y = room.home[1] + (away[0] * sin + away[1] * cos) * eye.zoom - high / 2.0;
    let on = |at: f32, grid: f32| (at / grid.max(1.0)).round() * grid.max(1.0);
    let [left, top] = [on(x, room.grid[0]), on(y, room.grid[1])];
    let [wide, high] = [on(wide, room.grid[0]), on(high, room.grid[1])];
    [left, top, left + wide.max(1.0), top + high.max(1.0)]
}

fn cut([left, top, right, bottom]: Area, room: Size) -> Area {
    [left.max(0.0), top.max(0.0), right.min(room.w as f32), bottom.min(room.h as f32)]
}

/// Draws the picture as `eye` sees it into an empty frame, and answers where it is there.
fn draw(
    into: &mut Pixels<'_>,
    side: [f32; 2],
    eye: Eye,
    room: Room,
    levels: &[Arc<Level>],
) -> Area {
    let place = outline(side, eye, room);
    let seen = cut(place, room.size);
    // the smallest with enough in it
    let wanted = side[0] * eye.zoom;
    let Some(level) =
        levels.iter().find(|level| level.size.w as f32 >= wanted * 0.8).or(levels.last())
    else {
        return seen;
    };
    let straight = eye.turn.fract() == 0.0;
    let (wide, high) = (place[2] - place[0], place[3] - place[1]);
    let same = level.size == Size::new(wide as i32, high as i32);
    if eye.turn.rem_euclid(4.0) == 0.0 && same {
        super::blend::copy(into, [place[0] as i32, place[1] as i32], &level.bytes, level.size);
        return seen;
    }
    // from a pixel of the frame to one of the level
    let (sin, cos) = quarter(eye.turn);
    let (step, first): ([f32; 4], [f32; 2]) = {
        let [of_wide, of_high] = [level.size.w as f32, level.size.h as f32];
        // the picture's own sides on the screen: the grid may have changed them a little
        let [across, down] = if straight {
            turned([wide, high], eye.turn)
        } else {
            side.map(|side| side * eye.zoom)
        };
        let (sx, sy) = (of_wide / across, of_high / down);
        let step = [cos * sx, sin * sx, -sin * sy, cos * sy];
        let from = if straight {
            [(place[0] + place[2]) / 2.0, (place[1] + place[3]) / 2.0]
        } else {
            let away = [side[0] / 2.0 - eye.middle[0], side[1] / 2.0 - eye.middle[1]];
            [
                room.home[0] + (away[0] * cos - away[1] * sin) * eye.zoom,
                room.home[1] + (away[0] * sin + away[1] * cos) * eye.zoom,
            ]
        };
        let at = |x: f32, y: f32| [step[0] * x + step[1] * y, step[2] * x + step[3] * y];
        let start = at(0.5 - from[0], 0.5 - from[1]);
        (step, [start[0] + of_wide / 2.0, start[1] + of_high / 2.0])
    };
    let whole = [0.0, 0.0, room.size.w as f32, room.size.h as f32];
    let within = if straight { seen } else { whole };
    let [left, top, right, bottom] = within.map(|at| at.round().max(0.0) as usize);
    let row = into.size.w as usize * 4;
    for y in top..bottom.min(into.size.h as usize) {
        let line = &mut into.bytes[y * row + left * 4..y * row + right.max(left) * 4];
        let (x, down) = (left as f32, y as f32);
        let mut at =
            [first[0] + step[0] * x + step[1] * down, first[1] + step[2] * x + step[3] * down];
        for pixel in line.as_chunks_mut::<4>().0 {
            sample(level, at, pixel);
            at = [at[0] + step[0], at[1] + step[2]];
        }
    }
    seen
}

/// The colour at `at`, between the four pixels around it. Outside of the picture there is none.
pub fn sample(level: &Level, at: [f32; 2], into: &mut [u8]) {
    let (wide, high) = (level.size.w, level.size.h);
    let is_out = |at: f32, side: i32| at < -0.01 || at > side as f32 + 0.01;
    if is_out(at[0], wide) || is_out(at[1], high) {
        return;
    }
    let (x, y) = ((at[0] - 0.5).max(0.0), (at[1] - 0.5).max(0.0));
    let (left, top) = ((x as i32).min(wide - 1), (y as i32).min(high - 1));
    let (right, bottom) = ((left + 1).min(wide - 1), (top + 1).min(high - 1));
    let part = |at: f32, first: i32| (((at - first as f32) * 256.0) as u32).min(256);
    let (px, py) = (part(x, left), part(y, top));
    let of = |x: i32, y: i32| {
        let at = (y as usize * wide as usize + x as usize) * 4;
        &level.bytes[at..at + 4]
    };
    let corners = [of(left, top), of(right, top), of(left, bottom), of(right, bottom)];
    let shares = [(256 - px) * (256 - py), px * (256 - py), (256 - px) * py, px * py];
    let alpha: u32 =
        corners.iter().zip(shares).map(|(c, share)| u32::from(c[3]) * (share >> 8)).sum();
    if alpha == 0 {
        return;
    }
    if corners.iter().all(|corner| corner[3] == 255) {
        for n in 0..3 {
            let sum: u32 =
                corners.iter().zip(shares).map(|(c, share)| u32::from(c[n]) * share).sum();
            into[n] = (sum >> 16) as u8;
        }
        into[3] = 255;
        return;
    }
    for n in 0..3 {
        let sum: u32 = corners
            .iter()
            .zip(shares)
            .map(|(c, share)| u32::from(c[n]) * u32::from(c[3]) * (share >> 8) / 256)
            .sum();
        into[n] = (sum * 256 / alpha).min(255) as u8;
    }
    into[3] = (alpha >> 8).min(255) as u8;
}

/// `whole` and halves of it, down to about `least` columns: a far smaller picture is made from
/// one near its size, or it would flicker.
pub fn halves(whole: Level, least: i32) -> Vec<Arc<Level>> {
    let mut all = vec![Arc::new(whole)];
    while let Some(last) = all.last()
        && last.size.w / 2 >= least.max(1)
        && last.size.h >= 2
    {
        let next = half(last);
        all.push(Arc::new(next));
    }
    all
}

fn half(of: &Level) -> Level {
    let size = Size::new(of.size.w / 2, of.size.h / 2);
    let row = of.size.w as usize * 4;
    let mut bytes = Vec::with_capacity(size.w as usize * 4 * size.h as usize);
    for y in 0..size.h as usize {
        let (upper, lower) =
            (&of.bytes[2 * y * row..][..row], &of.bytes[(2 * y + 1) * row..][..row]);
        for (up, down) in upper.as_chunks::<8>().0.iter().zip(lower.as_chunks::<8>().0) {
            let four = [&up[..4], &up[4..], &down[..4], &down[4..]];
            let alpha: u32 = four.iter().map(|pixel| u32::from(pixel[3])).sum();
            for n in 0..3 {
                let sum: u32 =
                    four.iter().map(|pixel| u32::from(pixel[n]) * u32::from(pixel[3])).sum();
                bytes.push((sum + alpha / 2).checked_div(alpha).unwrap_or(0) as u8);
            }
            bytes.push((alpha / 4) as u8);
        }
    }
    Level { size, bytes }
}

#[cfg(test)]
mod tests;
