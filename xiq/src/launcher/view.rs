//! The launcher panel: geometry and display list (pure; `app` presents it).
//!
//! It stands where Settings → Panels says (`app::stand`): a bar-wide droplet
//! at the screen's bottom or top edge that unrolls from there, a card in the
//! middle, a column at a side, or the whole screen. Its height follows the
//! result count (eased), up to so many rows, but for the last two; content
//! sits at its final position and is revealed by the moving edge. Until
//! something is typed the apps can be a grid of icons or of tiles, or not show
//! at all.
//!
//! Over the QML version: the characters your query matched are drawn in the
//! accent colour, there's a real text cursor, and a long query scrolls to
//! keep its end visible.

use super::{Launcher, Mode, Row};
use crate::app::stand::{Apps, Panels, Place, Stand, Which};
use crate::app::Hit;
use crate::config as N;
use crate::model::Target;
use crate::ui::render::fb::{Buf, Rect};
use crate::ui::render::font::{Family, FontSet};
use crate::ui::scene::{Align, HAlign, Item, Style};

const PAD_V: u32 = 14;
const SEARCH_H: u32 = 40;
const GAP: u32 = 6;
const MODE_H: u32 = 18;
pub const ROW_H: u32 = 36;
pub const ICON: u32 = 22;
/// An app in the grid of icons, there and on the whole screen, and as a tile.
const CELL: (u32, u32) = (116, 104);
const LARGE_CELL: (u32, u32) = (152, 140);
const TILE: (u32, u32) = (264, 60);
/// How many lines of icons are seen where it is as high as what is in it.
const LINES: u32 = 4;
/// How wide the card in the middle is as a list, and the column at a side.
const CARD_W: u32 = 640;
const SIDE_W: u32 = 400;
/// One of xiq's own symbols, on a tile as large as an icon.
const SYMBOL: u32 = 14;
const QUERY_SIZE: f32 = 14.0;
const TITLE_SIZE: f32 = 13.0;
const SUB_SIZE: f32 = 11.0;
const GRID_TEXT: f32 = 12.0;
const PLACEHOLDER: &str = "Search apps, windows, !run, /files…";

/// Where the launcher is on a screen, and how it shows the apps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geom {
    /// Its body as high as it gets.
    pub stand: Stand,
    apps: Apps,
    /// Where in the body the search field begins, and how wide all is.
    top: u32,
    col: u32,
    /// An app in the grid, and its icon.
    cell: (u32, u32),
    icon: u32,
    /// It is as high as that whatever is in it.
    tall: bool,
}

impl Geom {
    pub fn for_screen((sw, sh): (u32, u32), chosen: &Panels) -> Self {
        let (spot, apps) = (chosen.spot(Which::Launcher), chosen.apps);
        let (place, full) = (spot.place, spot.place == Place::Full);
        let (cell, icon) = match apps {
            Apps::Icons if full => (LARGE_CELL, 72),
            Apps::Icons => (CELL, 48),
            Apps::Tiles => (TILE, 36),
            Apps::List | Apps::Search => ((CARD_W, ROW_H), ICON),
        };
        let pads = 2 * N::PAD_H;
        // So many of them side by side where it is as wide as it likes to be.
        let of = |icons: u32, tiles: u32, list: u32| match apps {
            Apps::Icons => icons * cell.0,
            Apps::Tiles => tiles * cell.0,
            _ => list,
        };
        let w = match place {
            // As wide as the bar.
            Place::Bottom | Place::Top if apps != Apps::Search => crate::bar::notch::Geom::for_screen(sw).bar_w,
            Place::Left | Place::Right => of(4, 1, SIDE_W - pads) + pads,
            Place::Full => sw,
            _ => of(7, 3, CARD_W - pads) + pads,
        };
        let w = if full { w } else { w.min(sw.saturating_sub(40)) };
        let col = w.saturating_sub(pads);
        let col = if full { of(8, 4, CARD_W).min(col) } else { col };
        let top = if full { sh / 9 } else { PAD_V };
        let tall = full || place.aside();
        let (head, most) = (top + UNDER + PAD_V, place.tall(sh));
        let lines = match apps {
            Apps::Icons => LINES * cell.1,
            _ => chosen.rows as u32 * ROW_H,
        };
        // (What is typed is found in a list, which may be the higher one.)
        let h = if tall { most } else { (head + lines.max(chosen.rows as u32 * ROW_H)).min(most) };
        Self { stand: Stand::new(spot, w, h), apps, top, col, cell, icon, tall }
    }

