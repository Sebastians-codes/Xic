//! What is shown while one works, painted on a thread of its own: only the newest is worth it, so
//! the hand is never waited for, nor does it wait.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use qxtui::Size;
use qxtui::terminal::pictures::{Frames, Wait};

use crate::base::{Base, Care};
use crate::draw::{Ink, Sheet};
use crate::history::Doc;
use crate::layers::Layer;
use crate::letters::Letters;
use crate::marks::Mark;
use crate::mask::{Held, Mask};
use crate::pixels::{Pixels, Rgb, over};
use crate::scene::{Kept, Scene, inner, padding};
use crate::shape::Shape;
use crate::tune::{Knob, Tune};
use crate::view::{Area, At, View, sides};

/// How many steps of light are told apart where it is told how much there is of each.
pub const STEPS: usize = 48;

/// How much of each light there is in a picture, for red, green and blue: 0 to 1.
pub type Lights = [[f32; STEPS]; 3];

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
    /// The picture is cut: it stands on nothing.
    pub is_cutting: bool,
    /// Where the chosen mark can be taken, in the picture.
    pub places: Vec<At>,
    /// The line before which the next letter goes, in the picture.
    pub caret: Option<Area>,
    pub accent: Rgb,
    /// Nothing moves: it is worth taking longer.
    pub is_still: bool,
    /// How the picture lies is in the hand.
    pub is_turning: bool,
    /// The layer whose mask one works on: what that hides is marked.
    pub masks: Option<usize>,
    /// Around what the brush would touch: a place, and how wide.
    pub brush: Option<(At, f32)>,
    /// What the wand is painted over right now, and whether that is taken away.
    pub trail: Option<(Vec<At>, bool)>,
    /// What a click with it would take, or take away.
    pub ahead: Option<(Held<Mask>, bool)>,
    /// It is to be told how much there is of each light.
    pub counts: bool,
}

/// The colour of what is taken away.
const TAKES: Rgb = [236, 44, 64];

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

type Tell = Box<dyn Fn(Lights) + Send>;

impl Painter {
    /// `tell` hears of the lights that are in the picture, each time they are others.
    pub fn start(frames: Frames, base: Arc<Base>, fonts: Option<Arc<Letters>>, tell: Tell) -> Self {
        let shared = Arc::new(Shared::default());
        let board = Arc::clone(&shared);
        std::thread::spawn(move || paint(frames, &base, fonts.as_deref(), &board, &tell));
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

fn paint(mut frames: Frames, base: &Base, fonts: Option<&Letters>, shared: &Shared, tell: &Tell) {
    let mut ground = Ground::default();
    let mut size = frames.size();
    let mut told = None;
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
            continue;
        }
        if shown.counts {
            let lights = ground.lights();
            if told != Some(lights) {
                told = Some(lights);
                tell(lights);
            }
        }
    }
}

fn words(of: &[u32]) -> Vec<u8> {
    of.iter().flat_map(|word| word.to_le_bytes()).collect()
}

/// The picture as it lies, how sharp it is, and how near it was looked at if that is all it is for.
type Made = (Shape, i16, Option<u32>);

/// The picture itself as it is laid below all else, and what that depends on.
type Lit = (Tune, Area, Vec<Mark>);

/// How many pixels there are of each light.
type Many = [[u32; STEPS]; 3];

/// What was painted before, kept as long as it is the same.
#[derive(Default)]
pub struct Ground {
    made: Option<(Made, Base)>,
    /// The picture alone, and a little more of it than there is room for.
    bare: Vec<u32>,
    bare_by: Option<(View, Size, bool, Made)>,
    /// With what is hidden in it, in its light.
    of: Vec<u32>,
    of_by: Option<Lit>,
    /// The lowest layers as they lie over each other, up to the first one that is worked on.
    below: Vec<u32>,
    below_by: usize,
    /// All of them, as they were the last time.
    layers: Vec<Layer>,
    spots: Vec<Mark>,
    kept: Kept,
    sheet: Pixels,
    /// How much of each light there is.
    many: Option<Box<Many>>,
}

const WHITE: Rgb = [255; 3];

/// How many of the lowest layers lie as they did before. What lies in a group that is laid down as one
/// does so only with all of that.
fn like(doc: &Doc, before: &[Layer]) -> usize {
    let like = doc.layers.iter().zip(before).take_while(|(a, b)| a == b).count();
    let Some(group) = doc.layers.get(like).map(|layer| match layer.is_group() {
        true => Some(like),
        false => doc.group_of(like),
    }) else {
        return like;
    };
    let is_same = |nth: usize| before.iter().any(|layer| *layer == doc.layers[nth]);
    match group {
        Some(nth) if !doc.layers[nth].is_bond() || !is_same(nth) => doc.parts(nth).start,
        _ => like,
    }
}

