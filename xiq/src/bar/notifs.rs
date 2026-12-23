//! Notification cards (Quickshell's NotificationCard): pinned flush to the
//! right screen edge with the droplet's fillets biting into it above and
//! below, a straight leading edge unrolling leftward, the free end rounding
//! as it reaches full width. Content sits at its final place and is simply
//! uncovered by the roll. Pure layout here; `app::notifs` hosts the stack.

use crate::config as N;
use crate::services::notify::{Note, ICON, IMAGE};
use crate::ui::render::fb::Rect;
use crate::ui::render::font::{Family, FontSet};
use crate::ui::render::path::Icon;
use crate::ui::scene::{Align, HAlign, Item, Style};

pub const CARD_W: u32 = 360;
/// Fillet into the screen edge (always on) — also the vertical overhang.
pub const F: u32 = 12;
/// Surface width: the card plus its fillet room at the edge.
pub const WIN_W: u32 = CARD_W + F;
pub const RADIUS: f32 = 18.0;
const PAD_V: u32 = 14;
const PAD_H: u32 = 16;
const TEXT_X: u32 = PAD_H + ICON + 10;
const SUMMARY: f32 = 13.0;
const BODY: f32 = 11.0;
const SUMMARY_H: u32 = 18;
const LINE_H: u32 = 15;
const MAX_LINES: usize = 4;
/// The action buttons' row: height, gap above it and between buttons.
const BTN_H: u32 = 26;
const BTN_GAP: u32 = 6;
const BTN_TEXT: f32 = 11.0;
/// Space between stacked cards: the two facing fillets meet on the edge.
pub const GAP: u32 = 2 * F;

/// Greedy word wrap to `width` px, at most `max` lines; the last line is
/// elided if text remains. Long words break by character.
pub fn wrap(fonts: &FontSet, text: &str, size: f32, width: u32, max: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for para in text.lines() {
        let mut cur = String::new();
        for word in para.split_whitespace() {
            let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if fonts.measure(Family::Sans, &cand, size, 0.0) <= width {
                cur = cand;
                continue;
            }
            if !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
            }
            // A word wider than the line: break it.
            let mut piece = String::new();
            for c in word.chars() {
                let next = format!("{piece}{c}");
                if fonts.measure(Family::Sans, &next, size, 0.0) > width && !piece.is_empty() {
                    lines.push(std::mem::take(&mut piece));
                    piece.push(c);
                } else {
                    piece = next;
                }
            }
            cur = piece;
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
        if lines.len() > max {
            break;
        }
    }
    if lines.len() > max {
        lines.truncate(max);
        let last = lines.pop().unwrap_or_default();
        lines.push(fonts.elide(Family::Sans, &format!("{last} \u{2026}"), size, width));
    }
    lines
}

/// A card laid out at full width: its height and content (card-relative:
/// x from the card's left edge, y from its top).
pub struct Card {
    pub h: u32,
    pub items: Vec<Item>,
    /// The action buttons (card-relative), in the order of `Note::buttons`.
    pub buttons: Vec<Rect>,
}