    /// What is below everything above the results.
    fn room(&self) -> u32 {
        self.stand.h.saturating_sub(self.top + UNDER + PAD_V)
    }

    /// Tells the launcher how much it can show there.
    pub fn fit(&self, l: &mut Launcher) {
        l.most = Some((self.room() / ROW_H).max(1) as usize);
        let lines = self.room() / self.cell.1;
        let lines = if self.apps == Apps::Icons && !self.tall { lines.min(LINES) } else { lines };
        let grid = ((self.col / self.cell.0).max(1) as usize, lines.max(1) as usize);
        l.grid = matches!(self.apps, Apps::Icons | Apps::Tiles).then_some(grid);
        l.bare = self.apps == Apps::Search;
    }

    /// How large the icons are of what `l` shows.
    pub fn icon(&self, l: &Launcher) -> u32 {
        if l.in_grid() { self.icon } else { ICON }
    }

    /// How high it is with what `l` has found (it hugs the list).
    pub fn body_h(&self, l: &Launcher) -> f32 {
        if l.is_bare() && self.stand.spot.place != Place::Full {
            return (self.top + SEARCH_H + PAD_V) as f32;
        }
        if self.tall {
            return self.stand.h as f32;
        }
        let (across, down) = l.fits();
        let lines = l.rows.len().div_ceil(across).min(down) as u32;
        (self.top + UNDER + lines * if l.in_grid() { self.cell.1 } else { ROW_H } + PAD_V) as f32
    }
}

/// From the top of the search field to the results: the field and the mode's
/// name.
const UNDER: u32 = SEARCH_H + GAP + MODE_H + GAP;

/// Animated values the panel is drawn with.
#[derive(Clone, Copy, Debug)]
pub struct Anim {
    /// Unroll 0..=1.
    pub ext: f32,
    /// Current (eased) body height.
    pub body_h: f32,
    /// Selection highlight position, in rows (eased).
    pub sel: f32,
}

impl Anim {
    /// What of the panel shows.
    pub fn seen(&self, g: &Geom) -> Rect {
        g.stand.seen(self.body_h.round() as u32, self.ext)
    }
}

fn text(rect: Rect, s: String, color: [u8; 4], size: f32, halign: HAlign) -> Item {
    Item::Text { rect, text: s, color, size, family: Family::Sans, tracking: 0.0, halign, valign: Align::Center, clip: false, tag: None }
}

/// A title with the matched characters (`hl`, char indices) in the accent
/// colour; elided to `w` if needed.
fn highlighted(out: &mut Vec<Item>, r: Rect, title: &str, hl: &[usize], fonts: &FontSet) {
    let shown = fonts.elide(Family::Sans, title, TITLE_SIZE, r.w);
    let chars: Vec<char> = shown.chars().collect();
    let keep = if shown == title { chars.len() } else { chars.len().saturating_sub(1) }; // not the "…"
    let mut i = 0;
    while i < chars.len() {
        let on = i < keep && hl.contains(&i);
        let mut j = i + 1;
        while j < chars.len() && (j < keep && hl.contains(&j)) == on {
            j += 1;
        }
        let prefix: String = chars[..i].iter().collect();
        let seg: String = chars[i..j].iter().collect();
        let x = r.x + fonts.measure(Family::Sans, &prefix, TITLE_SIZE, 0.0);
        let color = if on { N::ACCENT } else { N::fg() };
        out.push(text(Rect::new(x, r.y, r.right().saturating_sub(x), r.h), seg, color, TITLE_SIZE, HAlign::Left));
        i = j;
    }
}

