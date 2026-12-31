//! Selecting with a box: drawn from a place where no entry stands, over all it is to select.

use std::ops::Range;
use std::time::Duration;

use qxtui::core::Ui;
use qxtui::core::canvas::Canvas;
use qxtui::render::Shape;
use qxtui::terminal::{Key, KeyEvent, MouseEvent};
use qxtui::{Point, Rect, Size};

use super::Files;
use super::paint::{row_colors, solid};
use super::views::{self, Flow, Mode};

/// The parts of a cell that a place is told to, the same as a shape's.
const FINE: i32 = 16;

/// From one step of the scrolling at an edge to the next.
pub const STEP: Duration = Duration::from_millis(50);
/// The cells it goes in a second with the pointer on the edge, and how many more for each
/// cell beyond it.
const EDGE: f32 = 8.0;
const BEYOND: f32 = 12.0;

/// How strong the accent is over what the box covers, and in its line.
const FILL: u8 = 36;
const LINE: u8 = 210;
/// The same in cells, which have no line.
const TINT: f32 = 0.16;

/// A press that may draw a box, and the box once it does.
pub struct Band {
    /// The cell of the window the press was on.
    from: (i32, i32),
    /// The pointer has left that: there is a box.
    out: bool,
    /// A click here selects nothing, but the box adds to what is selected: that waits until it
    /// is clear which it is.
    held_back: bool,
    /// The half, the view and its width: in others the corner would be somewhere else.
    on: (bool, Mode, i32),
    /// The corner that stays with the entries, counted from the first cell of all there is.
    corner: [i32; 2],
    /// Where the pointer is in the pane.
    pointer: [i32; 2],
    /// The pointer has left the line it began on. Drawn along an edge from there the view is to
    /// stay.
    away: bool,
    /// The cells to scroll that don't make up a line yet.
    owed: f32,
}

/// A view as it is laid out now.
struct Laid {
    mode: Mode,
    flow: Flow,
    offset: i32,
    /// The cells its entries scroll through.
    field: Rect,
    height: i32,
}

impl Laid {
    /// Where the first cell of all there is lies.
    fn origin(&self) -> [i32; 2] {
        let Point { x, y } = self.flow.origin(self.offset);
        [x * FINE, y * FINE]
    }

    /// Whether it scrolls along the columns (0) or the rows (1).
    fn along(&self) -> usize {
        usize::from(self.flow.shape.sideways.is_none())
    }
}

/// Where the pointer is in the `pane`: to the pixel where the terminal says it, else the middle
/// of its cell.
fn place(event: &MouseEvent, pane: Rect, cell: Size) -> [i32; 2] {
    let fine = |at: i32, pixel: i32, size: i32| match pixel >= 0 && size > 0 {
        true => (pixel - at * size).clamp(0, size - 1) * FINE / size,
        false => FINE / 2,
    };
    let x = (event.x - pane.x) * FINE + fine(event.x, event.px, cell.w);
    let y = (event.y - pane.y) * FINE + fine(event.y, event.py, cell.h);
    [x, y]
}

impl Band {
    /// The corner under the pointer. Beyond the edges there is nothing to see, and nothing is
    /// selected there.
    fn end(&self, laid: &Laid) -> [i32; 2] {
        let (field, origin) = (laid.field, laid.origin());
        let within =
            |at: i32, from: i32, cells: i32| at.min((from + cells) * FINE - 1).max(from * FINE);
        let x = within(self.pointer[0], field.x, field.w);
        let y = within(self.pointer[1], field.y, field.h);
        [x - origin[0], y - origin[1]]
    }

    /// The cells it lies on, counted like its corner, and how far inside them.
    fn area(&self, laid: &Laid) -> (Rect, [u8; 4]) {
        let end = self.end(laid);
        let low = [0, 1].map(|n| self.corner[n].min(end[n]));
        let high = [0, 1].map(|n| self.corner[n].max(end[n]));
        let cell = |at: i32| at.div_euclid(FINE);
        let size = [0, 1].map(|n| cell(high[n]) - cell(low[n]) + 1);
        let before = |at: i32| at.rem_euclid(FINE) as u8;
        let after = |at: i32| (FINE - 1 - at.rem_euclid(FINE)) as u8;
        let inset = [before(low[0]), before(low[1]), after(high[0]), after(high[1])];
        (Rect::new(cell(low[0]), cell(low[1]), size[0], size[1]), inset)
    }

    /// Of the entries it touches, the one nearest to where it began and that nearest to the
    /// pointer.
    fn ends(&self, laid: &Laid, touched: &[Range<usize>]) -> Option<(usize, usize)> {
        let end = self.end(laid);
        let onward = [0, 1].map(|n| end[n] >= self.corner[n]);
        let along = laid.along();
        let (first, last) = (touched.first()?, touched.last()?);
        let (from, to) = if onward[along] { (first, last) } else { (last, first) };
        Some(match onward[1 - along] {
            true => (from.start, to.end - 1),
            false => (from.end - 1, to.start),
        })
    }

