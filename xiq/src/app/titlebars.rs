//! What is on the titlebars xic puts over windows: their icons and titles,
//! and the marks on the buttons. All of a monitor's are on one surface that is
//! never shown itself; the compositor is told what is where on it, and takes
//! each bar's from there. The bars' ground, and what lights up under the
//! pointer, it draws itself. There is no surface while no window has a bar.

use super::*;
use crate::config::Rgba;
use crate::launcher::icons::Pixels;
use crate::services::compositor::{BarPart, BarPiece, BarTitle};
use crate::ui::scene::{Align, HAlign, Item};

/// As wide as the compositor gives any title, in its units: windows of any
/// width then need no other surface.
const WIDE: i32 = 480;
/// Rows are added so many at a time, for the same reason.
const ROWS: usize = 8;
/// How wide what a mark is in the middle of is.
const CELL: i32 = 32;
const PARTS: [BarPart; 4] = [BarPart::Minimize, BarPart::Maximize, BarPart::Restore, BarPart::Close];

/// In layout units, before a title: also what keeps it off a round corner.
const PAD: u32 = 12;
const GAP: u32 = 8;
const ICON: u32 = 18;
const TEXT: f32 = 13.0;
/// How far a mark goes from its middle and how thick its strokes are, in the
/// compositor's units, as the bar is: on whole pixels they are sharp.
const REACH: f32 = 4.5;
const STROKE: f32 = 1.2;

#[derive(Default)]
pub(super) struct Titlebars {
    titles: Vec<BarTitle>,
    /// What each monitor's surface was last said to have, and its size.
    said: Vec<Sheet>,
}

/// A surface: its size and what is where on it, in the compositor's units.
#[derive(Clone, Debug, Default, PartialEq)]
struct Sheet {
    size: (i32, i32),
    pieces: Vec<BarPiece>,
}

/// The marks are in the first row, and each title has one of its own. It is
/// no smaller than it `was`.
fn sheet(titles: &[&BarTitle], was: (i32, i32)) -> Option<Sheet> {
    let high = titles.iter().map(|t| t.room.1).max()?;
    let wide = titles.iter().map(|t| t.room.0).max()?.max(WIDE).max(was.0);
    let rows = (titles.len() + 1).next_multiple_of(ROWS) as i32;
    let marks = PARTS.iter().zip(0..).map(|(&part, k)| (part, [k * CELL, 0, CELL, high]));
    let titled = titles.iter().zip(1..).map(|(t, k)| (BarPart::Title(t.window), [0, k * high, t.room.0, high]));
    Some(Sheet { size: (wide, (rows * high).max(was.1)), pieces: marks.chain(titled).collect() })
}

/// A mark with its middle at `(x, y)`, in layout units of `s` pixels.
fn mark(part: BarPart, (x, y): (f32, f32), s: f32, color: Rgba, out: &mut Vec<Item>) {
    let (r, width) = (REACH / s, STROKE / s);
    let mut line = |[x0, y0, x1, y1]: [f32; 4]| out.push(Item::Line { x0: x + x0, y0: y + y0, x1: x + x1, y1: y + y1, width, color });
    let mut around = |[a, b, c, d]: [f32; 4]| [[a, b, c, b], [c, b, c, d], [c, d, a, d], [a, d, a, b]].into_iter().for_each(&mut line);
    // Two pixels: how far the window behind stands out from the one before.
    let step = 2.0 / s;
    match part {
        BarPart::Minimize => line([-r, 0.5 / s, r, 0.5 / s]),
        BarPart::Maximize => around([-r, -r, r, r]),
        BarPart::Restore => {
            around([-r, -r + step, r - step, r]);
            line([-r + step, -r, r, -r]);
            line([r, -r, r, r - step]);
        }
        BarPart::Close => {
            line([-r, -r, r, r]);
            line([-r, r, r, -r]);
        }
        BarPart::Title(_) => {}
    }
}