/// The panel's display list and pointer targets. `icon(name)` returns a
/// loaded icon (or `None`: drawn without one until it arrives).
pub fn items(
    g: &Geom,
    l: &Launcher,
    a: &Anim,
    fonts: &FontSet,
    mut icon: impl FnMut(&str) -> Option<crate::launcher::icons::Pixels>,
) -> (Vec<Item>, Vec<Hit>) {
    let mut out = Vec::new();
    let mut hits = Vec::new();
    let (seen, high) = (a.seen(g), a.body_h.round() as u32);
    if seen.w == 0 || seen.h == 0 {
        return (out, hits);
    }
    out.push(g.stand.shape(high, a.ext));

    // Content at its final position for the current body height.
    let body = g.stand.seen(high, 1.0);
    let cw = g.col;
    let cx = body.x + (body.w - cw) / 2;

    // Search field, query, caret.
    let field = Rect::new(cx, body.y + g.top, cw, SEARCH_H);
    out.push(Item::Panel { rect: field, style: Style::default().bg(N::field_tint()).radius(10.0), tag: None });
    let inner = Rect::new(field.x + 14, field.y, field.w.saturating_sub(28), field.h);
    if l.query.is_empty() {
        out.push(text(inner, PLACEHOLDER.into(), N::dim_on(&[N::field_tint()]), QUERY_SIZE, HAlign::Left));
    }
    let tw = fonts.measure(Family::Sans, &l.query, QUERY_SIZE, 0.0);
    // Long query: keep the end in view (right-aligned, clipped).
    let overflow = tw.saturating_sub(inner.w);
    if !l.query.is_empty() {
        out.push(Item::Text {
            rect: inner,
            text: l.query.clone(),
            color: N::fg_on(&[N::field_tint()]),
            size: QUERY_SIZE,
            family: Family::Sans,
            tracking: 0.0,
            halign: if overflow > 0 { HAlign::Right } else { HAlign::Left },
            valign: Align::Center,
            clip: true,
            tag: None,
        });
    }
    let before: String = l.query.chars().take(l.cursor).collect();
    let caret_x = (inner.x + fonts.measure(Family::Sans, &before, QUERY_SIZE, 0.0)).saturating_sub(overflow);
    out.push(Item::Panel {
        rect: Rect::new(caret_x.clamp(inner.x, inner.right()), field.y + 11, 2, SEARCH_H - 22),
        style: Style::default().bg(N::fg()).radius(1.0),
        tag: None,
    });

    if l.is_bare() {
        return (out, hits);
    }
    // Mode label (reserved row so the list never shifts).
    let label = l.mode_label();
    if !label.is_empty() {
        let color = if l.mode == Mode::Power { N::quiet_ink(N::ERROR) } else { N::dim() };
        out.push(Item::Text {
            rect: Rect::new(cx + 4, field.bottom() + GAP, cw, MODE_H),
            text: label.to_uppercase(),
            color,
            size: SUB_SIZE,
            family: Family::Sans,
            tracking: 2.0,
            halign: HAlign::Left,
            valign: Align::Center,
            clip: false,
            tag: None,
        });
    }

    // Result rows.
    let list_top = field.bottom() + GAP + MODE_H + GAP;
    if l.in_grid() {
        grid(&mut out, &mut hits, g, Rect::new(cx, list_top, cw, 0), l, a.sel, fonts, icon);
        return (out, hits);
    }
    let (_, down) = l.fits();
    let visible = l.rows.iter().enumerate().skip(l.scroll).take(down);
    // Selection highlight, eased between rows; clamped to the visible list.
    if !l.rows.is_empty() {
        let s = (a.sel - l.scroll as f32).clamp(0.0, (down - 1) as f32);
        let y = list_top as f32 + s * ROW_H as f32;
        out.push(Item::Panel {
            rect: Rect::new(cx, y.round() as u32, cw, ROW_H),
            style: Style::default().bg(N::sel_tint()).radius(10.0),
            tag: None,
        });
    }
    for (k, (idx, row)) in visible.enumerate() {
        let y = list_top + k as u32 * ROW_H;
        let rect = Rect::new(cx, y, cw, ROW_H);
        hits.push(Hit { area: rect, track: rect, target: Target::LauncherRow(idx as u16) });
        let ix = cx + 10;
        let at = Rect::new(ix, y + (ROW_H - ICON) / 2, ICON, ICON);
        picture(&mut out, row, at, &mut icon);
        let tx = ix + ICON + 10;
        let tw = (cx + cw).saturating_sub(tx + 10);
        if row.sub.is_empty() {
            highlighted(&mut out, Rect::new(tx, y, tw, ROW_H), &row.title, &row.hl, fonts);
        } else {
            highlighted(&mut out, Rect::new(tx, y + 1, tw, 19), &row.title, &row.hl, fonts);
            let sub = fonts.elide(Family::Sans, &row.sub, SUB_SIZE, tw);
            out.push(text(Rect::new(tx, y + 19, tw, 15), sub, N::dim(), SUB_SIZE, HAlign::Left));
        }
    }
    (out, hits)
}

