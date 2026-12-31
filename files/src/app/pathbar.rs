//! Back, forward and up, and the path as parts to click.

use std::path::{Path, PathBuf};

use qxtui::Rect;
use qxtui::core::MenuItem;
use qxtui::core::canvas::{Canvas, Part, PartState, Sign};
use qxtui::core::{Cx, Drag, DropEffect, Flags, Offer, Styled, View, Widget};
use qxtui::render::{Style, width};
use qxtui::terminal::{MouseEvent, MouseKind, PointerShape};

use super::carry;
use super::paint::{ink, sign};
use super::places::{self, ShelfKind};
use super::{Files, Msg};
use crate::read::Within;
use crate::settings::View as ViewKind;

#[derive(Clone, PartialEq, Eq)]
enum Act {
    Back,
    Forward,
    Up,
    Go(PathBuf),
    Grid,
    Size(isize),
    Search,
    Two,
}

#[derive(Default)]
pub struct PathBar {
    /// The side it stands over; `None` for the one across the window.
    side: Option<bool>,
    /// What was painted where: from a column, so many cells.
    spots: Vec<(i32, i32, Act)>,
    hover: Option<i32>,
    calm: bool,
}

/// The path's parts from the root, the home folder standing for all above it.
fn parts(path: &Path, home: &Path) -> Vec<(String, PathBuf)> {
    let mut parts = Vec::new();
    for above in path.ancestors() {
        if above == home {
            parts.push(("Home".to_owned(), above.to_owned()));
            break;
        }
        let name = match above.file_name() {
            Some(name) => name.to_string_lossy().into_owned(),
            None => "/".to_owned(),
        };
        parts.push((name, above.to_owned()));
    }
    parts.reverse();
    parts
}

impl Styled for PathBar {}

impl PathBar {
    pub fn of(right: bool) -> PathBar {
        PathBar { side: Some(right), ..PathBar::default() }
    }

    fn spot(&self, x: i32) -> Option<&(i32, i32, Act)> {
        self.spots.iter().find(|(from, cells, _)| x >= *from && x < from + cells)
    }

    /// A button that says `said`, drawn as the sign it stands for if it is one.
    fn chip(
        &mut self,
        canvas: &mut Canvas<'_>,
        x: i32,
        (drawn, said): (Option<Sign>, &str),
        act: Act,
        on: bool,
    ) -> i32 {
        let theme = canvas.theme();
        let cells = width::of_text(said) + 2;
        let hover = on && self.hover.is_some_and(|at| at >= x && at < x + cells);
        let ground = if hover { theme.faint } else { theme.panel_bg };
        if hover {
            let area = Rect::new(x, 0, cells, 1);
            let state = PartState { hover, ..PartState::default() };
            canvas.part(Part::Control(ground), area, state);
            canvas.fill_rect(area, ground);
        }
        let tint = match () {
            () if !on => theme.faint,
            () if self.calm => theme.dim,
            () => theme.text,
        };
        let style = ink(tint, ground);
        match drawn {
            Some(drawn) => sign(canvas, Rect::new(x, 0, cells, 1), (drawn, said), style),
            None => _ = canvas.text(x + 1, 0, said, style),
        }
        if on {
            self.spots.push((x, cells, act));
        }
        x + cells
    }
}