/// The side of an icon in a bar `h` high, in layout units.
fn icon_size(h: u32) -> u32 {
    ICON.min(h * 3 / 5)
}

/// A window's icon and title in its room, from the left, cut to that.
fn title(t: &BarTitle, icon: Option<&Pixels>, (x, y, w, h): (u32, u32, u32, u32), fonts: &FontSet, out: &mut Vec<Item>) {
    let side = icon_size(h);
    let mut from = PAD;
    if let Some(px) = icon.filter(|_| w >= PAD + side) {
        out.push(Item::Image { rect: Rect::new(x + PAD, y + h.saturating_sub(side) / 2, side, side), radius: 0.0, px: px.clone() });
        from += side + GAP;
    }
    let room = w.saturating_sub(from + GAP);
    let size = TEXT.min(h as f32 * 0.45);
    let name = if t.title.is_empty() { &t.app_id } else { &t.title };
    let text = fonts.elide(Family::Sans, name, size, room);
    if text.is_empty() || room == 0 {
        return;
    }
    out.push(Item::Text {
        rect: Rect::new(x + from, y, room, h),
        text,
        color: N::fg(),
        size,
        family: Family::Sans,
        tracking: 0.0,
        halign: HAlign::Left,
        valign: Align::Center,
        clip: true,
        tag: None,
    });
}

/// All of a sheet's pieces; `titles` and their icons are in the order of
/// theirs.
fn draw(sheet: &Sheet, titles: &[(&BarTitle, Option<Pixels>)], s: f32, fonts: &FontSet) -> Vec<Item> {
    let units = |v: i32| (v.max(0) as f32 / s).round() as u32;
    let mut out = Vec::new();
    let mut titles = titles.iter();
    for &(part, [x, y, w, h]) in &sheet.pieces {
        match part {
            BarPart::Title(_) => {
                let Some((t, icon)) = titles.next() else { continue };
                title(t, icon.as_ref(), (units(x), units(y), units(w), units(h)), fonts, &mut out);
            }
            _ => mark(part, ((x + w / 2) as f32 / s, (y + h / 2) as f32 / s), s, N::fg(), &mut out),
        }
    }
    out
}

impl AppState {
    /// These windows have titlebars now.
    pub(super) fn set_bar_titles(&mut self, titles: Vec<BarTitle>) {
        if self.titlebars.titles != titles {
            self.titlebars.titles = titles;
            self.dirty_titlebars();
        }
    }

    pub(super) fn dirty_titlebars(&mut self) {
        for o in &mut self.outs {
            let surf = &mut o.drop_mut(Kind::Titlebars).surf;
            if !self.titlebars.titles.is_empty() || surf.surface.is_some() {
                surf.change = Change::Full;
            }
        }
    }

    /// The icons of `titles`, at the pixels they fill.
    fn bar_icons(&mut self, titles: &[BarTitle], px: u32) -> Vec<Option<Pixels>> {
        self.dock_apps();
        let (apps, icons) = (&self.dock_apps, &mut self.icons);
        let icon = |t: &BarTitle| {
            let app = crate::launcher::match_app(apps, &t.app_id);
            let name = app.map_or(t.app_id.as_str(), |k| apps[k].icon.as_str());
            icons.as_mut().filter(|_| !name.is_empty()).and_then(|ic| ic.get_px(name, px))
        };
        titles.iter().map(icon).collect()
    }