/// A row's icon in `at`.
fn picture(out: &mut Vec<Item>, row: &Row, at: Rect, icon: &mut impl FnMut(&str) -> Option<crate::launcher::icons::Pixels>) {
    if let Some(drawn) = row.action.symbol() {
        // On a tile, as strong as the logos around it.
        let symbol = at.w * SYMBOL / ICON;
        let inset = (at.w - symbol) / 2;
        out.push(Item::Panel { rect: at, style: Style::default().bg(N::accent()).radius(at.w as f32 * 6.0 / ICON as f32), tag: None });
        out.push(Item::Icon { rect: Rect::new(at.x + inset, at.y + inset, symbol, symbol), icon: drawn, color: N::on_accent() });
    } else if let Some(px) = icon(&row.icon) {
        out.push(Item::Image { rect: at, radius: 0.0, px });
    }
}

/// The apps as a grid in `area`, from its top on: each its icon over its name,
/// or a tile with both and what it is. `glide` is where the selection is on its
/// way to.
#[allow(clippy::too_many_arguments)]
fn grid(out: &mut Vec<Item>, hits: &mut Vec<Hit>, g: &Geom, area: Rect, l: &Launcher, glide: f32, fonts: &FontSet, mut icon: impl FnMut(&str) -> Option<crate::launcher::icons::Pixels>) {
    let (across, _) = l.fits();
    // (What is left over is shared by the cells.)
    let (w, h) = (area.w / across as u32, g.cell.1);
    let cell = |i: usize| {
        let k = i.saturating_sub(l.scroll);
        Rect::new(area.x + (k % across) as u32 * w, area.y + (k / across) as u32 * h, w, h)
    };
    if !l.rows.is_empty() {
        // Along its line it glides; to another one it goes at once.
        let near = glide.clamp((l.sel - l.sel % across) as f32, (l.sel - l.sel % across + across - 1) as f32);
        let to = cell(l.sel);
        let x = to.x as f32 + (near - l.sel as f32) * w as f32;
        out.push(Item::Panel {
            rect: Rect::new(x.round() as u32 + 4, to.y + 2, w - 8, h - 4),
            style: Style::default().bg(N::sel_tint()).radius(14.0),
            tag: None,
        });
    }
    for (i, row) in l.rows.iter().enumerate().skip(l.scroll).take(l.shown()) {
        let r = cell(i);
        hits.push(Hit { area: r, track: r, target: Target::LauncherRow(i as u16) });
        if g.apps == Apps::Tiles {
            picture(out, row, Rect::new(r.x + 14, r.y + (r.h - g.icon) / 2, g.icon, g.icon), &mut icon);
            let (x, w) = (r.x + 14 + g.icon + 12, r.w - g.icon - 40);
            let mut line = |y, h, t: &str, color, size| out.push(text(Rect::new(x, r.y + y, w, h), fonts.elide(Family::Sans, t, size, w), color, size, HAlign::Left));
            match row.sub.is_empty() {
                true => line(0, r.h, &row.title, N::fg(), TITLE_SIZE),
                false => {
                    line(11, 20, &row.title, N::fg(), TITLE_SIZE);
                    line(31, 16, &row.sub, N::dim(), SUB_SIZE);
                }
            }
            continue;
        }
        let top = (r.h - g.icon - 26) / 2;
        picture(out, row, Rect::new(r.x + (r.w - g.icon) / 2, r.y + top, g.icon, g.icon), &mut icon);
        let name = fonts.elide(Family::Sans, &row.title, GRID_TEXT, r.w - 20);
        out.push(text(Rect::new(r.x + 10, r.y + top + g.icon + 8, r.w - 20, 18), name, N::fg(), GRID_TEXT, HAlign::Center));
    }
}

