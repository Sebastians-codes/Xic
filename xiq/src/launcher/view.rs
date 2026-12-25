//! The launcher panel: geometry and display list (pure; `app` presents it).
//!
//! A bar-wide droplet attached to the screen's *bottom* edge — the bar's
//! shape upside down, with the same flared curves into the edge — that
//! unrolls upward (Launcher.qml). Its height follows the result count
//! (eased), up to `MAX_ROWS` rows; content sits at its final position and
//! is revealed bottom-first by the climbing edge.
//!
//! Over the QML version: the characters your query matched are drawn in the
//! accent colour, there's a real text cursor, and a long query scrolls to
//! keep its end visible.

use super::{Action, Launcher, Mode, MAX_ROWS};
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
/// One of xiq's own symbols, on a tile as large as an icon.
const SYMBOL: u32 = 14;
const QUERY_SIZE: f32 = 14.0;
const TITLE_SIZE: f32 = 13.0;
const SUB_SIZE: f32 = 11.0;
const PLACEHOLDER: &str = "Search apps, windows, !run, /files…";
/// Surface + body placement for one output.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geom {
    /// Surface size: the bar's window width; tall enough for `MAX_ROWS`.
    pub w: u32,
    pub h: u32,
    /// Body (the visible panel) x and width — the bar's own width.
    pub body_x: u32,
    pub body_w: u32,
    /// Concave flare into the screen edge (the bar's `sideF`).
    pub side_f: u32,
}

impl Geom {
    pub fn for_screen(screen_w: u32) -> Self {
        let g = crate::bar::notch::Geom::for_screen(screen_w);
        let body_x = g.side_f + N::SHADOW_PAD;
        // (Shadows on: room above the tallest panel for its shadow — the
        // panel rises from the bottom, so this only adds space on top.)
        let shadow = if N::shadows() { crate::ui::render::deco::SHADOW_MARGIN } else { 0 };
        Self { w: g.win_w, h: body_h(MAX_ROWS) as u32 + shadow, body_x, body_w: g.bar_w, side_f: g.side_f }
    }
}

