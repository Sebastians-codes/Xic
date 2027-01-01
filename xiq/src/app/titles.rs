//! The icons and titles of the windows a compositor shows as cards to choose
//! among (Alt+Tab and the overview on xic, which draws everything else of
//! them): one surface as wide as the monitor over the rows the titles go in. The compositor is
//! told which surface it is, and shows it over the cards and at no other
//! time. No buffers are kept while there are no cards.

use super::*;
use crate::config::Rgba;
use crate::services::compositor::{CardTitle, Cards, Style};
use crate::ui::scene::{Align, HAlign, Item};

/// Light on the dark ground the cards have whatever the theme.
const CHOSEN: Rgba = [255, 255, 255, 255];
const OTHERS: Rgba = [255, 255, 255, 170];
const ICON: u32 = 20;
const TEXT: f32 = 13.0;
const GAP: u32 = 8;
/// What a hint lies on, and how far that goes beyond the text.
const GROUND: Rgba = [0x14, 0x14, 0x1b, 0xF0];
const PILL: u32 = 24;

/// The rows the titles are in, from the first's top: top and height, in the
/// compositor's units.
fn row(cards: &Cards) -> Option<(i32, i32)> {
    let top = cards.titles.iter().map(|t| t.at[1]).min()?;
    let bottom = cards.titles.iter().map(|t| t.at[1].saturating_add(t.at[3])).max()?;
    (top >= 0 && bottom > top).then_some((top, bottom - top))
}

/// How large an icon is in a row `h` high, both in layout units: a large UI
/// scale leaves the row as high as it was.
fn icon_size(h: u32) -> u32 {
    ICON.min(h * 3 / 4)
}

/// A title in its place, with its icon if there is one: both in the middle
/// of the card, cut to its width. All in layout units, `y` from the surface's
/// top.
fn title(t: &CardTitle, icon: Option<&crate::launcher::icons::Pixels>, (x, y, w, h): (u32, u32, u32, u32), fonts: &FontSet, out: &mut Vec<Item>) {
    if t.style != Style::Card {
        return line(t, (x, y, w, h), fonts, out);
    }
    let side = icon_size(h);
    let beside = if icon.is_some() { side + GAP } else { 0 };
    let size = TEXT.min(h as f32 * 0.47);
    let name = if t.title.is_empty() { &t.app_id } else { &t.title };
    let text = fonts.elide(Family::Sans, name, size, w.saturating_sub(beside));
    let long = fonts.measure(Family::Sans, &text, size, 0.0).min(w.saturating_sub(beside));
    let x = x + w.saturating_sub(beside + long) / 2;
    if let Some(px) = icon {
        out.push(Item::Image { rect: Rect::new(x, y + h.saturating_sub(side) / 2, side, side), radius: 0.0, px: px.clone() });
    }
    out.push(Item::Text {
        rect: Rect::new(x + beside, y, long, h),
        text,
        color: if t.chosen { CHOSEN } else { OTHERS },
        size,
        family: Family::Sans,
        tracking: 0.0,
        halign: HAlign::Left,
        valign: Align::Center,
        clip: false,
        tag: None,
    });
}

/// The question what to share, once the app that asks is known by `name`.
fn shared_with(question: CardTitle, name: &str) -> CardTitle {
    CardTitle { title: format!("What do you want to share with {name}?"), ..question }
}

/// A line of text that is no window's, in its place.
fn line(t: &CardTitle, (x, y, w, h): (u32, u32, u32, u32), fonts: &FontSet, out: &mut Vec<Item>) {
    let (size, color) = match t.style {
        Style::Question => (22.0, CHOSEN),
        Style::Heading => (13.0, OTHERS),
        _ => (14.0, CHOSEN),
    };
    let size = f32::min(size, h as f32 * 0.6);
    let text = fonts.elide(Family::Sans, &t.title, size, w);
    let long = fonts.measure(Family::Sans, &text, size, 0.0).min(w);
    let mut x = x;
    if t.style == Style::Hint {
        x += (w - long) / 2;
        let room = PILL.min(x);
        let mut pill = crate::ui::scene::Style::default().radius(h as f32 / 2.0);
        pill.bg = Some(GROUND);
        out.push(Item::Panel { rect: Rect::new(x - room, y, long + 2 * room, h), style: pill, tag: None });
    }
    out.push(Item::Text {
        rect: Rect::new(x, y, long + 1, h),
        text,
        color,
        size,
        family: Family::Sans,
        tracking: 0.0,
        halign: HAlign::Left,
        valign: Align::Center,
        clip: false,
        tag: None,
    });
}

impl AppState {
    /// The compositor's cards are now these.
    pub(super) fn set_cards(&mut self, cards: Cards) {
        if self.cards != cards {
            self.cards = cards;
            self.dirty_titles();
        }
    }

    pub(super) fn dirty_titles(&mut self) {
        for o in &mut self.outs {
            let shown = (!o.gone && o.name == self.cards.output) || o.drop(Kind::Titles).surf.conf.is_some();
            if shown {
                o.drop_mut(Kind::Titles).surf.change = Change::Full;
            }
        }
    }

