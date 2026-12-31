//! The rings as they change: one video that a thread of its own paints, from what it shows
//! to what it is to show. The picture is never taken away, so nothing flashes.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use qxtui::terminal::pictures::{Frames, Wait};
use qxtui::{Rect, Size};

use super::arcs::Arc;
use super::paint::{self, Dial, Scene, Slice, Window, paint_into, reach, whole};

/// Into a folder, or out of it.
const ZOOM: Duration = Duration::from_millis(220);
/// To the sizes a count brought: as long as the view waits between two of them.
pub(super) const GROW: Duration = Duration::from_millis(250);
/// To what the pointer is on.
pub(super) const LIGHT: Duration = Duration::from_millis(150);

/// A way through one layout: between all of it and what lies below one of its arcs.
pub(super) struct Way {
    pub slices: Vec<Slice>,
    pub arc: Arc,
    /// Towards them, or back to the whole.
    pub inwards: bool,
}

impl Way {
    fn window(&self, time: f64) -> Window {
        let part = eased(time);
        Window::towards(&self.arc, if self.inwards { part } else { 1.0 - part })
    }
}

/// Slow away and slow to stop.
fn eased(time: f64) -> f64 {
    let time = time.clamp(0.0, 1.0);
    time * time * (3.0 - 2.0 * time)
}

pub(super) enum Change {
    /// Over to the new slices in this long.
    Over(Duration),
    /// Through a folder first; the new slices are what it ends on.
    Zoom(Way),
}

struct Order {
    slices: Vec<Slice>,
    dial: Dial,
    change: Change,
}

/// One picture on the way: a scene, and what it fades into.
struct Picture {
    slices: Vec<Slice>,
    window: Window,
    into: Option<(Vec<Slice>, f64)>,
}

impl Picture {
    fn of(slices: Vec<Slice>) -> Self {
        Self { slices, window: Window::WHOLE, into: None }
    }

    fn paint(&self, pixels: &mut [u8], stride: usize, dial: Dial, area: Rect) {
        let scene = |slices| Scene { slices, window: self.window };
        let into = self.into.as_ref().map(|(slices, part)| (scene(slices), *part));
        paint_into(pixels, stride, dial, paint::Order::Bgra, scene(&self.slices), into, area);
    }
}

/// The frames remembered: more than a video has buffers to go round.
const BEHIND: usize = 8;

/// What the frames before have shown, so that only what changed is painted again.
#[derive(Default)]
struct History {
    last: Option<(Dial, Picture)>,
    /// What each frame changed, the latest first.
    behind: VecDeque<Rect>,
}

impl History {
    /// What of `next` differs from the frame shown before.
    fn changed(&self, dial: Dial, next: &Picture) -> Rect {
        let Some((of, last)) = &self.last else { return whole(dial) };
        let same_place = (last.window, next.window) == (Window::WHOLE, Window::WHOLE);
        if *of != dial || !same_place || last.into.is_some() || next.into.is_some() {
            return whole(dial);
        }
        let has = |slices: &[Slice], slice: &Slice| {
            let at = slices.partition_point(|s| (s.ring, s.from) < (slice.ring, slice.from));
            let level = slices[at..].iter();
            let mut level = level.take_while(|s| (s.ring, s.from) == (slice.ring, slice.from));
            level.any(|s| s == slice)
        };
        let gone = last.slices.iter().filter(|s| !has(&next.slices, s));
        let new = next.slices.iter().filter(|s| !has(&last.slices, s));
        gone.chain(new).fold(Rect::default(), |area, s| join(area, reach(s, dial)))
    }

    /// What has to be painted into memory that holds the picture of `age` frames ago.
    fn stale(&self, dial: Dial, changed: Rect, age: u32) -> Rect {
        let between = (age as usize).wrapping_sub(1);
        if between > self.behind.len() {
            return whole(dial);
        }
        self.behind.iter().take(between).fold(changed, |area, &r| join(area, r))
    }

    fn shown(&mut self, dial: Dial, picture: Picture, changed: Rect) {
        self.last = Some((dial, picture));
        self.behind.push_front(changed);
        self.behind.truncate(BEHIND);
    }
}

fn join(a: Rect, b: Rect) -> Rect {
    if a.is_empty() {
        return b;
    }
    if b.is_empty() {
        return a;
    }
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let (right, bottom) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
    Rect::new(x, y, right - x, bottom - y)
}

