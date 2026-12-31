//! A paper's pages, one under the other as they are printed.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use qxtui::core::canvas::Canvas;
use qxtui::core::{Cancel, Picture};
use qxtui::render::TextStyle;
use qxtui::terminal::pictures::{Format, Still};
use qxtui::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use qxtui::{Color, Point, Rect, Size};

use super::pdf::{Paper, Spot, Words};
use super::scroll::Rows;

/// Columns for a point of the page at which its letters are about as large as the terminal's.
const COMFORT: f32 = 0.144;
/// What `+` and `-` go through, in percent of that.
const STEPS: [i32; 12] = [25, 33, 50, 67, 80, 100, 125, 150, 200, 250, 300, 400];
/// No page is drawn with more pixels than this, nor longer.
const PIXELS: f32 = 24e6;
const LONGEST: f32 = 8000.0;
/// Neighbours of what shows are drawn too, as long as all together have no more pixels.
const KEPT: i64 = 60_000_000;
/// How many pages are drawn at the same time.
const JOBS: usize = 3;
/// Blank rows between two pages.
const GAP: i32 = 1;

/// What a page says that would else look like an empty one.
const UNDRAWN: &str = "This page can't be drawn";
/// How far the pointer moves, in points, while it is only pressed.
const SHAKY: f32 = 4.0;

const PAPER: Color = Color::rgb(255, 255, 255);
const PENCIL: Color = Color::rgb(118, 118, 118);
const FOUND: Pen = Pen::Marker([255, 232, 120]);
const CURRENT: Pen = Pen::Marker([255, 170, 60]);

/// What a place on a page is gone over with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pen {
    /// A tone over what is there.
    Marker([u8; 3]),
    /// Another ground and another ink, whatever the paper's are.
    Fill { ground: [u8; 3], ink: [u8; 3] },
}

impl Pen {
    /// What selected text looks like everywhere else, for letters that are pixels.
    fn picked(accent: Color) -> Self {
        let accent = if accent.is_default() { Color::rgb(168, 205, 255) } else { accent.to_rgb() };
        let ink = if accent.luma() < 128 { [255; 3] } else { [8; 3] };
        Self::Fill { ground: [accent.r(), accent.g(), accent.b()], ink }
    }
}

/// How large the pages are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zoom {
    /// As wide as the room, but no larger than is good to read; one lying on its side whole.
    Fit,
    /// So that all of a page is seen.
    Whole,
    /// Percent of the size that is good to read.
    By(i32),
}

impl fmt::Display for Zoom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fit => f.write_str("page width"),
            Self::Whole => f.write_str("whole page"),
            Self::By(percent) => write!(f, "{percent} %"),
        }
    }
}

/// How a page is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Print {
    /// The pixels of all its cells.
    pub size: Size,
    /// How many rows of them the page itself takes; what is left of the last cells is paper.
    pub long: i32,
}

/// Where a page goes among the rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    top: i32,
    cells: Size,
    pub print: Print,
}

/// A cell in pixels, or what stands for one of a terminal that doesn't tell.
fn known(cell: Size) -> Size {
    if cell.w > 0 && cell.h > 0 { cell } else { Size::new(8, 16) }
}

/// Places for all `pages` in a room of so many cells.
pub fn lay_out(pages: &[[f32; 2]], zoom: Zoom, room: Size, cell: Size) -> Vec<Place> {
    let cell = known(cell);
    let (wide, high) = ((room.w.max(1) * cell.w) as f32, (room.h.max(1) * cell.h) as f32);
    let comfort = COMFORT * cell.w as f32;
    let mut top = 0;
    let place = |&[w, h]: &[f32; 2]| {
        let scale = match zoom {
            Zoom::Fit if w > h => comfort.min(wide / w).min(high / h),
            Zoom::Fit => comfort.min(wide / w),
            Zoom::Whole => (wide / w).min(high / h),
            Zoom::By(percent) => comfort * percent as f32 / 100.0,
        };
        let scale = scale.min((PIXELS / (w * h)).sqrt()).min(LONGEST / w.max(h));
        // whole columns: the letters must not be drawn for one width and shown in another
        let columns = (w * scale / cell.w as f32 + 0.01).floor().max(1.0) as i32;
        let pixels = columns * cell.w;
        let long = (h * pixels as f32 / w).round().clamp(1.0, LONGEST) as i32;
        let cells = Size::new(columns, (long + cell.h - 1) / cell.h);
        let print = Print { size: Size::new(pixels, cells.h * cell.h), long };
        let place = Place { top, cells, print };
        top += cells.h + GAP;
        place
    };
    pages.iter().map(place).collect()
}