    /// The cells a second that the view is to scroll, for the pointer at one of its edges.
    fn pull(&self, laid: &Laid) -> f32 {
        let (field, along) = (laid.field, laid.along());
        let (first, cells) = [(field.x, field.w), (field.y, field.h)][along];
        let last = first + cells - 1;
        let at = self.pointer[along].div_euclid(FINE);
        match () {
            () if cells < 2 || !self.away => 0.0,
            () if at <= first => -(EDGE + BEYOND * (first - at) as f32),
            () if at >= last => EDGE + BEYOND * (at - last) as f32,
            () => 0.0,
        }
    }
}

impl Files {
    /// The view of the half in use, in a pane this size.
    fn laid(&self, size: Size) -> Laid {
        let tab = self.tab();
        let mode = tab.mode_in(size.w);
        let flow = views::flow(&tab.listing, mode, self.spacing_of(tab), size.w);
        let field = views::field(mode, &flow, size);
        Laid { mode, flow, offset: tab.listing.offset, field, height: size.h }
    }

    /// Whether a press may draw a box: where no entry is, or on the air beside one's name or
    /// picture. An entry that is selected can be dragged by all of its room.
    fn may_box(&self, event: &MouseEvent, laid: &Laid, at: Option<usize>, pane: Rect) -> bool {
        let place = (event.x - pane.x, event.y - pane.y);
        event.button == 0
            && at.is_none_or(|at| {
                let picked = self.listing().is_selected(at);
                !picked && !event.shift && !views::holds(self, laid.mode, &laid.flow, at, place)
            })
    }

    /// A press on the entry `at` or beside them all, before it does what it does: it may draw
    /// a box. Answers whether it does nothing until that is clear, and `None` where it can't.
    pub fn expect_band(
        &mut self,
        ui: &Ui<Self>,
        event: &MouseEvent,
        at: Option<usize>,
    ) -> Option<bool> {
        let pane = ui.rect(self.pane());
        let laid = self.laid(Size::new(pane.w, pane.h));
        if !self.may_box(event, &laid, at, pane) {
            return None;
        }
        let adds = event.ctrl || event.shift;
        self.listing_mut().expect_box(adds);
        let pointer = place(event, pane, ui.cell_pixels());
        let origin = laid.origin();
        let held_back = adds && at.is_none();
        self.band = Some(Band {
            from: (event.x, event.y),
            out: false,
            held_back,
            on: (self.looked_at(), laid.mode, pane.w),
            corner: [pointer[0] - origin[0], pointer[1] - origin[1]],
            pointer,
            away: false,
            owed: 0.0,
        });
        Some(held_back)
    }

    /// Whether a box is drawn.
    pub fn boxes(&self) -> bool {
        self.band.as_ref().is_some_and(|band| band.out)
    }

    /// The pointer moved with the button held. Answers whether there is a box.
    pub fn band_moved(&mut self, ui: &mut Ui<Self>, event: &MouseEvent) -> bool {
        let (pane, cell) = (ui.rect(self.pane()), ui.cell_pixels());
        let Some(band) = &mut self.band else { return false };
        if !band.out && (event.x, event.y) == band.from {
            return false;
        }
        band.out = true;
        band.pointer = place(event, pane, cell);
        let along = usize::from(!matches!(band.on.1, Mode::Compact(_) | Mode::Gallery(_)));
        band.away |= [event.x != band.from.0, event.y != band.from.1][along];
        self.band_anew(ui);
        self.boxes()
    }

    /// Selects what the box touches now that the pointer, the view or the folder has moved.
    pub fn band_anew(&mut self, ui: &mut Ui<Self>) {
        let pane = ui.rect(self.pane());
        let Some(band) = self.band.as_ref().filter(|band| band.out) else { return };
        let laid = self.laid(Size::new(pane.w, pane.h));
        if band.on != (self.looked_at(), laid.mode, pane.w) || !self.listing().is_boxed() {
            return self.drop_band();
        }
        let touched = laid.flow.touched(band.area(&laid).0);
        if self.listing_mut().box_over(touched) {
            return self.changed(ui);
        }
        ui.invalidate(self.pane());
    }

    /// Lets the box go, and what it selected stays.
    pub fn drop_band(&mut self) {
        if self.band.take().is_none() {
            return;
        }
        // another tab or half may have come into use since the press
        for tab in &mut self.tabs {
            tab.listing.forget_box();
            tab.other.iter_mut().for_each(|other| other.listing.forget_box());
        }
    }

    /// The button was let go, or something else goes on with what is selected.
    pub fn end_band(&mut self, ui: &mut Ui<Self>) {
        let pane = ui.rect(self.pane());
        self.band_anew(ui);
        if let Some(band) = self.band.as_ref().filter(|band| band.out) {
            let laid = self.laid(Size::new(pane.w, pane.h));
            let ends = band.ends(&laid, &laid.flow.touched(band.area(&laid).0));
            self.listing_mut().end_box(ends);
            self.drop_band();
            self.changed(ui);
        }
        self.drop_band();
    }