    /// The surface of monitor `i`'s titlebars, made if there is none and at
    /// least of this size.
    fn place_titlebars(&mut self, i: usize, size: (i32, i32), qh: &QueueHandle<AppState>) {
        let (Some(comp), Some(shell)) = (self.comp.as_ref(), self.layer_shell.as_ref()) else { return };
        let output = self.outs[i].output.clone();
        let d = self.outs[i].drop_mut(Kind::Titlebars);
        if d.surf.surface.is_none() {
            let id = sid(i, Kind::Titlebars);
            let surface = comp.create_surface(qh, id);
            let layer = shell.get_layer_surface(&surface, Some(&output), Layer::Overlay, "xiq-titlebars".into(), qh, id);
            surface.set_buffer_scale(1);
            // Before it has a picture: it is not to be seen as it is.
            if let Some(b) = &self.backend {
                b.bar_pieces_on(&surface, &[]);
            }
            (d.surf.surface, d.surf.layer, d.pos) = (Some(surface), Some(layer), None);
        }
        // (`pos` has the size asked for: it stands nowhere.)
        if d.pos == Some(size) {
            return;
        }
        if let (Some(layer), Some(surface)) = (&d.surf.layer, &d.surf.surface) {
            layer.set_layer(Layer::Overlay);
            layer.set_anchor(Anchor::Top | Anchor::Left);
            layer.set_exclusive_zone(-1);
            layer.set_keyboard_interactivity(KeyboardInteractivity::None);
            layer.set_size(size.0 as u32, size.1 as u32);
            // What it has stays until it is drawn at the new size.
            surface.commit();
            d.surf.awaiting_conf = d.surf.conf.is_none();
        }
        d.pos = Some(size);
    }

    pub(super) fn render_titlebars(&mut self, i: usize, qh: &QueueHandle<AppState>) {
        let o = &self.outs[i];
        let titles: Vec<BarTitle> = self.titlebars.titles.iter().filter(|t| !o.gone && t.output == o.name).cloned().collect();
        self.titlebars.said.resize_with(self.outs.len(), Sheet::default);
        let was = self.titlebars.said[i].size;
        let Some(sheet) = sheet(&titles.iter().collect::<Vec<_>>(), was) else {
            self.titlebars.said[i] = Sheet::default();
            let d = self.outs[i].drop_mut(Kind::Titlebars);
            if d.drawn_h.take().is_some() {
                d.surf.unmap();
                d.pos = None;
            }
            d.surf.change = Change::Nothing;
            return;
        };
        self.place_titlebars(i, sheet.size, qh);
        let surf = &mut self.outs[i].drop_mut(Kind::Titlebars).surf;
        if surf.request_map() {
            return;
        }
        if surf.conf_px.is_some_and(|(w, h)| (w as i32, h as i32) != sheet.size) {
            // The size asked for is on its way, and draws it.
            surf.change = Change::Nothing;
            return;
        }
        let s = self.outs[i].ui_scale();
        let high = sheet.pieces.first().map_or(0, |p| p.1[3]);
        let icons = self.bar_icons(&titles, up(icon_size((high as f32 / s).round() as u32), s));
        let AppState { fonts, outs, shm, comp, backend, titlebars, .. } = self;
        let (Some(fonts), Some(shm), Some(comp)) = (fonts.as_ref(), shm.as_ref(), comp.as_ref()) else { return };
        let items = draw(&sheet, &titles.iter().zip(icons).collect::<Vec<_>>(), s, fonts);
        let d = outs[i].drop_mut(Kind::Titlebars);
        let changed = crate::ui::scene::damage(&d.surf.prev_items, &items, fonts);
        let drawn = d.drawn_h.is_some() && !d.surf.prev_items.is_empty();
        if changed.is_none() && drawn && titlebars.said[i] == sheet {
            d.surf.change = Change::Nothing;
            return;
        }
        if let (Some(b), Some(surface)) = (backend, &d.surf.surface) {
            b.bar_pieces_on(surface, &sheet.pieces);
        }
        let changed = changed.filter(|_| drawn);
        let committed = d.surf.present(shm, comp, qh, sid(i, Kind::Titlebars), Vec::new(), changed, |b, clip| {
            b.clipped(clip).fill(0);
            crate::ui::scene::CpuRenderer::new(fonts).render(&items, &mut b.clipped(clip));
        });
        if committed {
            d.drawn_h = Some(high as u32);
            d.surf.prev_items = items;
            titlebars.said[i] = sheet;
        }
    }
}

#[cfg(test)]
#[path = "titlebars/tests.rs"]
mod tests;