/// The room there is for pages in an area: the bar has the last column.
pub fn room(area: Rect) -> Size {
    Size::new((area.w - 3).max(1), area.h.max(1))
}

/// A page as it was drawn.
struct Sheet {
    print: Print,
    clean: Arc<[u8]>,
    /// Whether the paper was written anew since: it stands in until the page is drawn again.
    old: bool,
    /// What is marked in the picture asked for last, and the number of the one that shows.
    marks: Vec<(Spot, Pen)>,
    number: u64,
    picture: Picture,
}

struct Job {
    page: usize,
    print: Print,
    cancel: Cancel,
}

pub struct Pages {
    paper: Arc<Paper>,
    zoom: Zoom,
    rows: Rows,
    /// The first column shown of pages wider than the room.
    left: i32,
    /// Empty until there is a room.
    places: Vec<Place>,
    /// The page to begin with then, and how far down it.
    begins: (usize, f64),
    /// What they were laid out for: the room and a cell's size.
    fits: (Size, Size),
    area: Rect,
    /// The small picture there may be of the first page, until it is drawn.
    small: Option<Picture>,
    sheets: BTreeMap<usize, Sheet>,
    /// Counts the pictures of pages.
    pictures: u64,
    jobs: Vec<Job>,
    failed: BTreeSet<usize>,
    words: Option<Arc<Words>>,
    found: Vec<Range<usize>>,
    at: usize,
    /// Where selecting began and where it is: a page, and a place on it in points.
    grip: Option<[(usize, f32, f32); 2]>,
    /// Where the word is that was asked for before the words were there.
    word: Option<Point>,
    selecting: bool,
    selection: Option<Range<usize>>,
}

impl Drop for Pages {
    fn drop(&mut self) {
        self.jobs.iter().for_each(|job| job.cancel.cancel());
    }
}

impl Pages {
    pub fn new(paper: Arc<Paper>, zoom: Zoom) -> Self {
        Self {
            paper,
            zoom,
            rows: Rows::default(),
            left: 0,
            places: Vec::new(),
            begins: (0, 0.0),
            fits: Default::default(),
            area: Rect::default(),
            small: None,
            sheets: BTreeMap::new(),
            pictures: 0,
            jobs: Vec::new(),
            failed: BTreeSet::new(),
            words: None,
            found: Vec::new(),
            at: 0,
            grip: None,
            word: None,
            selecting: false,
            selection: None,
        }
    }

    /// Begins at `page`, this share of it down.
    pub fn begin_at(mut self, page: usize, share: f64) -> Self {
        self.begins = (page, share);
        self
    }

    pub fn rows(&self) -> &Rows {
        &self.rows
    }

    pub fn words(&self) -> Option<&Arc<Words>> {
        self.words.as_ref()
    }

    /// Takes in its words; what was selected without them is now seen.
    pub fn set_words(&mut self, words: Words) {
        self.words = Some(Arc::new(words));
        match self.word.take() {
            Some(at) => self.select_word(at),
            None => self.select(),
        }
    }

    pub fn zoom(&self) -> Zoom {
        self.zoom
    }

    /// Takes in the paper as it was written anew. One stays where one was reading, and the pages
    /// as they were stand in for the new ones until those are drawn.
    pub fn renew(&mut self, paper: Arc<Paper>) {
        self.paper = paper;
        self.leave_off();
        self.sheets.values_mut().for_each(|sheet| sheet.old = true);
        (self.words, self.found) = (None, Vec::new());
        (self.grip, self.selecting, self.selection) = (None, false, None);
        if !self.places.is_empty() {
            self.lay_out();
        }
    }

    /// Has no more pages drawn.
    pub fn leave_off(&mut self) {
        self.jobs.drain(..).for_each(|job| job.cancel.cancel());
    }

    /// Takes in the small picture there is of the first page.
    pub fn set_small(&mut self, picture: Picture) {
        if !self.sheets.contains_key(&0) {
            self.small = Some(picture);
        }
    }