impl Widget<Files> for PathBar {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, as_painted: true, ..Flags::default() }
    }

    fn paint(&mut self, cx: &View<'_, Files>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        canvas.fill(theme.panel_bg);
        self.spots.clear();
        if !cx.hovered() {
            self.hover = None;
        }
        let seen = cx.app.seen_at(self.side.unwrap_or(cx.app.sides().right));
        self.calm = seen.calm;
        // where a shelf's list is kept is nobody's business: it has its name and no way up
        let shelf = seen.shelf.filter(|kind| *kind != ShelfKind::Archive);
        let parts = match shelf {
            Some(kind) => vec![(kind.name().to_owned(), seen.path.to_owned())],
            None => parts(seen.path, cx.app.home()),
        };
        let cells = |part: &(String, PathBuf)| width::of_text(&part.0) + 4;
        let usage = seen.usage.is_some();
        let grid = !usage && seen.view.view == ViewKind::Grid;
        // the folder's own name matters most: the buttons, which all have keys, make room
        // for it, the sizes first and the view's last
        let dots = if parts.len() > 1 { 4 } else { 0 };
        let need = 8 + dots + parts.last().map_or(0, |part| width::of_text(&part.0));
        let (mut size, mut search, mut two, mut view) = (grid, true, true, true);
        let start = |size: bool, search: bool, two: bool, view: bool| {
            let four = i32::from(search) + i32::from(two) + i32::from(view);
            canvas.width() - 4 * four - 7 * i32::from(size)
        };
        if start(size, search, two, view) < need {
            size = false;
        }
        if start(size, search, two, view) < need {
            search = false;
        }
        if start(size, search, two, view) < need {
            two = false;
        }
        if start(size, search, two, view) < need {
            view = false;
        }
        let buttons = start(size, search, two, view);
        let mut x = 1;
        // the two that go through the past give way before any of those
        if need + 6 <= buttons {
            x = self.chip(canvas, x, (Some(Sign::ChevronLeft), "‹"), Act::Back, seen.back);
            x = self.chip(canvas, x, (Some(Sign::ChevronRight), "›"), Act::Forward, seen.forward);
        }
        let up = shelf.is_none() && seen.path.parent().is_some();
        x = self.chip(canvas, x, (Some(Sign::ArrowUp), "↑"), Act::Up, up);
        x += 2;
        // how the folder shows, at the right
        let mut right = canvas.width();
        if view {
            right -= 4;
            // from disk use the one way that is not there already is back to the folder
            let list = grid || usage;
            let look = if list { (Some(Sign::List), "≡") } else { (Some(Sign::Grid), "▦") };
            self.chip(canvas, right, look, Act::Grid, true);
        }
        if search {
            right -= 4;
            self.chip(canvas, right, (Some(Sign::Search), "⌕"), Act::Search, true);
        }
        if two {
            right -= 4;
            self.chip(canvas, right, (Some(Sign::Halves), "◫"), Act::Two, true);
        }
        if size {
            right -= 7;
            let next = self.chip(canvas, right, (Some(Sign::Minus), "−"), Act::Size(-1), true);
            self.chip(canvas, next, (Some(Sign::Plus), "+"), Act::Size(1), true);
        }
        // the folder itself matters most: drop from the front until the rest fits
        let mut first = 0;
        while first + 1 < parts.len() && x + parts[first..].iter().map(cells).sum::<i32>() > right {
            first += 1;
        }
        let dim = ink(theme.dim, theme.panel_bg);
        let step = |canvas: &mut Canvas<'_>, x| {
            sign(canvas, Rect::new(x, 0, 1, 1), (Sign::ChevronRight, "›"), dim);
        };
        if first > 0 {
            canvas.text(x, 0, "…", dim);
            step(canvas, x + 2);
            x += 4;
        }
        for (at, (mut name, path)) in parts.into_iter().enumerate().skip(first) {
            if at > first {
                step(canvas, x);
                x += 1;
            }
            // a name longer than all the room is cut, not drawn over the buttons
            if x + width::of_text(&name) + 2 > buttons {
                while !name.is_empty() && x + width::of_text(&name) + 3 > buttons {
                    name.pop();
                }
                name.push('…');
            }
            x = self.chip(canvas, x, (None, &name), Act::Go(path), true);
        }
        // the folder of the half in use stands out from the other's
        if let Some(&(from, cells, _)) = self.spots.last()
            && self.side.is_some()
            && !self.calm
        {
            canvas.style(from + 1, 0, cells - 2, Style::BOLD | Style::UNDERLINE);
        }
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Files, ()>, event: &MouseEvent) -> bool {
        if event.kind != MouseKind::Motion {
            return false;
        }
        let x = event.x - cx.ui.rect().x;
        let before = self.hover.replace(x).and_then(|at| self.spot(at).map(|spot| spot.0));
        before != self.spot(x).map(|spot| spot.0)
    }

    fn pointer_shape(&self, cx: &View<'_, Files>, at: qxtui::Point) -> Option<PointerShape> {
        self.spot(at.x - cx.rect().x).map(|_| PointerShape::Hand)
    }

    fn menu(&self, _cx: &View<'_, Files>, at: qxtui::Point) -> Vec<MenuItem<Msg>> {
        match self.spot(at.x) {
            Some((_, _, Act::Go(path))) => places::open_here(path),
            _ => Vec::new(),
        }
    }

    fn click(&mut self, cx: &mut Cx<'_, Files, ()>, at: qxtui::Point) {
        let Some((_, _, act)) = self.spot(at.x) else { return };
        match act.clone() {
            Act::Back => cx.app.back(&mut cx.ui),
            Act::Forward => cx.app.forward(&mut cx.ui),
            Act::Up => cx.app.up(&mut cx.ui),
            Act::Go(path) => cx.app.open(&mut cx.ui, path),
            Act::Grid if cx.app.tab().usage.is_some() => cx.app.leave_usage(&mut cx.ui),
            Act::Grid => cx.app.toggle_grid(),
            Act::Size(by) => cx.app.resize_grid(by),
            Act::Search => cx.app.open_find(&mut cx.ui, Within::Names),
            Act::Two => cx.app.toggle_two(&mut cx.ui),
        }
        cx.app.changed(&mut cx.ui);
    }

    fn drag_over(
        &mut self,
        cx: &mut Cx<'_, Files, ()>,
        drag: &mut Drag,
        at: qxtui::Point,
    ) -> DropEffect {
        let part = match self.spot(at.x) {
            Some((_, _, Act::Go(path))) if drag.offer().is_none_or(Offer::is_placed) => {
                Some(path.clone())
            }
            _ => None,
        };
        let effect = part.as_ref().map_or(DropEffect::None, |path| cx.app.drop_answer(drag, path));
        let lit = (effect != DropEffect::None).then_some(at.x);
        if let Some(into) = part.filter(|_| lit.is_some()) {
            let spot = carry::Spot { into, opens: Some(self.side), marks: false };
            *cx.app.spot.borrow_mut() = Some(spot);
        }
        cx.app.coming(&mut cx.ui, drag, effect);
        if std::mem::replace(&mut self.hover, lit) != lit {
            cx.ui.repaint();
        }
        effect
    }

    fn drag_leave(&mut self, cx: &mut Cx<'_, Files, ()>, _drag: &Drag) {
        self.hover = None;
        cx.app.gone(&mut cx.ui);
        cx.ui.repaint();
    }

    fn dropped(
        &mut self,
        cx: &mut Cx<'_, Files, ()>,
        drag: &Drag,
        at: qxtui::Point,
        _effect: DropEffect,
    ) {
        self.hover = None;
        if let Some((_, _, Act::Go(path))) = self.spot(at.x) {
            let path = path.clone();
            cx.app.take_drop(&mut cx.ui, drag, path);
        }
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, Files, ()>, _to: qxtui::core::WidgetId) {
        self.hover = None;
        cx.ui.repaint();
    }
}