/// Frames that are painted into, with what they have been shown.
struct Video {
    frames: Frames,
    history: History,
}

/// The video the rings are drawn into.
trait Screen: Send + 'static {
    /// Asks for another size, which may take a rest to be there.
    fn resize(&mut self, size: Size);
    /// The size a picture put now is shown at.
    fn size(&self) -> Size;
    fn wait(&mut self, limit: Duration) -> Wait;
    fn draw(&mut self, dial: Dial, picture: Picture) -> bool;
}

impl Screen for Video {
    fn resize(&mut self, size: Size) {
        self.frames.resize(size);
    }

    fn size(&self) -> Size {
        self.frames.size()
    }

    fn wait(&mut self, limit: Duration) -> Wait {
        self.frames.wait(limit)
    }

    fn draw(&mut self, dial: Dial, picture: Picture) -> bool {
        let Some(mut frame) = self.frames.begin() else { return false };
        if frame.size() == Size::new(dial.width, dial.height) {
            let changed = self.history.changed(dial, &picture);
            let stale = self.history.stale(dial, changed, frame.age());
            let (pixels, stride) = frame.rows().whole();
            picture.paint(pixels, stride, dial, stale);
            // nothing named would be taken for everything, which is as right
            frame.show(&[changed]);
            self.history.shown(dial, picture, changed);
            return true;
        }
        // the video has another size for now: the picture is scaled into it
        drop(frame);
        let stride = dial.width as usize * 4;
        let mut pixels = vec![0; stride * dial.height as usize];
        picture.paint(&mut pixels, stride, dial, whole(dial));
        let taken = self.frames.put(&pixels, stride);
        if taken {
            self.history = History::default();
        }
        taken
    }
}

/// How long after a resize the video is looked at closely for its new size.
const SETTLING: Duration = Duration::from_secs(1);

/// The hand on the thread that paints. Dropped, the thread ends.
pub(super) struct Painter(Sender<Order>);

impl Painter {
    /// Puts the first picture into `frames` at once.
    pub fn start(frames: Frames, slices: Vec<Slice>, dial: Dial) -> Self {
        Self::on(Video { frames, history: History::default() }, slices, dial)
    }

    fn on(mut frames: impl Screen, slices: Vec<Slice>, dial: Dial) -> Self {
        let drawn = put(&mut frames, Picture::of(slices.clone()), dial);
        let (send, orders) = mpsc::channel();
        thread::spawn(move || run(frames, &orders, slices, dial, drawn));
        Self(send)
    }

    pub fn show(&self, slices: Vec<Slice>, dial: Dial, change: Change) {
        // the thread is only gone once the picture is
        let _ = self.0.send(Order { slices, dial, change });
    }
}

/// The size the picture is shown at, or None where it was not taken.
fn put(frames: &mut impl Screen, picture: Picture, dial: Dial) -> Option<Size> {
    let shown = frames.size();
    let taken = dial.width > 0 && dial.height > 0 && frames.draw(dial, picture);
    taken.then_some(shown)
}

/// What is on the way to the screen.
struct Motion {
    from: Vec<Slice>,
    zoom: Option<Way>,
    began: Instant,
    lasts: Duration,
}

impl Motion {
    fn time(&self) -> f64 {
        self.began.elapsed().as_secs_f64() / self.lasts.as_secs_f64().max(0.001)
    }

    /// The picture at this moment, on the way to `to`.
    fn picture(&self, to: &[Slice], time: f64) -> Picture {
        if let Some(way) = &self.zoom
            && time < 1.0
        {
            let window = way.window(time);
            return Picture { window, ..Picture::of(way.slices.clone()) };
        }
        if time >= 1.0 {
            return Picture::of(to.to_vec());
        }
        match between(&self.from, to, eased(time) as f32) {
            Some(slices) => Picture::of(slices),
            // pieces that change places would cross each other: the one picture fades into the other
            None => {
                let into = Some((to.to_vec(), eased(time)));
                Picture { into, ..Picture::of(self.from.clone()) }
            }
        }
    }
}