    /// Whether there is something of every page that shows.
    pub fn are_there(&self) -> bool {
        let is_there = |page| {
            self.sheets.contains_key(&page)
                || self.failed.contains(&page)
                || (page == 0 && self.small.is_some())
        };
        !self.places.is_empty() && self.shown().all(is_there)
    }

    // ---- where everything is ---------------------------------------------------------------

    /// Lays the pages out for `area`. What is read stays where it is.
    pub fn fit(&mut self, area: Rect, cell: Size) {
        self.area = area;
        let fits = (room(area), cell);
        if self.places.is_empty() || self.fits != fits {
            self.fits = fits;
            self.lay_out();
        }
    }

    fn lay_out(&mut self) {
        let (room, cell) = self.fits;
        let middle = self.area.h / 2;
        let begins = self.places.is_empty().then_some(self.begins);
        let was = (begins.is_none() && self.rows.first() > 0).then(|| {
            let (first, page) = (self.rows.first(), self.page());
            // what is looked at from its upper edge still is, and so is a whole page
            if self.zoom == Zoom::Whole || self.places[page].top == first {
                return (page, None);
            }
            let (page, place) = self.page_at(first + middle);
            let share = f64::from(first + middle - place.top) / f64::from(place.cells.h);
            (page, Some(share))
        });
        self.places = lay_out(&self.paper.pages, self.zoom, room, cell);
        let last = self.places.last().expect("a paper has pages");
        self.rows.fit(room.h, last.top + last.cells.h);
        if let Some((page, share)) = begins {
            let place = self.places[page.min(self.places.len() - 1)];
            // whole pages are gone through one by one
            let share = if self.zoom == Zoom::Whole { 0.0 } else { share };
            self.rows.go(place.top + (share * f64::from(place.cells.h)).round() as i32);
        } else if let Some((page, share)) = was {
            let place = self.places[page.min(self.places.len() - 1)];
            let into = |share: f64| (share * f64::from(place.cells.h)).round() as i32 - middle;
            self.rows.go(place.top + share.map_or(0, into));
        }
        self.slide(0);
        self.failed.clear();
    }

    /// The page a row belongs to; the blank one after a page is still its.
    fn page_at(&self, row: i32) -> (usize, Place) {
        let page = self.places.partition_point(|place| place.top <= row).max(1) - 1;
        (page, self.places[page])
    }

    /// The page one reads.
    pub fn page(&self) -> usize {
        if self.places.is_empty() {
            return self.begins.0;
        }
        let (first, high) = (self.rows.first(), self.area.h.max(1));
        let (page, place) = self.page_at(first);
        match self.rows.percent() {
            // the last ones may never get to the upper edge
            Some(100) => self.page_at(first + high - 1).0,
            _ if place.top == first => page,
            _ => self.page_at(first + high / 3).0,
        }
    }

    /// What is at the upper edge of the room: a page, and how much of it is above that.
    pub fn stands(&self) -> (usize, f64) {
        if self.places.is_empty() {
            return self.begins;
        }
        let (page, place) = self.page_at(self.rows.first());
        (page, f64::from(self.rows.first() - place.top) / f64::from(place.cells.h))
    }

    /// To the beginning of the next page, or of this one and then the one before.
    pub fn step(&mut self, forward: bool) {
        if !self.places.is_empty() {
            let (page, place) = self.page_at(self.rows.first());
            let back = page.saturating_sub(usize::from(place.top == self.rows.first()));
            self.go_to_page(if forward { page + 1 } else { back });
        }
    }

    /// The pages of which something shows.
    fn shown(&self) -> Range<usize> {
        let (first, last) = (self.rows.first(), self.rows.first() + self.area.h - 1);
        self.page_at(first).0..self.page_at(last.max(first)).0 + 1
    }

    /// The cells of the widget a page takes.
    fn rect(&self, page: usize) -> Rect {
        let Place { top, cells, .. } = self.places[page];
        let (room, _) = self.fits;
        let spare = room.w - cells.w;
        let x = self.area.x + 1 + if spare >= 0 { spare / 2 } else { -self.left };
        // a few pages that leave room stand in the middle of it
        let last = self.places[self.places.len() - 1];
        let above = (self.area.h - last.top - last.cells.h).max(0) / 2;
        Rect::new(x, self.area.y + above + top - self.rows.first(), cells.w, cells.h)
    }