    /// The titles' icons, at the pixels they fill.
    fn title_icons(&mut self, px: u32) -> Vec<Option<crate::launcher::icons::Pixels>> {
        let titles = std::mem::take(&mut self.cards.titles);
        self.dock_apps();
        let (apps, icons) = (&self.dock_apps, &mut self.icons);
        let icon = |t: &CardTitle| {
            if t.app_id.is_empty() || t.style != Style::Card {
                return None;
            }
            let app = crate::launcher::match_app(apps, &t.app_id);
            let name = app.map_or(t.app_id.as_str(), |k| apps[k].icon.as_str());
            icons.as_mut().and_then(|ic| ic.get_px(name, px))
        };
        let found = titles.iter().map(icon).collect();
        self.cards.titles = titles;
        found
    }

    /// The question what to share, with the name of the app that asks if its id
    /// is one we know.
    fn asked_by(&mut self) -> Option<CardTitle> {
        let of = |t: &&CardTitle| t.style == Style::Question && !t.app_id.is_empty();
        let question = self.cards.titles.iter().find(of)?.clone();
        let apps = self.dock_apps();
        let app = crate::launcher::match_app(apps, &question.app_id)?;
        Some(shared_with(question, &apps[app].name))
    }

    /// The surface of monitor `i`'s titles, made if there is none, over the
    /// row `(top, height)`.
    fn place_titles(&mut self, i: usize, (top, high): (i32, i32), qh: &QueueHandle<AppState>) {
        let (Some(comp), Some(shell)) = (self.comp.as_ref(), self.layer_shell.as_ref()) else { return };
        let output = self.outs[i].output.clone();
        let d = self.outs[i].drop_mut(Kind::Titles);
        if d.surf.surface.is_none() {
            let id = sid(i, Kind::Titles);
            let surface = comp.create_surface(qh, id);
            let layer = shell.get_layer_surface(&surface, Some(&output), Layer::Overlay, "xiq-titles".into(), qh, id);
            surface.set_buffer_scale(1);
            if let Some(b) = &self.backend {
                b.titles_on(&surface);
            }
            (d.surf.surface, d.surf.layer, d.pos) = (Some(surface), Some(layer), None);
        }
        // A mapped one is not resized: it is mapped anew.
        if d.drawn_h.is_some() && d.pos.is_some_and(|p| p.1 != high) {
            d.drawn_h = None;
            d.surf.unmap();
            d.pos = None;
        }
        // Again after an unmap, which forgets it all.
        if d.pos != Some((top, high)) {
            if let (Some(layer), Some(surface)) = (&d.surf.layer, &d.surf.surface) {
                layer.set_layer(Layer::Overlay);
                layer.set_anchor(Anchor::Top | Anchor::Left | Anchor::Right);
                layer.set_exclusive_zone(-1);
                layer.set_keyboard_interactivity(KeyboardInteractivity::None);
                layer.set_size(0, high as u32);
                layer.set_margin(top, 0, 0, 0);
                if d.drawn_h.is_none() {
                    surface.commit();
                    d.surf.awaiting_conf = d.surf.conf.is_none();
                }
            }
            d.pos = Some((top, high));
            d.surf.prev_items.clear();
        }
    }