fn run(
    mut frames: impl Screen,
    orders: &Receiver<Order>,
    mut to: Vec<Slice>,
    mut dial: Dial,
    mut drawn: Option<Size>,
) {
    let mut motion: Option<Motion> = None;
    let mut resized: Option<Instant> = None;
    loop {
        let order = match &motion {
            None => {
                let settling = resized.is_some_and(|at| at.elapsed() < SETTLING);
                let rest = Duration::from_millis(if settling { 20 } else { 500 });
                match orders.recv_timeout(rest) {
                    Ok(order) => Some(order),
                    Err(RecvTimeoutError::Disconnected) => return,
                    // a terminal that lost the frame gets it again
                    Err(RecvTimeoutError::Timeout) => {
                        match frames.wait(Duration::ZERO) {
                            Wait::Over => return,
                            // what was drawn went into a video of the old size, scaled
                            Wait::Draw if drawn != Some(frames.size()) => {
                                drawn = put(&mut frames, Picture::of(to.clone()), dial);
                            }
                            _ => {}
                        }
                        continue;
                    }
                }
            }
            Some(_) => match orders.try_recv() {
                Ok(order) => Some(order),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            },
        };
        if let Some(order) = order {
            if order.dial != dial {
                dial = order.dial;
                frames.resize(Size::new(dial.width, dial.height));
                resized = Some(Instant::now());
                to = order.slices;
                motion = Some(Motion {
                    from: to.clone(),
                    zoom: None,
                    began: Instant::now(),
                    lasts: Duration::ZERO,
                });
                continue;
            }
            match (order.change, &mut motion) {
                // news while going through a folder only changes where it ends
                (Change::Over(_), Some(m)) if m.zoom.is_some() && m.time() < 1.0 => {}
                (Change::Over(lasts), m) => {
                    let from = match m {
                        Some(m) if m.zoom.is_none() => {
                            let time = m.time();
                            match between(&m.from, &to, eased(time) as f32) {
                                Some(now) if time < 1.0 => now,
                                _ => to.clone(),
                            }
                        }
                        _ => to.clone(),
                    };
                    *m = Some(Motion { from, zoom: None, began: Instant::now(), lasts });
                }
                (Change::Zoom(way), m) => {
                    let from = to.clone();
                    *m = Some(Motion { from, zoom: Some(way), began: Instant::now(), lasts: ZOOM });
                }
            }
            to = order.slices;
        }
        let Some(m) = &motion else { continue };
        match frames.wait(Duration::from_millis(8)) {
            Wait::Over => return,
            Wait::Draw => {}
            Wait::Hidden | Wait::Late => continue,
        }
        let time = m.time();
        drawn = put(&mut frames, m.picture(&to, time), dial);
        if time >= 1.0 {
            motion = None;
        }
    }
}