    /// How many cells a picture of the page covers, none before it has a place.
    pub fn covers(&self, page: usize) -> Size {
        self.places.get(page).map_or(Size::new(0, 0), |place| place.cells)
    }

    /// The same for the first one before that, as it will be in `area`.
    pub fn will_cover(&self, area: Rect, cell: Size) -> Size {
        let places = lay_out(&self.paper.pages, self.zoom, room(area), cell);
        places.first().map_or(Size::new(0, 0), |place| place.cells)
    }

    fn slide(&mut self, by: i32) -> bool {
        let widest = self.places.iter().map(|place| place.cells.w).max().unwrap_or(0);
        let to = (self.left + by).clamp(0, (widest - self.fits.0.w).max(0));
        std::mem::replace(&mut self.left, to) != to
    }

    pub fn go_to_page(&mut self, page: usize) {
        match self.places.get(page.min(self.places.len().max(1) - 1)) {
            Some(place) => _ = self.rows.go(place.top),
            None => self.begins = (page, 0.0),
        }
    }

    pub fn set_zoom(&mut self, zoom: Zoom) {
        self.zoom = zoom;
        self.lay_out();
    }

    /// Percent of the size that is good to read which the current page has.
    fn percent(&self) -> i32 {
        let page = self.page();
        let ([w, _], cell) = (self.paper.pages[page], known(self.fits.1).w);
        let wide = self.places.get(page).map_or(0, |place| place.print.size.w);
        (wide as f32 * 100.0 / (w * COMFORT * cell as f32)).round() as i32
    }

    /// One step larger or smaller than it is now.
    pub fn zoom_by(&mut self, larger: bool) {
        let now = self.percent();
        // a step that is hardly to be seen is none
        let next = match larger {
            true => STEPS.iter().find(|&&step| step > now + now / 20),
            false => STEPS.iter().rfind(|&&step| step < now - now / 20),
        };
        if let Some(&next) = next {
            self.set_zoom(Zoom::By(next));
        }
    }

    pub fn toggle_whole(&mut self) {
        self.set_zoom(if self.zoom == Zoom::Whole { Zoom::Fit } else { Zoom::Whole });
    }

    // ---- drawing the pages -----------------------------------------------------------------

    /// The next page to be drawn and how, unless enough are under way: those that show, and
    /// then their neighbours.
    pub fn wants(&mut self) -> Option<(usize, Print)> {
        if self.places.is_empty() {
            return None;
        }
        let shown = self.shown();
        let (first, end) = (shown.start, shown.end);
        let near = [Some(end), first.checked_sub(1), Some(end + 1)];
        let near = near.into_iter().flatten().filter(|&page| page < self.places.len());
        let pixels = |page: usize| {
            let size = self.places[page].print.size;
            i64::from(size.w) * i64::from(size.h)
        };
        let mut left = KEPT - shown.clone().map(pixels).sum::<i64>();
        let near = near.take_while(|&page| {
            left -= pixels(page);
            left >= 0
        });
        let wanted: Vec<usize> = shown.chain(near).collect();
        let places = &self.places;
        self.jobs.retain(|job| {
            let keep = wanted.contains(&job.page) && places[job.page].print == job.print;
            if !keep {
                job.cancel.cancel();
            }
            keep
        });
        self.sheets.retain(|page, _| wanted.contains(page));
        if self.jobs.len() >= JOBS {
            return None;
        }
        let is_missing = |&page: &usize| {
            let drawn = self.sheets.get(&page).filter(|sheet| !sheet.old);
            drawn.is_none_or(|sheet| sheet.print != places[page].print)
                && !self.jobs.iter().any(|job| job.page == page)
                && !self.failed.contains(&page)
        };
        let page = wanted.into_iter().find(is_missing)?;
        Some((page, places[page].print))
    }

    /// The job that draws a page [`Pages::wants`] named.
    pub fn begun(&mut self, page: usize, print: Print, cancel: Cancel) {
        self.jobs.push(Job { page, print, cancel });
    }

