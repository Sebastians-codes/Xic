//! The chapters of a paper or a book, listed beside it.

use qxtui::core::canvas::Canvas;
use qxtui::render::{TextStyle, width};
use qxtui::terminal::{MouseEvent, MouseKind};
use qxtui::{Point, Rect};

use super::bar;
use super::scroll::Rows;
use super::tones::Surface;

/// From this width on the list shows by itself: what is read keeps its room beside it.
const SPARE: i32 = 116;
const NARROWEST: i32 = 18;
const WIDEST: i32 = 36;
/// Blank columns before a title, and by how many a chapter's own ones are further in.
const MARGIN: i32 = 2;
const STEP: i32 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chapter {
    pub title: String,
    /// How many chapters it is within.
    pub depth: usize,
    /// Where it begins: a page, or a part of a text.
    pub target: usize,
}

pub struct Contents {
    chapters: Vec<Chapter>,
    rows: Rows,
    area: Rect,
    /// Whether it is to be seen, once somebody said so.
    pub wanted: Option<bool>,
    /// The chapter that was marked last: only another one is brought into view.
    marked: Option<usize>,
    /// The one under the pointer.
    under: Option<usize>,
    /// The columns its titles would take.
    wide: i32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Hit {
    /// To this target.
    Go(usize),
    Used,
    Nothing,
}

impl Contents {
    /// A list of one chapter helps nobody.
    pub fn new(chapters: Vec<Chapter>) -> Option<Self> {
        if chapters.len() < 2 {
            return None;
        }
        let wide = chapters.iter().map(|chapter| indent(chapter) + width::of_text(&chapter.title));
        let wide = wide.max().unwrap_or(0).saturating_add(3);
        let (rows, area) = (Rows::default(), Rect::default());
        Some(Self { chapters, rows, area, wanted: None, marked: None, under: None, wide })
    }

    /// The columns it takes of `whole`; none while it isn't to be seen.
    pub fn columns(&self, whole: i32) -> i32 {
        let shows = self.wanted.unwrap_or(whole >= SPARE) && whole >= 2 * NARROWEST;
        let most = WIDEST.min(whole / 3).max(NARROWEST);
        if shows { self.wide.clamp(NARROWEST, most) } else { 0 }
    }

    /// The chapter one is in at `at`: the first that begins there, or else the last before it.
    fn current(&self, at: usize) -> Option<usize> {
        let here = self.chapters.iter().position(|chapter| chapter.target == at);
        let before = || {
            let before = self.chapters.iter().enumerate().filter(|(_, c)| c.target < at);
            before.max_by_key(|&(number, chapter)| (chapter.target, number)).map(|(at, _)| at)
        };
        here.or_else(before)
    }

    /// Where the next chapter after `at` begins, or the one before it.
    pub fn step(&self, at: usize, forward: bool) -> Option<usize> {
        let targets = self.chapters.iter().map(|chapter| chapter.target);
        if forward {
            targets.filter(|&target| target > at).min()
        } else {
            targets.filter(|&target| target < at).max()
        }
    }

    /// Paints it into `area`; what is read is at `at`.
    pub fn paint(&mut self, canvas: &mut Canvas<'_>, area: Rect, at: usize, surface: &Surface) {
        self.area = Rect { w: area.w - 2, ..area };
        self.rows.fit(area.h, self.chapters.len() as i32);
        let current = self.current(at);
        if current != self.marked {
            self.marked = current;
            if let Some(current) = current {
                self.rows.reveal(current as i32);
            }
        }
        let Surface { tones, ground, masks } = *surface;
        let plain = TextStyle { fg: tones.text, bg: ground, bold: false };
        let dim = TextStyle { fg: tones.dim, ..plain };
        // written row by row: a line drawn without a ground takes the panel's
        for y in area.y..area.bottom() {
            canvas.text(area.right() - 2, y, "│", TextStyle { fg: tones.track, ..plain });
        }
        canvas.scrolls(Rect { w: area.w - 3, ..area }, self.rows.first());
        let shown = self.chapters.iter().enumerate().skip(self.rows.first() as usize);
        for (y, (number, chapter)) in (area.y..area.bottom()).zip(shown) {
            let is_current = Some(number) == current;
            let mut style = match chapter.depth {
                _ if is_current => TextStyle { fg: tones.accent, bold: true, ..plain },
                0 => plain,
                _ => dim,
            };
            // the one that is read lies on a bar's body, the one pointed at on a lighter one
            let fill = match () {
                () if is_current => Some(tones.body),
                () if Some(number) == self.under => Some(tones.body.mix(tones.text, 0.08)),
                () => None,
            };
            if let Some(fill) = fill {
                bar::pill(canvas, Rect::new(area.x, y, area.w - 3, 1), fill, ground, masks);
                style.bg = fill;
            }
            // a deep one still has room for its words
            let x = area.x + indent(chapter).min(area.w / 2);
            canvas.text_fit(x, y, area.right() - 4 - x, &chapter.title, style);
        }
        self.rows.draw(canvas, area.right() - 3, area.y);
    }

    /// A mouse event of the screen; `origin` is the widget's place there and `cell` a cell's
    /// height in pixels.
    pub fn mouse(&mut self, event: &MouseEvent, origin: Point, cell: i32) -> Hit {
        let at = Point::new(event.x - origin.x, event.y - origin.y);
        let is_in = self.area.contains(at.x, at.y);
        if !is_in && !self.rows.is_held() {
            return if self.pointer_left() { Hit::Used } else { Hit::Nothing };
        }
        let bar = origin.x + self.area.right() - 1;
        let used = self.rows.mouse(event, bar, origin.y + self.area.y, cell);
        let row = (self.rows.first() + at.y - self.area.y) as usize;
        self.under = (is_in && !self.rows.is_held() && row < self.chapters.len()).then_some(row);
        match self.under {
            Some(row) if !used && event.kind == MouseKind::Press && event.button == 0 => {
                Hit::Go(self.chapters[row].target)
            }
            _ => Hit::Used,
        }
    }

    /// Whether that looks different.
    pub fn pointer_left(&mut self) -> bool {
        self.under.take().is_some()
    }
}

fn indent(chapter: &Chapter) -> i32 {
    MARGIN + STEP * chapter.depth.min(20) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contents(targets: &[usize]) -> Contents {
        let chapter = |&target| Chapter { title: format!("at {target}"), depth: 0, target };
        Contents::new(targets.iter().map(chapter).collect()).unwrap()
    }

    #[test]
    fn one_is_in_the_chapter_that_began_last() {
        let list = contents(&[0, 3, 3, 8, 5]);
        let current = [0, 2, 3, 4, 6, 7, 20].map(|at| list.current(at).unwrap());
        assert_eq!(current, [0, 0, 1, 2, 4, 4, 3]);
        assert_eq!(contents(&[2, 4]).current(1), None);
        assert_eq!((list.step(3, true), list.step(3, false)), (Some(5), Some(0)));
        assert_eq!((list.step(8, true), list.step(0, false)), (None, None));
    }

    #[test]
    fn it_shows_by_itself_only_where_there_is_room_to_spare() {
        let mut list = contents(&[0, 1]);
        assert_eq!((list.columns(SPARE - 1), list.columns(SPARE)), (0, NARROWEST));
        list.wanted = Some(true);
        assert_eq!((list.columns(60), list.columns(30)), (NARROWEST, 0));
        list.wanted = Some(false);
        assert_eq!(list.columns(200), 0);
        assert!(Contents::new(Vec::new()).is_none());
    }
}
