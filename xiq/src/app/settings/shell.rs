//! The panel around the pages: the field to look for a setting in, the pages by
//! what they are about, and the title of the one that is shown, with the
//! monitors where it is about one of them.

use super::*;

/// A laid-out panel: the display list, its pointer targets, where the
/// page's items start (the fixed chrome ends — they draw clipped to the
/// viewport), the page content's full height, and the scroll applied.
pub struct Drawn {
    pub items: Vec<Item>,
    pub hits: Vec<Hit>,
    pub page_start: usize,
    pub content_h: u32,
    pub scroll: u32,
}

/// The panel's height: the same on every page, so switching pages never
/// resizes it, and no more than the screen has.
pub fn height(v: &View) -> u32 {
    if v.room == 0 { H } else { H.min(v.room.saturating_sub(2 * SCREEN_GAP)).max(320) }
}

/// The page's content box: right of the sidebar, under the title, inside
/// the panel's padding. Rows scroll within it; it never moves.
pub(super) fn viewport(v: &View) -> Rect {
    Rect::new(SIDE_W, PAD + TITLE_H, W - SIDE_W, height(v) - 2 * PAD - TITLE_H)
}

/// The rows of a page (or what is found), scrolled by `scroll`.
pub(super) fn page<'a>(v: &'a View, p: u8, hover: Option<Target>, with: (&'a FontSet, &'a SetAnim), scroll: u32) -> Page {
    let mut c = Ctx::new(v, p, hover, with, viewport(v), scroll);
    match v.mons.get(v.sel) {
        _ if p == PAGE_FOUND => find::layout(&mut c, v),
        Some(m) => (PAGES[p as usize].mods.layout)(&mut c, v, m),
        None => {}
    }
    let h = c.end();
    Page { items: c.items, hits: c.hits, names: c.names, h, open: c.open }
}

pub(super) struct Page {
    pub items: Vec<Item>,
    pub hits: Vec<Hit>,
    pub names: Vec<Name>,
    pub h: u32,
    /// From where to where something is open on it.
    pub open: Option<(u32, u32)>,
}

/// The sidebar: the search, then the pages under what they are about.
fn side(v: &View, h: u32, hover: Option<Target>, (fonts, anim): (&FontSet, &SetAnim), items: &mut Vec<Item>, hits: &mut Vec<Hit>) {
    let panel = |rect, bg, radius| Item::Panel { rect, style: Style::default().bg(bg).radius(radius), tag: None };
    let under = N::hover_tint();
    items.push(panel(Rect::new(0, 0, SIDE_W, h), under, 20.0));
    let (x, w) = (SIDE_PAD, SIDE_W - 2 * SIDE_PAD);

    let field = Rect::new(x, 20, w, 34);
    let t = Act::Find.target();
    items.push(panel(field, if v.find.on || hover == Some(t) { N::sel_tint() } else { N::track() }, 17.0));
    items.push(Item::Icon { rect: Rect::new(field.x + 12, field.y + 10, 14, 14), icon: Icon::Search, color: N::small_on(&[under]) });
    let (said, ink) = if v.find.text.is_empty() { ("Find a setting", N::small_on(&[under])) } else { (v.find.text.as_str(), N::fg()) };
    let line = Rect::new(field.x + 34, field.y, field.w - 46, field.h);
    items.push(rows::text(fonts, line, said, ink, 13.0, 0.0, HAlign::Left));
    if v.find.on {
        let at = if v.find.text.is_empty() { 0 } else { fonts.measure(Family::Sans, &v.find.text, 13.0, 0.0).min(line.w) };
        items.push(panel(Rect::new(line.x + at, field.y + 9, 2, 16), N::accent(), 1.0));
    }
    hits.push(Hit { area: field, track: field, target: t });

    let mut topics: Vec<(&str, Vec<u8>)> = Vec::new();
    for p in pages(v.compositor()) {
        let topic = PAGES[p as usize].topic;
        match topics.last_mut() {
            Some((of, pages)) if *of == topic => pages.push(p),
            _ => topics.push((topic, vec![p])),
        }
    }
    // (As high as they like, but all of them are to fit.)
    let (heads, rows) = (topics.len() as u32 * SIDE_HEAD, topics.iter().map(|(_, pages)| pages.len() as u32).sum::<u32>());
    let mut y = field.bottom() + 6;
    let row_h = ((h - y - heads - PAD) / rows.max(1)).min(SIDE_ROW);
    for (name, pages) in topics {
        items.push(rows::text(fonts, Rect::new(x + 12, y + 8, w - 12, SIDE_HEAD - 8), &name.to_uppercase(), N::small_on(&[under]), 11.0, 1.5, HAlign::Left));
        y += SIDE_HEAD;
        for p in pages {
            let sheet = &PAGES[p as usize];
            let (r, t) = (Rect::new(x, y, w, row_h - 2), Act::Nav(v.sel as u8, p).target());
            let on = p == v.page && !v.find.on;
            let f = anim.get(key_switch(t), on as u8 as f32);
            let bg = mix(if hover == Some(t) { N::hover_tint() } else { [0, 0, 0, 0] }, N::sel_tint(), f);
            if bg[3] > 0 {
                items.push(panel(r, bg, 10.0));
            }
            let plain = N::small_on(&[under]);
            // Told apart by colour, where there is more than one.
            let least = if N::accents::several() { 0.7 } else { 0.0 };
            let ink = mix(plain, N::small_fg_on(&[under, bg]), f.max((hover == Some(t)) as u8 as f32));
            items.push(Item::Icon { rect: Rect::new(r.x + 12, r.y + (r.h - 16) / 2, 16, 16), icon: sheet.icon, color: mix(plain, sheet.ink(), least + (1.0 - least) * f) });
            items.push(rows::text(fonts, Rect::new(r.x + 40, r.y, r.w - 46, r.h), sheet.name, ink, 14.0, 0.0, HAlign::Left));
            hits.push(Hit { area: r, track: r, target: t });
            y += row_h;
        }
    }
}