    /// Takes in a page's pixels and their picture, or that there are none.
    pub fn drawn(&mut self, page: usize, print: Print, drawn: Option<(Arc<[u8]>, Picture)>) {
        self.jobs.retain(|job| (job.page, job.print) != (page, print));
        let Some((clean, picture)) = drawn else {
            self.failed.insert(page);
            return;
        };
        self.pictures += 1;
        let number = self.pictures;
        let sheet = Sheet { print, clean, old: false, marks: Vec::new(), number, picture };
        self.sheets.insert(page, sheet);
        if page == 0 {
            self.small = None;
        }
    }

    /// Marks what is found and selected in the pages that show. The marks are part of the
    /// pictures: so they lie under the letters, in every terminal. Says which pages need
    /// another, each with its number for [`Pages::marked`]. `accent` is the theme's.
    pub fn mark(&mut self, accent: Color) -> Vec<(usize, u64, Still)> {
        let mut new = Vec::new();
        let Some(words) = self.words.as_deref() else { return new };
        for page in self.shown() {
            let mut marks = Vec::new();
            let on_page = words.page(page);
            let from = self.found.partition_point(|found| found.end <= on_page.start);
            for (number, found) in self.found.iter().enumerate().skip(from) {
                if found.start >= on_page.end {
                    break;
                }
                let pen = if number == self.at { CURRENT } else { FOUND };
                marks.extend(words.spots(found, page).into_iter().map(|spot| (spot, pen)));
            }
            if let Some(selection) = &self.selection {
                let spots = words.spots(selection, page);
                marks.extend(spots.into_iter().map(|spot| (spot, Pen::picked(accent))));
            }
            let Some(sheet) = self.sheets.get_mut(&page) else { continue };
            if sheet.marks == marks {
                continue;
            }
            let mut pixels = Arc::clone(&sheet.clean);
            if !marks.is_empty() {
                let bytes = Arc::make_mut(&mut pixels);
                let size = sheet.print.size;
                let scale = size.w as f32 / self.paper.pages[page][0];
                for (spot, pen) in &marks {
                    tint(bytes, size, spot, scale, *pen);
                }
            }
            sheet.marks = marks;
            self.pictures += 1;
            let still = Still::pixels(sheet.print.size, Format::Rgba, pixels);
            new.push((page, self.pictures, still));
        }
        new
    }

    /// Takes in the picture of a page with its marks, unless a later one shows.
    pub fn marked(&mut self, page: usize, number: u64, picture: Picture) {
        if let Some(sheet) = self.sheets.get_mut(&page).filter(|sheet| sheet.number < number) {
            (sheet.number, sheet.picture) = (number, picture);
        }
    }

    #[cfg(test)]
    pub fn has_small(&self) -> bool {
        self.small.is_some()
    }

    /// Whether there is a picture of this page, of whatever size.
    #[cfg(test)]
    pub fn has(&self, page: usize) -> bool {
        self.sheets.contains_key(&page)
    }

    /// Whether there is one drawn for the size it is shown in.
    #[cfg(test)]
    pub fn is_sharp(&self, page: usize) -> bool {
        let sheet = self.sheets.get(&page).filter(|sheet| !sheet.old);
        sheet.is_some_and(|sheet| sheet.print == self.places[page].print)
    }

    pub fn paint(&mut self, canvas: &mut Canvas<'_>, bg: Color) {
        if self.places.is_empty() {
            return;
        }
        let area = self.area;
        let pages = Rect { w: area.w - 1, ..area };
        canvas.scrolls(pages, self.rows.first());
        for page in self.shown() {
            let rect = self.rect(page);
            let picture = self.sheets.get(&page).map(|sheet| &sheet.picture);
            match picture.or(self.small.as_ref().filter(|_| page == 0)) {
                Some(picture) => canvas.picture(rect, picture.id(), pages, PAPER),
                None => {
                    let seen = rect.intersect(pages);
                    canvas.fill_rect(seen, PAPER);
                    if self.failed.contains(&page) {
                        let style = TextStyle { fg: PENCIL, bg: PAPER, bold: false };
                        let mut canvas = canvas.clipped(seen);
                        canvas.text_within(seen.x, seen.y + seen.h / 2, seen.w, UNDRAWN, style);
                    }
                }
            }
        }
        canvas.fill_rect(Rect { x: area.right() - 1, w: 1, ..area }, bg);
        self.rows.draw(canvas, area.right() - 1, area.y);
    }