    pub(super) fn render_titles(&mut self, i: usize, qh: &QueueHandle<AppState>) {
        let here = !self.outs[i].gone && self.outs[i].name == self.cards.output;
        let Some(row) = row(&self.cards).filter(|_| here) else {
            let d = self.outs[i].drop_mut(Kind::Titles);
            if d.drawn_h.take().is_some() {
                d.surf.unmap();
                d.pos = None;
            }
            d.surf.change = Change::Nothing;
            return;
        };
        self.place_titles(i, row, qh);
        if self.outs[i].drop_mut(Kind::Titles).surf.request_map() {
            return;
        }
        let s = self.outs[i].ui_scale();
        let units = |v: i32| (v.max(0) as f32 / s).round() as u32;
        // One title is as high as another.
        let high = self.cards.titles.iter().find(|t| t.style == Style::Card).map_or(0, |t| units(t.at[3]));
        let icons = self.title_icons(up(icon_size(high), s));
        let asked = self.asked_by();
        let AppState { fonts, outs, shm, comp, cards, .. } = self;
        let (Some(fonts), Some(shm), Some(comp)) = (fonts.as_ref(), shm.as_ref(), comp.as_ref()) else { return };
        let mut items = Vec::new();
        for (t, icon) in cards.titles.iter().zip(&icons) {
            let at = (units(t.at[0]), units(t.at[1] - row.0), units(t.at[2]), units(t.at[3]));
            let t = asked.as_ref().filter(|a| a.at == t.at).unwrap_or(t);
            title(t, icon.as_ref(), at, fonts, &mut items);
        }
        let d = outs[i].drop_mut(Kind::Titles);
        let changed = crate::ui::scene::damage(&d.surf.prev_items, &items, fonts);
        if changed.is_none() && d.drawn_h.is_some() && !d.surf.prev_items.is_empty() {
            d.surf.change = Change::Nothing;
            return;
        }
        // (No input region: a click is the card's.)
        let changed = changed.filter(|_| !d.surf.prev_items.is_empty());
        let committed = d.surf.present(shm, comp, qh, sid(i, Kind::Titles), Vec::new(), changed, |b, clip| {
            b.clipped(clip).fill(0);
            crate::ui::scene::CpuRenderer::new(fonts).render(&items, &mut b.clipped(clip));
        });
        if committed {
            d.drawn_h = Some(units(row.1));
            d.surf.prev_items = items;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(title: &str, at: [i32; 4], chosen: bool) -> CardTitle {
        CardTitle { title: title.into(), app_id: "foot".into(), at, chosen, style: Style::Card }
    }

    /// Where the parts of a title 100 wide at 50 are, and its text.
    fn laid(t: &CardTitle, icon: bool) -> (Vec<Rect>, String) {
        let fonts = crate::ui::scene::test_fonts();
        let px = std::sync::Arc::new(vec![0u32; 400]);
        let mut out = Vec::new();
        title(t, icon.then_some(&px), (50, 0, 100, 28), &fonts, &mut out);
        let mut said = String::new();
        let rects = out.iter().map(|i| match i {
            Item::Image { rect, .. } => *rect,
            Item::Text { rect, text, .. } => {
                said = text.clone();
                *rect
            }
            _ => panic!("an icon and a text alone"),
        });
        (rects.collect(), said)
    }

    #[test]
    fn a_long_title_is_cut_to_its_card_and_a_short_one_is_in_its_middle() {
        let long = card("a title much longer than any card is wide", [50, 0, 100, 28], false);
        for icon in [true, false] {
            let (rects, said) = laid(&long, icon);
            assert!(said.ends_with('…'), "{said}");
            assert!(rects.iter().all(|r| r.x >= 50 && r.right() <= 150), "{rects:?}");
        }
        let (rects, said) = laid(&card("ab", [50, 0, 100, 28], true), true);
        assert_eq!(said, "ab");
        let (left, right) = (rects[0].x - 50, 150 - rects[1].right());
        assert!(left > 10 && left.abs_diff(right) <= 1, "{rects:?}");
        assert!(rects[0].right() < rects[1].x);
    }

    #[test]
    fn a_window_without_a_title_goes_by_its_app() {
        assert_eq!(laid(&card("", [50, 0, 100, 28], false), true).1, "foot");
    }

    #[test]
    fn the_row_holds_every_title_and_there_is_none_without_cards() {
        let mut cards = Cards { output: "nested".into(), titles: vec![card("a", [10, 300, 80, 28], true), card("b", [100, 300, 80, 28], false)] };
        assert_eq!(row(&cards), Some((300, 28)));
        cards.titles[0].at = [10, 300, 80, 0];
        cards.titles.truncate(1);
        assert_eq!(row(&cards), None, "no height");
        assert_eq!(row(&Cards::default()), None);
    }

    #[test]
    fn titles_of_several_rows_each_stand_in_their_own() {
        let cards = Cards { output: "nested".into(), titles: vec![card("a", [10, 100, 80, 28], false), card("b", [10, 400, 80, 28], false)] };
        assert_eq!(row(&cards), Some((100, 328)));
        let fonts = crate::ui::scene::test_fonts();
        let mut out = Vec::new();
        title(&cards.titles[1], None, (10, 300, 80, 28), &fonts, &mut out);
        assert!(matches!(&out[..], [Item::Text { rect, .. }] if rect.y == 300 && rect.h == 28));
    }

    #[test]
    fn a_large_ui_scale_keeps_the_icon_in_the_row() {
        assert_eq!(icon_size(28), 20);
        assert!(icon_size(12) < 12);
    }

    #[test]
    fn the_question_what_to_share_names_the_app_where_it_was() {
        let asked = CardTitle { style: Style::Question, ..card("What do you want to share?", [9, 8, 400, 44], true) };
        let named = shared_with(asked.clone(), "Discord");
        assert_eq!(named.title, "What do you want to share with Discord?");
        assert_eq!((named.at, named.style), (asked.at, asked.style));
    }

    #[test]
    fn a_question_is_to_the_left_and_a_hint_on_a_pill_in_the_middle() {
        let fonts = crate::ui::scene::test_fonts();
        let laid = |style| {
            let mut out = Vec::new();
            title(&CardTitle { style, ..card("What?", [0, 0, 400, 44], true) }, None, (50, 0, 400, 44), &fonts, &mut out);
            out
        };
        assert!(matches!(&laid(Style::Question)[..], [Item::Text { rect, .. }] if rect.x == 50));
        let hint = laid(Style::Hint);
        let [Item::Panel { rect: pill, .. }, Item::Text { rect, .. }] = &hint[..] else { panic!("{hint:?}") };
        assert!(pill.x < rect.x && pill.right() >= rect.right() + 20);
        assert!((pill.x - 50).abs_diff(450 - pill.right()) <= 2, "{pill:?}");
    }
}