impl Ground {
    pub fn painted(&mut self, base: &Base, fonts: Option<&Letters>, shown: &Shown) -> &[u32] {
        let (doc, view) = (&*shown.doc, shown.view);
        let sharp = doc.tune.of(Knob::Sharpness);
        let scale = shown.is_turning.then_some(view.scale);
        let made: Made = (doc.shape, sharp, scale.map(f32::to_bits));
        let is_own = doc.shape.is_plain() && sharp == 0;
        if !is_own && self.made.as_ref().is_none_or(|(by, _)| *by != made) {
            self.made = Some((made, base.made_over(doc.shape, sharp, scale)));
        }
        let base = match &self.made {
            Some((_, made)) if !is_own => made,
            _ => base,
        };
        let scene = Scene { base, doc, fonts };
        let (w, h) = (shown.room.w.max(1) as usize, shown.room.h.max(1) as usize);
        self.sheet.of.resize(w * h, 0);
        (self.sheet.w, self.sheet.h) = (w, h);
        // what is made of pixels beside others has those that are just out of sight
        let more = padding(&scene, view.scale);
        {
            let (w, h) = (w + 2 * more, h + 2 * more);
            let wider = View { at: view.at.map(|at| at - more as f32 / view.scale), ..view };
            let room = Size::new(w as i32, h as i32);
            // one that was painted at rest is as good while something is drawn on it
            let is_there = self.bare_by.is_some_and(|(seen, size, still, by)| {
                (seen, size, by) == (wider, room, made) && still >= shown.is_still
            });
            if !is_there {
                self.bare.resize(w * h, 0);
                let care = if shown.is_still { Care::Still } else { Care::Quick };
                base.lay(&mut Sheet { w, h, of: &mut self.bare }, wider, care);
                self.bare_by = Some((wider, room, shown.is_still, made));
            }
            let care = match self.bare_by.is_some_and(|(_, _, still, _)| still) {
                true => Care::Still,
                false => Care::Quick,
            };
            let by = (doc.tune, scene.kept(), doc.hidden().cloned().collect());
            let spots: Vec<Mark> = doc.spots().cloned().collect();
            let is_same = is_there && self.of_by.as_ref() == Some(&by);
            if !is_same {
                self.of.clone_from(&self.bare);
                scene.finish_ground(&mut Sheet { w, h, of: &mut self.of }, wider);
                self.of_by = Some(by);
            }
            let like = like(doc, &self.layers);
            if !is_same || self.spots != spots || self.below_by > like {
                self.below_by = 0;
            }
            let mut all = match self.below_by {
                0 => vec![0; w * h],
                _ => self.below.clone(),
            };
            let many = doc.layers.len();
            for nth in (self.below_by..many).filter(|nth| doc.is_laid(*nth, |_| true)) {
                if nth >= like && like > self.below_by {
                    self.below.clone_from(&all);
                    self.below_by = like;
                }
                let sheet = &mut Sheet { w, h, of: &mut all };
                scene.lay_layer(nth, sheet, (wider, care), Some(&self.of), &mut self.kept);
            }
            self.kept.tidy(doc);
            (self.layers, self.spots) = (doc.layers.clone(), spots);
            inner(&all, w, more, &mut self.sheet);
        }
        let mut sheet = Sheet { w, h, of: &mut self.sheet.of };
        let area = scene.kept().map(|at| view.shown(at));
        if shown.counts {
            self.many = Some(Box::new(counted(&sheet, area)));
        }
        // nothing that lies beside the picture comes of it
        let [a, b] = base.area().map(|at| view.shown(at));
        sheet.fade_around([a.map(f32::floor), b.map(f32::ceil)], 0.0);
        if let Some(mask) = shown.masks.and_then(|nth| doc.layers.get(nth)?.mask.as_ref()) {
            veiled(&mut sheet, mask, view, area);
        }
        if doc.stand.is_some() && !shown.is_cutting {
            scene.lay_stand(&mut sheet, view);
        } else if doc.cut.is_some() {
            sheet.fade_around(area, shown.around);
        }
        if let Some((mask, takes)) = &shown.ahead {
            let color = if *takes { TAKES } else { shown.accent };
            tinted(&mut sheet, mask, view, color);
        }
        if let Some(pick) = &doc.pick {
            edged(&mut sheet, pick, view);
        }
        if shown.frame > 0.0 {
            frame(&mut sheet, area, shown.accent, shown.frame);
        }
        if let [a, b, c, d, rest @ ..] = &*shown.places {
            // what has corners is seen to be held by them
            let fine = Ink { color: shown.accent, cover: 0.7, shadow: 1.5 };
            let way = [*a, *b, *c, *d, *a].map(|at| view.shown(at));
            sheet.line(&way, 1.0, fine);
            if let [turn] = rest {
                let top = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
                sheet.line(&[top, *turn].map(|at| view.shown(at)), 1.0, fine);
            }
        }
        for place in &shown.places {
            grip(&mut sheet, view.shown(*place), shown.accent);
        }
        if let Some(caret) = shown.caret {
            let ink = Ink { color: shown.accent, cover: 1.0, shadow: 3.0 };
            sheet.line(&caret.map(|at| view.shown(at)), 2.0, ink);
        }
        if let Some((way, takes)) = &shown.trail {
            let way: Vec<At> = way.iter().map(|at| view.shown(*at)).collect();
            let color = if *takes { TAKES } else { shown.accent };
            sheet.line(&way, 7.0, Ink { color, cover: 0.6, shadow: 2.5 });
        }
        if let Some((at, wide)) = shown.brush {
            let (at, round) = (view.shown(at), (wide / 2.0 * view.scale).max(1.5));
            let area = [at.map(|v| v - round), at.map(|v| v + round)];
            sheet.oval(area, 1.0, false, Ink { color: WHITE, cover: 0.9, shadow: 2.5 });
        }
        &self.sheet.of
    }