    // ---- keys and pointer ------------------------------------------------------------------

    /// Whether the key was one of its own. Without `arrows` those alone are not.
    pub fn key(&mut self, key: &KeyEvent, arrows: bool) -> bool {
        if key.ctrl || key.alt || self.places.is_empty() {
            return false;
        }
        let whole = self.zoom == Zoom::Whole;
        match key.key {
            Key::Left if arrows || key.shift => return self.slide(-8) || key.shift,
            Key::Right if arrows || key.shift => return self.slide(8) || key.shift,
            Key::PageDown | Key::PageUp if whole => self.step(key.key == Key::PageDown),
            Key::Escape if self.selection.is_some() => self.selection = None,
            Key::Char => match key.ch {
                '+' | '=' => self.zoom_by(true),
                '-' => self.zoom_by(false),
                'w' => self.toggle_whole(),
                _ => return self.rows.key(key, arrows),
            },
            _ => return self.rows.key(key, arrows),
        }
        true
    }

    /// As [`Code::mouse`](super::code::Code::mouse).
    pub fn mouse(&mut self, event: &MouseEvent, origin: Point, cell: Size) -> bool {
        if self.places.is_empty() {
            return false;
        }
        let bar = origin.x + self.area.right() - 1;
        let top = origin.y + self.area.y;
        if !self.selecting && self.rows.mouse(event, bar, top, cell.h) {
            return true;
        }
        match event.kind {
            MouseKind::WheelLeft => _ = self.slide(-4),
            MouseKind::WheelRight => _ = self.slide(4),
            MouseKind::Press if event.button == 0 => {
                self.word = None;
                let on = self.on_page(event, origin, cell);
                let from = self.grip.filter(|_| event.shift);
                self.grip = Some([from.map_or(on, |[from, _]| from), on]);
                self.selecting = true;
                self.selection = None;
                if event.shift {
                    self.select();
                }
            }
            MouseKind::Motion if self.selecting => {
                self.rows.follow(event.y - top);
                let on = self.on_page(event, origin, cell);
                if let Some([_, to]) = &mut self.grip
                    && *to != on
                {
                    *to = on;
                    self.select();
                }
            }
            MouseKind::Release if self.selecting => {
                self.selecting = false;
                // a click otherwise: one of two, maybe
                return self.selection.is_some();
            }
            _ => return false,
        }
        true
    }

    /// The page under the pointer, or the nearest, and where on it that is, in points.
    fn on_page(&self, event: &MouseEvent, origin: Point, cell: Size) -> (usize, f32, f32) {
        let finely = event.px >= 0 && cell.w > 0 && cell.h > 0;
        let (x, y) = match finely {
            true => (event.px as f32 / cell.w as f32, event.py as f32 / cell.h as f32),
            false => (event.x as f32 + 0.5, event.y as f32 + 0.5),
        };
        self.points_at(x - origin.x as f32, y - origin.y as f32)
    }

    fn points_at(&self, x: f32, y: f32) -> (usize, f32, f32) {
        let shown = self.shown();
        let under = shown.clone().find(|&page| y < self.rect(page).bottom() as f32);
        let page = under.unwrap_or(shown.end - 1);
        let (rect, [wide, high]) = (self.rect(page), self.points(page));
        (page, (x - rect.x as f32) * wide, (y - rect.y as f32) * high)
    }

    /// How many points of the page a cell is wide and high.
    fn points(&self, page: usize) -> [f32; 2] {
        let cell = known(self.fits.1);
        let column = self.paper.pages[page][0] / self.places[page].cells.w as f32;
        [column, column * cell.h as f32 / cell.w as f32]
    }

    /// Selects from the word where that began to the one where it is.
    fn select(&mut self) {
        let Some((words, [from, to])) = self.words.as_deref().zip(self.grip) else { return };
        let word = |(page, x, y)| words.near(page, x, y);
        let Some((first, last)) = word(from).zip(word(to)) else { return };
        // a hand that isn't quite still selects nothing
        let is_far = from.0 != to.0 || (from.1 - to.1).abs() + (from.2 - to.2).abs() > SHAKY;
        self.selection =
            (is_far || first != last).then(|| first.start.min(last.start)..first.end.max(last.end));
    }

