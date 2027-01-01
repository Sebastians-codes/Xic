//! What is shown while one draws, painted on a thread of its own: only the newest is worth it, so
//! the hand is never waited for, nor does it wait.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use qxtui::Size;
use qxtui::terminal::pictures::{Frames, Wait};

use crate::draw::{Ink, Sheet};
use crate::history::Doc;
use crate::letters::Letters;
use crate::pixels::Rgb;
use crate::scene::{Base, kept, lay_marks};
use crate::view::{Area, At, View, sides};

/// All that is to be seen.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub doc: Arc<Doc>,
    pub view: View,
    /// The pixels of the room it is shown in.
    pub room: Size,
    /// How much is seen of what is cut away, 0 to 1.
    pub around: f32,
    /// How much of the frame around what is kept, 0 to 1.
    pub frame: f32,
    /// Where the chosen mark can be taken, in the picture.
    pub places: Vec<At>,
    /// The line before which the next letter goes, in the picture.
    pub caret: Option<Area>,
    pub accent: Rgb,
    /// Nothing moves: it is worth taking longer.
    pub is_still: bool,
}

#[derive(Default)]
struct Board {
    next: Option<Shown>,
    is_over: bool,
}

#[derive(Default)]
struct Shared(Mutex<Board>, Condvar);

impl Shared {
    fn board(&self) -> MutexGuard<'_, Board> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Its thread ends with it.
pub struct Painter(Arc<Shared>);

impl Painter {
    pub fn start(frames: Frames, base: Arc<Base>, fonts: Option<Arc<Letters>>) -> Self {
        let shared = Arc::new(Shared::default());
        let board = Arc::clone(&shared);
        std::thread::spawn(move || paint(frames, &base, fonts.as_deref(), &board));
        Self(shared)
    }