    /// The button was let go. Answers whether that did something.
    pub fn band_let_go(&mut self, ui: &mut Ui<Self>) -> bool {
        let Some(band) = &self.band else { return false };
        let (out, held_back) = (band.out, band.held_back);
        self.end_band(ui);
        if !out && held_back {
            self.listing_mut().deselect();
            self.changed(ui);
        }
        out || held_back
    }

    /// A key while the button is held: Escape gives back what was selected before, any other
    /// takes the box as it is. Answers whether it is dealt with.
    pub fn band_key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        // Ctrl may be let go of as the box is drawn
        if self.band.is_none() || matches!(key.key, Key::Shift | Key::Ctrl | Key::Alt) {
            return false;
        }
        if key.key == Key::Escape && self.boxes() {
            self.listing_mut().unbox();
            self.drop_band();
            self.changed(ui);
            return true;
        }
        self.end_band(ui);
        false
    }

    /// Whether the pointer is where the view scrolls on by itself.
    pub fn band_pulls(&self, ui: &Ui<Self>) -> bool {
        let pane = ui.rect(self.pane());
        let band = self.band.as_ref().filter(|band| band.out);
        band.is_some_and(|band| band.pull(&self.laid(Size::new(pane.w, pane.h))) != 0.0)
    }

    /// A step of that. Answers whether another is to follow.
    pub fn band_creeps(&mut self, ui: &mut Ui<Self>) -> bool {
        let pane = ui.rect(self.pane());
        let laid = self.laid(Size::new(pane.w, pane.h));
        let Some(band) = self.band.as_mut().filter(|band| band.out) else { return false };
        let pull = band.pull(&laid) * STEP.as_secs_f32();
        if pull == 0.0 {
            band.owed = 0.0;
            return false;
        }
        if band.owed * pull < 0.0 {
            band.owed = 0.0;
        }
        band.owed += pull;
        let view = laid.flow.scroll(laid.offset, laid.height);
        let (by, last) = (pull.signum() as i32, (view.total - view.visible).max(0));
        let mut to = view.offset;
        while (0..=last).contains(&(to + by)) {
            // whole lines: those of a grid are several cells high
            let high = (laid.flow.scrolled(to + by) - laid.flow.scrolled(to)) as f32;
            if band.owed.abs() < high.abs() {
                break;
            }
            band.owed -= high;
            to += by;
        }
        if to != view.offset {
            self.listing_mut().scroll_to(&laid.flow, laid.height, to);
            self.band_anew(ui);
        }
        (0..=last).contains(&(to + by))
    }

    /// The box on the half looked at, in a pane this size: where its entries scroll, the
    /// cells of the box and how far inside them it lies.
    pub fn band_shown(&self, size: Size) -> Option<(Rect, Rect, [u8; 4])> {
        let band = self.band.as_ref().filter(|band| band.out)?;
        if self.stays() || self.looked_at() != band.on.0 {
            return None;
        }
        let laid = self.laid(size);
        let (area, inset) = band.area(&laid);
        let from = laid.flow.origin(laid.offset);
        Some((laid.field, Rect { x: area.x + from.x, y: area.y + from.y, ..area }, inset))
    }
}

/// Before the entries are painted: the page's own cells let the box be seen behind them.
pub fn lay(canvas: &mut Canvas<'_>, (field, area, _): (Rect, Rect, [u8; 4])) {
    let ground = canvas.theme().panel_bg;
    canvas.shape(Shape {
        area: area.intersect(field),
        fill_alpha: 0,
        stands: Some(ground),
        ..Shape::default()
    });
}

/// After them: the box over what it touches, under the names and pictures.
pub fn draw(canvas: &mut Canvas<'_>, (field, area, inset): (Rect, Rect, [u8; 4])) {
    let theme = canvas.theme();
    if canvas.has_shapes() {
        let shape = Shape {
            area,
            inset,
            radius: 2,
            line_width: 4,
            fill: theme.accent,
            fill_alpha: FILL,
            line: theme.accent,
            line_alpha: LINE,
            ..Shape::default()
        };
        canvas.clipped(field).shape(shape);
        return;
    }
    // a picture made of cells has colours of its own: only the grounds are tinted
    let grounds = [theme.panel_bg, row_colors(canvas, true).1, row_colors(canvas, false).1];
    let tinted = grounds.map(|ground| {
        let ground = if ground.is_rgb() { ground } else { solid(theme) };
        ground.mix(theme.accent, TINT)
    });
    let area = area.intersect(field);
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            let Some(cell) = canvas.cell(x, y) else { continue };
            if let Some(at) = grounds.iter().position(|&ground| ground == cell.bg) {
                cell.bg = tinted[at];
            }
        }
    }
}

#[cfg(test)]
mod tests;