    /// How much there is of each light in the piece that is kept, as it was painted last.
    fn lights(&self) -> Lights {
        let many = self.many.as_deref().copied().unwrap_or([[0; STEPS]; 3]);
        // a little of each goes to those beside it: what is counted in steps has gaps
        let soft = many.map(|many| -> [f32; STEPS] {
            std::array::from_fn(|nth| {
                let at = |nth: usize| many.get(nth).copied().unwrap_or(0) as f32;
                (at(nth.wrapping_sub(1)) + 2.0 * at(nth) + at(nth + 1)) / 4.0
            })
        });
        // a page of white has nearly all of its light in one step: that is not the measure
        let mut all: Vec<f32> = soft.iter().flatten().copied().collect();
        all.sort_by(f32::total_cmp);
        let most = all[all.len() - 1 - all.len() / 24].max(1.0);
        soft.map(|soft| soft.map(|much| (much / most).min(1.0).powf(0.6)))
    }
}

fn counted(sheet: &Sheet<'_>, [a, b]: Area) -> Many {
    let range = |side: usize, end: usize| {
        let at = |v: f32| v.clamp(0.0, end as f32) as usize;
        at(a[side])..at(b[side])
    };
    let mut many = [[0u32; STEPS]; 3];
    for y in range(1, sheet.h).step_by(2) {
        for pixel in sheet.of[y * sheet.w..][range(0, sheet.w)].iter().step_by(2) {
            let [alpha, rgb @ ..] = pixel.to_be_bytes();
            if alpha > 127 {
                for (many, part) in many.iter_mut().zip(rgb) {
                    many[usize::from(part) * STEPS / 256] += 1;
                }
            }
        }
    }
    many
}

/// What a mask hides, in red.
fn veiled(sheet: &mut Sheet<'_>, mask: &Mask, view: View, [a, b]: Area) {
    let w = sheet.w;
    let cover = mask.cover([w, sheet.h], view, &mut None);
    for (nth, (pixel, cover)) in sheet.of.iter_mut().zip(cover).enumerate() {
        let at = [nth % w, nth / w].map(|v| v as f32 + 0.5);
        if cover < 255 && (0..2).all(|side| at[side] > a[side] && at[side] < b[side]) {
            over(pixel, TAKES, f32::from(255 - cover) / 255.0 * 0.5);
        }
    }
}

/// What could be chosen, in a colour that lets all of it be seen, and strong along its edge.
fn tinted(sheet: &mut Sheet<'_>, mask: &Mask, view: View, color: Rgb) {
    let (w, h) = (sheet.w, sheet.h);
    let cover = mask.cover([w, h], view, &mut None);
    let is_in = |x: usize, y: usize| cover[y * w + x] > 127;
    for y in 0..h {
        for x in (0..w).filter(|x| is_in(*x, y)) {
            let is_edge = x > 0 && !is_in(x - 1, y)
                || x + 1 < w && !is_in(x + 1, y)
                || y > 0 && !is_in(x, y - 1)
                || y + 1 < h && !is_in(x, y + 1);
            over(&mut sheet.of[y * w + x], color, if is_edge { 0.9 } else { 0.3 });
        }
    }
}