    /// Takes the place of what was to be shown and is not yet.
    pub fn show(&self, shown: Shown) {
        self.0.board().next = Some(shown);
        self.0.1.notify_one();
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        self.0.board().is_over = true;
        self.0.1.notify_one();
    }
}

fn paint(mut frames: Frames, base: &Base, fonts: Option<&Letters>, shared: &Shared) {
    let mut ground = Ground::default();
    let mut size = frames.size();
    loop {
        let mut board = shared.board();
        while board.next.is_none() && !board.is_over {
            let waited = shared.1.wait_timeout(board, Duration::from_millis(500));
            board = waited.unwrap_or_else(PoisonError::into_inner).0;
            if board.next.is_none() && !board.is_over {
                drop(board);
                // a terminal that lost the last one is given it again
                frames.wait(Duration::ZERO);
                board = shared.board();
            }
        }
        if board.is_over {
            return;
        }
        drop(board);
        match frames.wait(Duration::from_millis(100)) {
            Wait::Draw => {}
            Wait::Over => return,
            Wait::Hidden | Wait::Late => continue,
        }
        // what came while it waited is newer
        let Some(shown) = shared.board().next.take() else { continue };
        if shown.room != size {
            size = shown.room;
            frames.resize(size);
        }
        let of = ground.painted(base, fonts, &shown);
        let (bytes, stride) = (words(of), size.w as usize * 4);
        if !frames.put(&bytes, stride) {
            // no memory was free: once more, if nothing newer came
            let mut board = shared.board();
            board.next.get_or_insert(shown);
        }
    }
}

fn words(of: &[u32]) -> Vec<u8> {
    of.iter().flat_map(|word| word.to_le_bytes()).collect()
}

/// The picture below all that is drawn, kept as long as the view stays.
#[derive(Default)]
pub struct Ground {
    of: Vec<u32>,
    by: Option<(View, Size, bool)>,
    sheet: Vec<u32>,
}

const WHITE: Rgb = [255; 3];

impl Ground {
    pub fn painted(&mut self, base: &Base, fonts: Option<&Letters>, shown: &Shown) -> &[u32] {
        let (w, h) = (shown.room.w.max(1) as usize, shown.room.h.max(1) as usize);
        let by = (shown.view, shown.room, shown.is_still);
        // one that was painted at rest is as good while something is drawn on it
        let is_there = self
            .by
            .is_some_and(|(view, room, still)| (view, room) == (by.0, by.1) && still >= by.2);
        if !is_there {
            self.of.resize(w * h, 0);
            base.lay(&mut Sheet { w, h, of: &mut self.of }, shown.view, shown.is_still);
            self.by = Some(by);
        }
        self.sheet.clone_from(&self.of);
        let mut sheet = Sheet { w, h, of: &mut self.sheet };
        lay_marks(&mut sheet, (base, &shown.doc.marks), fonts, shown.view);
        let area = kept(base, shown.doc.cut).map(|at| shown.view.shown(at));
        if shown.doc.cut.is_some() {
            sheet.fade_around(area, shown.around);
        }
        if shown.frame > 0.0 {
            frame(&mut sheet, area, shown.accent, shown.frame);
        }
        for place in &shown.places {
            grip(&mut sheet, shown.view.shown(*place), shown.accent);
        }
        if let Some(caret) = shown.caret {
            let ink = Ink { color: shown.accent, cover: 1.0, shadow: 3.0 };
            sheet.line(&caret.map(|at| shown.view.shown(at)), 2.0, ink);
        }
        &self.sheet
    }
}

/// A fine line around what is kept, strong at its corners and in the middle of its sides, where it
/// is taken.
fn frame(sheet: &mut Sheet<'_>, area: Area, accent: Rgb, seen: f32) {
    let fine = Ink { color: accent, cover: 0.55 * seen, shadow: 2.0 };
    sheet.frame(area, (1.0, 0.0), false, fine);
    let strong = Ink { color: accent, cover: seen, shadow: 3.0 };
    let [a, b] = area;
    let reach = sides(area).map(|side| (side * 0.3).min(22.0));
    for (x, by) in [(a[0], reach[0]), (b[0], -reach[0])] {
        for (y, down) in [(a[1], reach[1]), (b[1], -reach[1])] {
            sheet.line(&[[x + by, y], [x, y], [x, y + down]], 3.0, strong);
        }
    }
    let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    if sides(area)[0] > 90.0 {
        for y in [a[1], b[1]] {
            sheet.line(&[[middle[0] - 11.0, y], [middle[0] + 11.0, y]], 3.0, strong);
        }
    }
    if sides(area)[1] > 90.0 {
        for x in [a[0], b[0]] {
            sheet.line(&[[x, middle[1] - 11.0], [x, middle[1] + 11.0]], 3.0, strong);
        }
    }
}

fn grip(sheet: &mut Sheet<'_>, at: At, accent: Rgb) {
    let spot = |radius: f32| [at.map(|v| v - radius), at.map(|v| v + radius)];
    let far = move |from: At| (from[0] - at[0]).hypot(from[1] - at[1]);
    let ink = Ink { color: accent, cover: 1.0, shadow: 3.0 };
    sheet.shape(spot(6.0), ink, |from| far(from) - 5.5);
    sheet.shape(spot(4.0), Ink::plain(WHITE), |from| far(from) - 3.2);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::{Pixels, word};

    fn shown(cut: Option<Area>) -> Shown {
        Shown {
            doc: Arc::new(Doc { cut, marks: Vec::new() }),
            view: View::PLAIN,
            room: Size::new(200, 100),
            around: 0.25,
            frame: 0.0,
            places: Vec::new(),
            caret: None,
            accent: [0, 200, 200],
            is_still: true,
        }
    }

    #[test]
    fn what_is_cut_away_is_faint_and_the_rest_as_it_is() {
        let grey = word([90; 3], 255);
        let base = Base::new(Pixels { w: 200, h: 100, of: vec![grey; 200 * 100] });
        let mut ground = Ground::default();
        let all = ground.painted(&base, None, &shown(None)).to_vec();
        assert!(all.iter().all(|pixel| *pixel == grey));
        let cut = shown(Some([[50.0, 20.0], [150.0, 80.0]]));
        let of = ground.painted(&base, None, &cut);
        assert_eq!((of[50 * 200 + 100], of[50 * 200 + 20] >> 24), (grey, 63));
        let framed = Shown { frame: 1.0, places: vec![[100.0, 50.0]], ..cut };
        let of = ground.painted(&base, None, &framed);
        assert_eq!(of[20 * 200 + 50], word([0, 200, 200], 255), "its corner is strong");
        assert_eq!(of[50 * 200 + 100], word(WHITE, 255));
        // and wherever it lies, also over where there is no picture
        for step in 0..40 {
            let by = step as f32 * 0.37;
            let view = View { scale: 0.4 + by / 10.0, at: [-30.0 - by, -20.0 + by] };
            let of = ground.painted(&base, None, &Shown { view, ..framed.clone() });
            assert_eq!(of.len(), 200 * 100);
        }
    }
}