/// Display list + pointer targets, the page's rows scrolled by `scroll`
/// (clamped to the content).
pub fn layout(v: &View, hover: Option<Target>, fonts: &FontSet, anim: &SetAnim, scroll: u32) -> Drawn {
    let (h, vp) = (height(v), viewport(v));
    let mut items = vec![Item::Panel { rect: Rect::new(0, 0, W, h), style: Style::default().bg(N::menu_bg()).radius(20.0), tag: None }];
    let mut hits = Vec::new();
    side(v, h, hover, (fonts, anim), &mut items, &mut hits);

    // ---- the page's title, and the way out of here.
    let shown = if v.find.on && !v.find.text.trim().is_empty() { PAGE_FOUND } else { v.page };
    let (x0, x1) = (SIDE_W + PAD, W - PAD);
    let title = if shown == PAGE_FOUND { "Found" } else { PAGES[shown as usize].name };
    items.push(rows::text(fonts, Rect::new(x0 + 4, PAD, 300, TITLE_H - 14), title, N::fg(), 20.0, 0.0, HAlign::Left));
    let (out, t) = (Rect::new(x1 - 32, PAD + 1, 32, 32), Act::Close.target());
    let bg = if hover == Some(t) { N::sel_tint() } else { N::hover_tint() };
    items.push(Item::Panel { rect: out, style: Style::default().bg(bg).radius(16.0), tag: None });
    items.push(Item::Icon { rect: Rect::new(out.x + 10, out.y + 10, 12, 12), icon: Icon::Cross, color: N::fg() });
    hits.push(Hit { area: out, track: out, target: t });
    let mut free = out.x - 14;
    if let Some(keys) = keys_page(v.compositor()) {
        let (r, t) = (Rect { x: out.x - 8 - out.w, ..out }, Act::Keys.target());
        let bg = if hover == Some(t) || shown == keys { N::sel_tint() } else { N::hover_tint() };
        items.push(Item::Panel { rect: r, style: Style::default().bg(bg).radius(16.0), tag: None });
        items.push(rows::text(fonts, r, "?", N::fg(), 16.0, 0.0, HAlign::Center));
        hits.push(Hit { area: r, track: r, target: t });
        free = r.x - 14;
    }
    if shown != PAGE_FOUND && PAGES[shown as usize].of_one && v.mons.len() > 1 {
        let names: Vec<&str> = v.mons.iter().map(|m| m.called.as_str()).collect();
        let mut c = Ctx::new(v, shown, hover, (fonts, anim), Rect::new(SIDE_W, 0, W - SIDE_W, h), 0);
        (c.x1, c.items) = (free, Vec::new());
        // (Where it is drawn on the row is the page's own idea of one.)
        let y = (PAD + TITLE_H - 14) as i32 / 2 + PAD as i32 / 2 - ROW_I / 2;
        c.choice(y, &names, Some(v.sel), &|k| Act::Tab(k as u8));
        items.extend(c.items);
        hits.extend(c.hits);
    }

    // ---- its rows.
    let page_start = items.len();
    let whole = page(v, shown, hover, (fonts, anim), 0);
    let content_h = whole.h;
    let scroll = scroll.min(content_h.saturating_sub(vp.h));
    let shown = if scroll == 0 { whole } else { page(v, shown, hover, (fonts, anim), scroll) };
    items.extend(shown.items);
    hits.extend(shown.hits);
    if content_h > vp.h {
        // How much there is, and which part of it shows.
        let (whole, seen) = (content_h as f32, vp.h as f32);
        let (y, h) = (vp.y + (scroll as f32 / whole * seen) as u32, (seen * seen / whole) as u32);
        items.push(Item::Panel { rect: Rect::new(W - 13, y, 4, h), style: Style::default().bg(N::track()).radius(2.0), tag: None });
    }
    Drawn { items, hits, page_start, content_h, scroll }
}