/// Panel height for `rows` results (the panel hugs the list).
pub fn body_h(rows: usize) -> f32 {
    (PAD_V * 2 + SEARCH_H + GAP + MODE_H + GAP + rows.min(MAX_ROWS) as u32 * ROW_H) as f32
}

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
    /// Unrolled height in whole pixels.
    pub fn ext_h(&self) -> u32 {
        (self.body_h * self.ext.clamp(0.0, 1.0)).round() as u32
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
    let ext_h = a.ext_h();
    if ext_h == 0 {
        return (out, hits);
    }
    out.push(Item::Rise {
        x: g.body_x as f32,
        bottom: g.h as f32,
        w: g.body_w as f32,
        ext: ext_h as f32,
        fillet: g.side_f as f32,
        radius: N::WIN_R as f32,
        color: N::bar_bg(),
    });

    // Content at its final position for the current body height.
    let top = g.h.saturating_sub(a.body_h.round() as u32);
    let cx = g.body_x + N::PAD_H;
    let cw = g.body_w.saturating_sub(2 * N::PAD_H);

    // Search field, query, caret.
    let field = Rect::new(cx, top + PAD_V, cw, SEARCH_H);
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
    let visible = l.rows.iter().enumerate().skip(l.scroll).take(MAX_ROWS);
    // Selection highlight, eased between rows; clamped to the visible list.
    if !l.rows.is_empty() {
        let s = (a.sel - l.scroll as f32).clamp(0.0, (MAX_ROWS - 1) as f32);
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
        if let Action::Xiq(i) = row.action {
            // On a tile, as strong as the logos around it.
            let inset = (ICON - SYMBOL) / 2;
            out.push(Item::Panel { rect: at, style: Style::default().bg(N::accent()).radius(6.0), tag: None });
            out.push(Item::Icon { rect: Rect::new(at.x + inset, at.y + inset, SYMBOL, SYMBOL), icon: N::ACTIONS[i].icon, color: N::on_accent() });
        } else if let Some(px) = icon(&row.icon) {
            out.push(Item::Image { rect: at, radius: 0.0, px });
        }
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

/// Draw the launcher's content (its panel and rows), confined to what has
/// risen (`ext_h`) — over whatever is already drawn (clear it first).
pub fn draw_content(b: &mut Buf, items: &[Item], g: &Geom, ext_h: u32, clip: Rect, fonts: &FontSet) {
    let visible_top = g.h.saturating_sub(ext_h);
    let r = Rect::intersect(clip, Rect::new(0, visible_top, g.w, ext_h));
    if r.w == 0 || r.h == 0 {
        return;
    }
    crate::ui::scene::CpuRenderer::new(fonts).render(items, &mut b.clipped(r));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::Row;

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

    #[test]
    fn geometry_matches_the_bar_and_hugs_results() {
        let g = Geom::for_screen(1920);
        assert_eq!((g.w, g.body_x, g.body_w, g.side_f), (1094, 22, 1050, 12));
        assert_eq!(g.h, 14 * 2 + 40 + 6 + 18 + 6 + 12 * 36);
        assert!(body_h(3) < body_h(12) && body_h(40) == body_h(12), "grows with results, capped");
    }

    #[test]
    fn rows_become_hit_targets_and_scroll() {
        let f = fonts();
        let g = Geom::for_screen(1920);
        let mut l = launcher(30);
        let a = Anim { ext: 1.0, body_h: body_h(30), sel: 0.0 };
        let (_, hits) = items(&g, &l, &a, &f, |_| None);
        assert_eq!(hits.len(), MAX_ROWS, "only visible rows");
        assert_eq!(hits[0].target, Target::LauncherRow(0));
        l.scroll = 5;
        let (_, hits) = items(&g, &l, &a, &f, |_| None);
        assert_eq!(hits[0].target, Target::LauncherRow(5));
    }

    /// They stand among apps, which all have one.
    #[test]
    fn everything_of_xiqs_own_has_an_icon_of_its_own() {
        let f = fonts();
        let g = Geom::for_screen(1920);
        let mut l = launcher(0);
        l.rows = (0..N::ACTIONS.len())
            .map(|i| Row { title: "x".into(), sub: "sub".into(), icon: String::new(), hl: Vec::new(), action: Action::Xiq(i) })
            .collect();
        let a = Anim { ext: 1.0, body_h: body_h(l.rows.len()), sel: 0.0 };
        let (out, hits) = items(&g, &l, &a, &f, |_| None);
        let icons: Vec<_> = out
            .iter()
            .filter_map(|i| match i {
                Item::Icon { rect, icon, .. } => Some((*rect, *icon)),
                _ => None,
            })
            .collect();
        assert_eq!(icons.len(), N::ACTIONS.len());
        for (k, ((r, icon), hit)) in icons.iter().zip(&hits).enumerate() {
            assert!(Rect::intersect(*r, hit.area) == *r, "{r:?} is not in its row");
            assert!(icons[..k].iter().all(|i| i.1 != *icon), "{icon:?} stands for two");
        }
    }

    /// `XIQ_PREVIEW=/x.ppm cargo test launcher_preview -- --ignored`
    #[test]
    #[ignore]
    fn launcher_preview() {
        let Ok(to) = std::env::var("XIQ_PREVIEW") else { return };
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        let f = FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS));
        let g = Geom::for_screen(1920);
        let mut l = launcher(0);
        l.rows = N::ACTIONS
            .iter()
            .enumerate()
            .map(|(i, a)| Row { title: a.name.into(), sub: a.sub.into(), icon: String::new(), hl: Vec::new(), action: Action::Xiq(i) })
            .collect();
        let a = Anim { ext: 1.0, body_h: body_h(l.rows.len()), sel: 1.0 };
        let (out, _) = items(&g, &l, &a, &f, |_| None);
        let mut px = vec![0u32; (g.w * g.h) as usize];
        draw_content(&mut Buf::new(&mut px, g.w, g.h, g.w), &out, &g, g.h, Rect::new(0, 0, g.w, g.h), &f);
        let mut ppm = format!("P6 {} {} 255\n", g.w, g.h).into_bytes();
        ppm.extend(px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
        std::fs::write(to, ppm).unwrap();
    }

    #[test]
    fn closed_panel_draws_nothing_and_highlight_splits_text() {
        let f = fonts();
        let g = Geom::for_screen(1920);
        let l = launcher(2);
        let (it, hits) = items(&g, &l, &Anim { ext: 0.0, body_h: body_h(2), sel: 0.0 }, &f, |_| None);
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