/// The slices `part` of the way from one set to the other: each piece slides to its new
/// place, a new one opens and a gone one closes. None where pieces would pass each other.
fn between(from: &[Slice], to: &[Slice], part: f32) -> Option<Vec<Slice>> {
    let old: std::collections::HashMap<u64, usize> =
        from.iter().enumerate().map(|(n, s)| (s.id, n)).collect();
    // which old piece each new one was, in an order that must have stayed
    let mut kept: Vec<Option<usize>> = vec![None; from.len()];
    let mut was = Vec::with_capacity(to.len());
    let mut last = (0, 0);
    for (m, new) in to.iter().enumerate() {
        let n = old.get(&new.id).copied().filter(|&n| from[n].ring == new.ring);
        if let Some(n) = n {
            if (new.ring, n) < last {
                return None;
            }
            last = (new.ring, n);
            kept[n] = Some(m);
        }
        was.push(n);
    }
    let shut = |slice: &Slice, at: f64| Slice {
        from: at,
        to: at,
        push: [0.0; 2],
        raised: 0.0,
        ..slice.clone()
    };
    let mut out = Vec::with_capacity(to.len());
    for (m, new) in to.iter().enumerate() {
        let start = match was[m] {
            Some(n) => from[n].clone(),
            None => {
                // it opens before the next that stays, behind all that close
                let next = (m + 1..to.len()).take_while(|&k| to[k].ring == new.ring);
                let next = next.filter_map(|k| was[k]).next().map(|n| from[n].from);
                let end = || from.iter().rfind(|o| o.ring == new.ring).map(|o| o.to);
                shut(new, next.or_else(end).unwrap_or(new.from))
            }
        };
        out.push(start.towards(new, part));
    }
    for (n, gone) in from.iter().enumerate().filter(|(n, _)| kept[*n].is_none()) {
        // it closes behind the one that stays before it
        let before = (0..n).rev().take_while(|&k| from[k].ring == gone.ring);
        let before = before.filter_map(|k| kept[k]).next().map(|m| to[m].to);
        let start = || to.iter().find(|s| s.ring == gone.ring).map(|s| s.from);
        let at = before.or_else(start).unwrap_or(gone.from);
        out.push(gone.towards(&shut(gone, at), part));
    }
    out.sort_by(|a, b| a.ring.cmp(&b.ring).then(a.from.total_cmp(&b.from)));
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slice(id: u64, from: f64, to: f64) -> Slice {
        Slice { id, ring: 0, from, to, colour: [200, 100, 0], push: [0.0; 2], raised: 0.0 }
    }

    /// A video that takes a new size only after a rest, and notes what it was put at.
    struct Slow {
        size: Size,
        asked: Option<(Size, Instant)>,
        /// The size shown at and the picture's own, in bytes a row, of each put.
        puts: Sender<(Size, usize)>,
    }

    impl Screen for Slow {
        fn resize(&mut self, size: Size) {
            self.asked = Some((size, Instant::now()));
        }

        fn size(&self) -> Size {
            self.size
        }

        fn wait(&mut self, limit: Duration) -> Wait {
            thread::sleep(limit);
            if let Some((size, at)) = self.asked
                && at.elapsed() >= Duration::from_millis(100)
            {
                (self.size, self.asked) = (size, None);
            }
            Wait::Draw
        }

        fn draw(&mut self, dial: Dial, _picture: Picture) -> bool {
            self.puts.send((self.size, dial.width as usize * 4)).is_ok()
        }
    }

    #[test]
    fn after_a_resize_the_rings_are_drawn_again_once_the_video_has_the_size() {
        let (puts, taken) = mpsc::channel();
        let (old, new) = (Dial::fit(200, 200), Dial::fit(300, 300));
        let screen = Slow { size: Size::new(200, 200), asked: None, puts };
        let painter = Painter::on(screen, Vec::new(), old);
        painter.show(Vec::new(), new, Change::Over(LIGHT));
        let sharp = (Size::new(300, 300), 300 * 4);
        let wait = Duration::from_secs(5);
        while taken.recv_timeout(wait).expect("a picture of the new size") != sharp {}
    }

    #[test]
    fn pieces_slide_open_and_close_but_never_pass_each_other() {
        let old = [slice(1, 0.0, 0.5), slice(2, 0.5, 1.0)];
        let new = [slice(1, 0.0, 0.7), slice(3, 0.7, 1.0)];
        let half = between(&old, &new, 0.5).unwrap();
        let at = |id| half.iter().find(|s| s.id == id).map(|s| (s.from, s.to)).unwrap();
        assert_eq!(at(1), (0.0, 0.6));
        assert_eq!(at(2), (0.6, 0.85), "closes behind the one before it");
        assert_eq!(at(3), (0.85, 1.0), "opens behind what closes");
        let swapped = [slice(2, 0.0, 0.5), slice(1, 0.5, 1.0)];
        assert_eq!(between(&old, &swapped, 0.5), None);
    }

    #[test]
    fn painting_only_what_changed_leaves_the_picture_painting_all_of_it_would() {
        let dial = Dial::fit(420, 380);
        let stride = 420 * 4;
        // two buffers in turn, so each holds the picture of two frames ago
        let mut buffers = vec![vec![0; stride * 380]; 2];
        let mut history = History::default();
        let pieces: Vec<Slice> = (0..3)
            .flat_map(|ring| {
                (0..9).map(move |n| Slice {
                    ring,
                    ..slice(u64::from(ring * 10 + n), f64::from(n) / 9.0, f64::from(n + 1) / 9.0)
                })
            })
            .collect();
        for (frame, lit) in [0, 4, 13, 13, 26, 8, 2].into_iter().enumerate() {
            let mut slices = pieces.clone();
            (slices[lit].push, slices[lit].raised) = ([13.0; 2], 1.0);
            let picture = Picture::of(slices.clone());
            let changed = history.changed(dial, &picture);
            let age = if frame < 2 { 0 } else { 2 };
            let into = &mut buffers[frame % 2];
            picture.paint(into, stride, dial, history.stale(dial, changed, age));
            history.shown(dial, picture, changed);
            let mut all = vec![0; stride * 380];
            Picture::of(slices).paint(&mut all, stride, dial, whole(dial));
            assert!(*into == all, "frame {frame}");
            if frame == 2 {
                assert!(changed.w < 420 || changed.h < 380, "{changed:?}");
            }
        }
    }
}