/// Draw the launcher's content (its panel and rows), confined to what has
/// unrolled (`seen`) — over whatever is already drawn (clear it first).
pub fn draw_content(b: &mut Buf, items: &[Item], seen: Rect, clip: Rect, fonts: &FontSet) {
    let r = crate::ui::scene::CpuRenderer::new(fonts);
    let (shape, content) = items.split_at(1.min(items.len()));
    r.render(shape, &mut b.clipped(clip));
    let inside = Rect::intersect(clip, seen);
    if inside.w > 0 && inside.h > 0 {
        r.render(content, &mut b.clipped(inside));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::{Action, Row};

    fn fonts() -> FontSet {
        let p = || crate::ui::render::font::Painter::new(crate::config::MONO_FONTS[0]).unwrap();
        FontSet::new(p(), p())
    }

    fn launcher(n: usize) -> Launcher {
        let mut l = Launcher::default();
        l.open = true;
        l.rows = (0..n)
            .map(|i| Row { title: format!("App {i}"), sub: "sub".into(), icon: String::new(), hl: vec![0], action: Action::Nothing })
            .collect();
        l
    }

    const SCREEN: (u32, u32) = (1920, 1080);

    fn chosen(place: Place, apps: Apps, rows: usize) -> Panels {
        let mut p = Panels { apps, rows, ..Default::default() };
        p.spots[Which::Launcher as usize] = place.into();
        p
    }

    #[test]
    fn geometry_matches_the_bar_and_hugs_results() {
        let g = Geom::for_screen(SCREEN, &chosen(Place::Bottom, Apps::List, Panels::default().rows));
        assert_eq!((g.stand.w, g.stand.h), (1050, 14 * 2 + 40 + 6 + 18 + 6 + 12 * 36));
        let h = |n: usize| g.body_h(&launcher(n));
        assert!(h(3) < h(12) && h(40) == h(12), "grows with results, capped");
        assert_eq!(h(12), g.stand.h as f32);
    }

    #[test]
    fn a_bare_field_is_all_there_is_until_something_is_typed() {
        let g = Geom::for_screen(SCREEN, &chosen(Place::Middle, Apps::Search, 8));
        let mut l = launcher(30);
        g.fit(&mut l);
        let draw = |l: &Launcher| items(&g, l, &Anim { ext: 1.0, body_h: g.body_h(l), sel: 0.0 }, &fonts(), |_| None).1.len();
        assert_eq!((g.body_h(&l), draw(&l)), ((14 * 2 + 40) as f32, 0));
        l.query = "a".into();
        assert_eq!((g.body_h(&l), draw(&l)), (g.stand.h as f32, 8));
    }

    /// Wherever it stands and however its results are shown: all of them in
    /// it, none on another, and all of it on the screen.
    #[test]
    fn everything_shown_is_in_the_panel() {
        let f = fonts();
        for screen in [(1024, 640), (1280, 720), SCREEN, (2560, 1440)] {
            for place in Place::ALL {
                for (apps, rows, n) in [(Apps::List, 6, 40), (Apps::List, 12, 3), (Apps::Icons, 8, 60), (Apps::Icons, 8, 2), (Apps::Tiles, 12, 0), (Apps::Tiles, 12, 60), (Apps::Search, 12, 60)] {
                    let g = Geom::for_screen(screen, &chosen(place, apps, rows));
                    assert!(g.stand.w <= screen.0 && g.stand.h <= screen.1, "{screen:?} {place:?} {apps:?}");
                    let mut l = launcher(n);
                    g.fit(&mut l);
                    let a = Anim { ext: 1.0, body_h: g.body_h(&l), sel: 0.0 };
                    assert!(a.body_h <= g.stand.h as f32, "{screen:?} {place:?} {apps:?}");
                    let (_, hits) = items(&g, &l, &a, &f, |_| None);
                    assert_eq!(hits.len(), if l.is_bare() { 0 } else { n.min(l.shown()) });
                    let body = a.seen(&g);
                    for (i, h) in hits.iter().enumerate() {
                        assert_eq!(Rect::intersect(h.area, body), h.area, "{screen:?} {place:?} {apps:?}");
                        assert!(hits[..i].iter().all(|o| Rect::intersect(o.area, h.area).w == 0 || Rect::intersect(o.area, h.area).h == 0));
                    }
                }
            }
        }
    }

    #[test]
    fn rows_become_hit_targets_and_scroll() {
        let f = fonts();
        let g = Geom::for_screen(SCREEN, &Panels::default());
        let mut l = launcher(30);
        let a = Anim { ext: 1.0, body_h: g.body_h(&l), sel: 0.0 };
        let (_, hits) = items(&g, &l, &a, &f, |_| None);
        assert_eq!(hits.len(), crate::launcher::MAX_ROWS, "only visible rows");
        assert_eq!(hits[0].target, Target::LauncherRow(0));
        l.scroll = 5;
        let (_, hits) = items(&g, &l, &a, &f, |_| None);
        assert_eq!(hits[0].target, Target::LauncherRow(5));
    }

    /// They stand among apps, which all have one.
    #[test]
    fn everything_of_xiqs_own_has_an_icon_of_its_own() {
        let f = fonts();
        let g = Geom::for_screen(SCREEN, &Panels::default());
        let mut l = launcher(0);
        for actions in [(0..N::ACTIONS.len()).map(Action::Xiq).collect::<Vec<_>>(), (0..N::POWER.len()).map(Action::Power).collect()] {
            let count = actions.len();
            l.rows = actions.into_iter().map(|action| Row { title: "x".into(), sub: "sub".into(), icon: String::new(), hl: Vec::new(), action }).collect();
            let a = Anim { ext: 1.0, body_h: g.body_h(&l), sel: 0.0 };
            let (out, hits) = items(&g, &l, &a, &f, |_| None);
            let icons: Vec<_> = out
                .iter()
                .filter_map(|i| match i {
                    Item::Icon { rect, icon, .. } => Some((*rect, *icon)),
                    _ => None,
                })
                .collect();
            assert_eq!(icons.len(), count);
            for (k, ((r, icon), hit)) in icons.iter().zip(&hits).enumerate() {
                assert!(Rect::intersect(*r, hit.area) == *r, "{r:?} is not in its row");
                assert!(icons[..k].iter().all(|i| i.1 != *icon), "{icon:?} stands for two");
            }
        }
    }

    /// The launcher in each place and look, on small screens side by side:
    /// `XIQ_PREVIEW=/x.ppm cargo test launcher_preview -- --ignored`
    #[test]
    #[ignore]
    fn launcher_preview() {
        let Ok(to) = std::env::var("XIQ_PREVIEW") else { return };
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        let f = FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS));
        let (w, h) = (1440, 860);
        let looks = [Apps::List, Apps::Icons, Apps::Tiles, Apps::Search];
        let mut fb = crate::ui::render::fb::Framebuf::new(w * 4, h * 6);
        fb.view().fill(0xFF_50_60_70);
        for (row, place) in Place::ALL.into_iter().enumerate() {
            for (column, apps) in looks.into_iter().enumerate() {
                let mut p = chosen(place, apps, 10);
                p.spots[Which::Launcher as usize].off = column % 2 == 1;
                let g = Geom::for_screen((w, h), &p);
                let mut l = launcher(0);
                l.rows = (0..60)
                    .map(|i| match i % (N::POWER.len() + N::ACTIONS.len()) {
                        i if i < N::POWER.len() => (Action::Power(i), N::POWER[i].name, N::POWER[i].sub),
                        i => (Action::Xiq(i - N::POWER.len()), N::ACTIONS[i - N::POWER.len()].name, N::ACTIONS[i - N::POWER.len()].sub),
                    })
                    .map(|(action, title, sub)| Row { title: title.into(), sub: sub.into(), icon: String::new(), hl: Vec::new(), action })
                    .collect();
                g.fit(&mut l);
                l.sel = 1;
                let a = Anim { ext: 1.0, body_h: g.body_h(&l), sel: 1.0 };
                let (mut out, _) = items(&g, &l, &a, &f, |_| None);
                let at = g.stand.origin((w as i32, h as i32));
                // (A shadow's room may be off the screen.)
                let at = (at.0 + (w * column as u32) as i32, at.1 + (h * row as u32) as i32);
                crate::ui::scene::translate_items(&mut out, at.0.max(0) as u32, at.1.max(0) as u32);
                crate::ui::scene::CpuRenderer::new(&f).render(&out, &mut fb.view());
            }
        }
        fb.save_ppm(&to);
    }

    #[test]
    fn closed_panel_draws_nothing_and_highlight_splits_text() {
        let f = fonts();
        let g = Geom::for_screen(SCREEN, &Panels::default());
        let l = launcher(2);
        let (it, hits) = items(&g, &l, &Anim { ext: 0.0, body_h: g.body_h(&l), sel: 0.0 }, &f, |_| None);
        assert!(it.is_empty() && hits.is_empty());
        let mut out = Vec::new();
        highlighted(&mut out, Rect::new(0, 0, 300, 20), "Firefox", &[0, 4], &f);
        let segs: Vec<(String, bool)> = out
            .iter()
            .map(|i| match i {
                Item::Text { text, color, .. } => (text.clone(), *color == N::ACCENT),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(segs, [("F".into(), true), ("ire".into(), false), ("f".into(), true), ("ox".into(), false)]);
    }
}