/// Lay out `n`; `icon` is its app icon if it has one (any square size).
pub fn layout(n: &Note, icon: Option<std::sync::Arc<Vec<u32>>>, fonts: &FontSet) -> Card {
    let has_image = n.image.is_some();
    let text_w = CARD_W - TEXT_X - PAD_H - if has_image { IMAGE + 8 } else { 0 };
    let summary = if n.summary.is_empty() { if n.app.is_empty() { "Notification".to_string() } else { n.app.clone() } } else { n.summary.clone() };
    let body = if n.body.is_empty() { Vec::new() } else { wrap(fonts, &n.body, BODY, text_w, MAX_LINES) };
    let text_h = SUMMARY_H + if body.is_empty() { 0 } else { 2 + body.len() as u32 * LINE_H };
    let row_h = text_h.max(ICON).max(if has_image { IMAGE } else { 0 });
    let labels: Vec<&str> = n.buttons().map(|(_, l)| l.as_str()).collect();
    let h = row_h + 2 * PAD_V + if labels.is_empty() { 0 } else { BTN_GAP + BTN_H };

    let mut items = Vec::new();
    let text = |r: Rect, t: &str, c, size| Item::Text {
        rect: r,
        text: fonts.elide(Family::Sans, t, size, r.w),
        color: c,
        size,
        family: Family::Sans,
        tracking: 0.0,
        halign: HAlign::Left,
        valign: Align::Center,
        clip: false,
        tag: None,
    };
    let top = PAD_V;
    let icon_r = Rect::new(PAD_H, top + (row_h - ICON) / 2, ICON, ICON);
    match icon {
        Some(px) => items.push(Item::Image { rect: icon_r, radius: 6.0, px }),
        None => items.push(Item::Icon {
            rect: Rect::new(icon_r.x + 4, icon_r.y + 4, ICON - 8, ICON - 8),
            icon: Icon::Bell,
            color: if n.critical { N::ERROR } else { N::dim() },
        }),
    }
    let sc = if n.critical { N::error_ink() } else { N::fg() };
    items.push(text(Rect::new(TEXT_X, top, text_w, SUMMARY_H), &summary, sc, SUMMARY));
    for (i, line) in body.iter().enumerate() {
        let y = top + SUMMARY_H + 2 + i as u32 * LINE_H;
        items.push(text(Rect::new(TEXT_X, y, text_w, LINE_H), line, N::dim(), BODY));
    }
    if let Some(px) = &n.image {
        let r = Rect::new(CARD_W - PAD_H - IMAGE, top + (row_h - IMAGE) / 2, IMAGE, IMAGE);
        items.push(Item::Panel { rect: r, style: Style::default().bg(N::sel_tint()).radius(6.0), tag: None });
        items.push(Item::Image { rect: r, radius: 6.0, px: px.clone() });
    }
    // The buttons share the row under the text, from the text's left edge
    // to the card's right padding, equally wide.
    let mut buttons = Vec::new();
    if !labels.is_empty() {
        let (x0, y) = (TEXT_X, top + row_h + BTN_GAP);
        let room = CARD_W - PAD_H - x0;
        let k = labels.len() as u32;
        let w = (room.saturating_sub(BTN_GAP * (k - 1)) / k).max(1);
        for (i, label) in labels.iter().enumerate() {
            let r = Rect::new(x0 + i as u32 * (w + BTN_GAP), y, w, BTN_H);
            items.push(Item::Panel { rect: r, style: Style::default().bg(N::sel_tint()).radius(8.0), tag: None });
            items.push(Item::Text {
                rect: r,
                text: fonts.elide(Family::Sans, label, BTN_TEXT, w.saturating_sub(12)),
                color: N::fg(),
                size: BTN_TEXT,
                family: Family::Sans,
                tracking: 0.0,
                halign: HAlign::Center,
                valign: Align::Center,
                clip: false,
                tag: None,
            });
            buttons.push(r);
        }
    }
    Card { h, items, buttons }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fonts() -> FontSet {
        let p = || crate::ui::render::font::Painter::new(N::MONO_FONTS[0]).unwrap();
        FontSet::new(p(), p())
    }

    #[test]
    fn wraps_words_breaks_long_ones_and_elides() {
        let f = fonts();
        let w = f.measure(Family::Sans, "aaaa bbbb", 11.0, 0.0);
        assert_eq!(wrap(&f, "aaaa bbbb cccc", 11.0, w, 4), ["aaaa bbbb", "cccc"]);
        let long = wrap(&f, "xxxxxxxxxxxxxxxxxxxxxxxx", 11.0, w, 4);
        assert!(long.len() > 1 && long.iter().all(|l| f.measure(Family::Sans, l, 11.0, 0.0) <= w));
        let many = wrap(&f, &"word ".repeat(80), 11.0, w, 4);
        assert_eq!(many.len(), 4);
        assert!(many[3].ends_with('\u{2026}'));
    }

    #[test]
    fn cards_grow_with_body_and_image() {
        let f = fonts();
        let base = Note { id: 1, app: "app".into(), summary: "Hi".into(), body: String::new(), icon: crate::services::notify::Icon::None, image: None, critical: false, timeout: -1, actions: Vec::new() };
        let small = layout(&base, None, &f);
        let body = layout(&Note { body: "a fairly long body that will surely wrap onto a second line of text here".into(), ..base.clone() }, None, &f);
        let img = layout(&Note { image: Some(std::sync::Arc::new(vec![0; (IMAGE * IMAGE) as usize])), ..base.clone() }, None, &f);
        let pairs = |a: &[&str]| a.chunks(2).map(|p| (p[0].to_string(), p[1].to_string())).collect();
        let acts = layout(&Note { actions: pairs(&["default", "Go", "allow", "Allow", "deny", "Deny", "open", "Open"]), ..base.clone() }, None, &f);
        assert!(body.h > small.h && img.h >= IMAGE + 2 * PAD_V);
        assert_eq!(acts.buttons.len(), 3, "default is the card's own click, not a button");
        assert!(acts.h >= small.h + BTN_H && small.buttons.is_empty());
        for c in [&small, &body, &img, &acts] {
            for it in &c.items {
                let b = crate::ui::scene::item_bounds(it, &f);
                assert!(b.right() <= CARD_W + 2 && b.bottom() <= c.h + 2, "{it:?}");
            }
        }
    }
}