    /// Whether the words of the paper are needed for what was begun with the pointer.
    pub fn needs_words(&self) -> bool {
        let is_far = || self.grip.is_some_and(|[from, to]| from != to);
        self.words.is_none() && (self.word.is_some() || is_far())
    }

    /// Selects the word at a point of the widget, as a double click does.
    pub fn select_word(&mut self, at: Point) {
        self.selecting = false;
        // the second click selected something itself, with shift or by moving
        if self.selection.is_some() {
            return;
        }
        let Some(words) = self.words.as_deref() else {
            self.word = Some(at);
            return;
        };
        let (page, x, y) = self.points_at(at.x as f32 + 0.5, at.y as f32 + 0.5);
        self.selection = words.near(page, x, y);
    }

    /// Selects everything there is on the page one reads.
    pub fn select_all(&mut self) -> bool {
        let page = self.page();
        self.selection = self.words.as_deref().map(|words| words.page(page));
        self.selection.is_some()
    }

    pub fn selected_text(&self) -> Option<String> {
        Some(self.words.as_deref()?.copied(self.selection.as_ref()?))
    }

    // ---- finding ---------------------------------------------------------------------------

    /// Takes in the places that were found, and goes to the first from here on.
    pub fn set_found(&mut self, found: Vec<Range<usize>>) {
        let from = match self.found.get(self.at) {
            Some(found) => found.start,
            None => self.words.as_deref().map_or(0, |words| words.page(self.page()).start),
        };
        self.found = found;
        let next = self.found.partition_point(|found| found.start < from);
        self.at = if next < self.found.len() { next } else { 0 };
        self.show_found();
    }

    /// Which found place one is at, counted from 1, and of how many.
    pub fn found(&self) -> (usize, usize) {
        (if self.found.is_empty() { 0 } else { self.at + 1 }, self.found.len())
    }

    /// Goes to the found place `by` further on, round the end.
    pub fn next_found(&mut self, by: isize) {
        if !self.found.is_empty() {
            self.at = (self.at as isize + by).rem_euclid(self.found.len() as isize) as usize;
            self.show_found();
        }
    }

    fn show_found(&mut self) {
        let Some((words, found)) = self.words.as_deref().zip(self.found.get(self.at)) else {
            return;
        };
        let page = words.page_of(found.start);
        let Some(&place) = self.places.get(page) else { return };
        if let Some(spot) = words.spots(found, page).first() {
            let [wide, high] = self.points(page);
            self.rows.reveal(place.top + (spot.top / high) as i32);
            let column = (spot.left / wide) as i32;
            if place.cells.w > self.fits.0.w
                && !(self.left..self.left + self.fits.0.w).contains(&column)
            {
                self.slide(column - self.left - self.fits.0.w / 3);
            }
        }
    }
}

/// Goes over a place on a page of four bytes a pixel. `scale` is how many pixels a point has.
fn tint(pixels: &mut [u8], size: Size, spot: &Spot, scale: f32, pen: Pen) {
    let pixel = |at: f32, most: i32| (at * scale).round().clamp(0.0, most as f32) as usize;
    let (left, right) = (pixel(spot.left - 0.8, size.w), pixel(spot.right + 0.8, size.w));
    let (top, bottom) = (pixel(spot.top, size.h), pixel(spot.bottom, size.h));
    let row = size.w as usize * 4;
    if left >= right || top >= bottom {
        return;
    }
    // on dark ground a pen would not be seen
    let corner = &pixels[top * row + left * 4..][..3];
    let is_dark = corner.iter().map(|&byte| u32::from(byte)).sum::<u32>() < 3 * 110;
    for y in top..bottom {
        for pixel in pixels[y * row + left * 4..y * row + right * 4].as_chunks_mut::<4>().0 {
            for (at, byte) in pixel[..3].iter_mut().enumerate() {
                let is = u16::from(*byte);
                *byte = match pen {
                    Pen::Marker(tone) if is_dark => (is * 5 + u16::from(tone[at]) * 3) / 8,
                    Pen::Marker(tone) => is * u16::from(tone[at]) / 255,
                    Pen::Fill { ground, ink } => {
                        let paper = if is_dark { 255 - is } else { is };
                        let (ground, ink) = (u16::from(ground[at]), u16::from(ink[at]));
                        (ground * paper + ink * (255 - paper)) / 255
                    }
                } as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests;