/// A line around what is chosen, in black and in white, so that it is seen on anything.
fn edged(sheet: &mut Sheet<'_>, pick: &Held<Mask>, view: View) {
    let (w, h) = (sheet.w, sheet.h);
    let cover = pick.cover([w, h], view, &mut None);
    let is_in = |x: usize, y: usize| cover[y * w + x] > 127;
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let is_edge = is_in(x, y)
                && !(is_in(x - 1, y) && is_in(x + 1, y) && is_in(x, y - 1) && is_in(x, y + 1));
            if is_edge {
                let ink = if (x + y) / 5 % 2 == 0 { WHITE } else { [0; 3] };
                over(&mut sheet.of[y * w + x], ink, 1.0);
                over(&mut sheet.of[y * w + x + 1], ink, 0.45);
            }
        }
    }
}

/// A fine line around what is kept, strong at its corners and in the middle of its sides, where it
/// is taken, and finer ones a third and two thirds of the way.
fn frame(sheet: &mut Sheet<'_>, area: Area, accent: Rgb, seen: f32) {
    let [a, b] = area;
    let faint = Ink { color: WHITE, cover: 0.22 * seen, shadow: 1.5 };
    for third in [1.0, 2.0] {
        let [x, y] = [0, 1].map(|side| a[side] + sides(area)[side] * third / 3.0);
        sheet.line(&[[x, a[1]], [x, b[1]]], 1.0, faint);
        sheet.line(&[[a[0], y], [b[0], y]], 1.0, faint);
    }
    let fine = Ink { color: accent, cover: 0.55 * seen, shadow: 2.0 };
    sheet.frame(area, (1.0, 0.0), false, fine);
    let strong = Ink { color: accent, cover: seen, shadow: 3.0 };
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
pub mod tests {
    use super::*;
    use crate::pixels::{Pixels, word};
    use crate::stand::{Ground as On, Stand};

    pub fn shown(cut: Option<Area>) -> Shown {
        Shown {
            doc: Arc::new(Doc { cut, ..Doc::default() }),
            view: View::PLAIN,
            room: Size::new(200, 100),
            around: 0.25,
            frame: 0.0,
            is_cutting: false,
            places: Vec::new(),
            caret: None,
            accent: [0, 200, 200],
            is_still: true,
            is_turning: false,
            masks: None,
            brush: None,
            trail: None,
            ahead: None,
            counts: false,
        }
    }

    fn grey() -> Base {
        Base::new(Pixels { w: 200, h: 100, of: vec![word([90; 3], 255); 200 * 100] })
    }

    #[test]
    fn what_is_cut_away_is_faint_and_the_rest_as_it_is() {
        let (base, grey) = (grey(), word([90; 3], 255));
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

    #[test]
    fn what_changed_is_painted_anew_and_only_that() {
        let base = grey();
        let mut ground = Ground::default();
        let light = |ground: &mut Ground, doc: Doc, more: fn(&mut Shown)| {
            let mut shown = Shown { doc: Arc::new(doc), ..shown(None) };
            more(&mut shown);
            ground.painted(&base, None, &shown)[50 * 200 + 100] & 0xff
        };
        let tune = Tune::default().with(Knob::Exposure, 60);
        let bright = light(&mut ground, Doc { tune, ..Doc::default() }, |_| {});
        assert!(bright > 120);
        assert_eq!(light(&mut ground, Doc::default(), |_| {}), 90);
        let shape = Shape { lean: 100, ..Shape::default() };
        let leaned = Doc { shape, ..Doc::default() };
        assert_eq!(light(&mut ground, leaned.clone(), |shown| shown.is_turning = true), 90);
        assert!(ground.made.as_ref().is_some_and(|(by, _)| by.2.is_some()));
        assert_eq!(light(&mut ground, leaned, |_| {}), 90);
        assert!(ground.made.as_ref().is_some_and(|(by, _)| by.2.is_none()));
        // a ground is there but while one cuts
        let stand = Doc { stand: Some(Stand::on(On::Paper)), ..Doc::default() };
        assert_ne!(light(&mut ground, stand.clone(), |_| {}), 0);
        let outside = Shown {
            doc: Arc::new(stand),
            view: View { scale: 1.0, at: [-6.0, 0.0] },
            ..shown(None)
        };
        assert_eq!(ground.painted(&base, None, &outside)[50 * 200 + 2] >> 24, 255);
        let cutting = Shown { is_cutting: true, ..outside };
        assert_eq!(ground.painted(&base, None, &cutting)[50 * 200 + 2] >> 24, 0);
    }

    #[test]
    fn lights_are_counted_where_the_picture_is() {
        let base = grey();
        let mut ground = Ground::default();
        ground.painted(&base, None, &Shown { counts: true, ..shown(None) });
        let [red, ..] = ground.lights();
        let at = 90 * STEPS / 256;
        assert!(red[at] == 1.0 && red[at + 4] == 0.0 && red[0] == 0.0);
    }
}
