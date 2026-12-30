//! What a page draws its rows with: groups of them on cards, each row a name at
//! the left and what changes it at the right. A name gets the room beside its
//! controls, whatever they are; and all names are told, for the search
//! ([`find`]).

use super::*;

/// What a page draws with. `y` is the next row's top with the scroll applied
/// (it may sit above the viewport); the helpers clip every rect to the
/// viewport, so scrolled-away rows draw nothing and receive no presses.
pub(in crate::app) struct Ctx<'a> {
    pub items: Vec<Item>,
    pub hits: Vec<Hit>,
    pub names: Vec<Name>,
    pub hover: Option<Target>,
    pub anim: &'a SetAnim,
    pub fonts: &'a FontSet,
    /// The page's content box (fixed while the rows scroll inside it).
    pub vp: Rect,
    pub x0: u32,
    pub x1: u32,
    pub y: i32,
    pub scroll: u32,
    /// The page that is drawn, and the row on it that lights up.
    pub page: u8,
    flash: Option<&'a str>,
    /// The page's first row, scrolled.
    first: i32,
    /// From where to where the page has something open, not scrolled.
    pub open: Option<(u32, u32)>,
    group: String,
    /// The card that is open: its top, and where its rows' items begin.
    top: i32,
    from: usize,
    labels: Vec<(i32, String, String)>,
    /// The controls on it: their left ends, tops and heights.
    controls: Vec<(u32, i32, u32)>,
}

impl<'a> Ctx<'a> {
    pub fn new(v: &'a View, page: u8, hover: Option<Target>, (fonts, anim): (&'a FontSet, &'a SetAnim), vp: Rect, scroll: u32) -> Self {
        let first = vp.y as i32 - scroll as i32;
        let mut c = Self {
            items: Vec::new(),
            hits: Vec::new(),
            names: Vec::new(),
            hover,
            anim,
            fonts,
            vp,
            x0: X0,
            x1: X1,
            y: first,
            scroll,
            page,
            flash: v.find.flash.as_deref(),
            first,
            open: None,
            group: String::new(),
            top: 0,
            from: 0,
            labels: Vec::new(),
            controls: Vec::new(),
        };
        c.open();
        c
    }

    fn open(&mut self) {
        (self.top, self.from) = (self.y, self.items.len());
        self.y += CARD_PAD;
    }

    /// Puts the card under its rows, and their names beside their controls.
    pub fn close(&mut self) {
        let (labels, controls) = (std::mem::take(&mut self.labels), std::mem::take(&mut self.controls));
        if self.y <= self.top + CARD_PAD {
            self.y = self.top;
            return;
        }
        self.y += CARD_PAD;
        let rows = self.items.split_off(self.from);
        let plain = |rect, bg, radius| Item::Panel { rect, style: Style::default().bg(bg).radius(radius), tag: None };
        if let Some(r) = self.vr(X0 - CARD_X, self.top, X1 - X0 + 2 * CARD_X, (self.y - self.top) as u32) {
            self.items.push(plain(r, N::hover_tint(), 14.0));
        }
        for (y, name, sub) in labels {
            if let Some(r) = self.vr(self.x0, y, self.x1 - self.x0, 1).filter(|_| y > self.top + CARD_PAD) {
                self.items.push(plain(r, N::track(), 0.0));
            }
            let lit = self.lit(&name);
            if let Some(r) = self.vr(X0 - CARD_X + 4, y, X1 - X0 + 2 * CARD_X - 8, ROW_H).filter(|_| lit > 0.0) {
                let [red, green, blue, _] = N::accent();
                self.items.push(plain(r, [red, green, blue, (lit * 90.0) as u8], 10.0));
            }
            let beside = |(x, top, h): &(u32, i32, u32)| (*x > self.x0 && *top < y + ROW_I && top + *h as i32 > y).then_some(*x);
            let w = controls.iter().filter_map(beside).min().map_or(self.x1, |x| x.saturating_sub(14)).saturating_sub(self.x0);
            let (high, low) = if sub.is_empty() { (ROW_H, 0) } else { (ROW_H / 2 + 5, ROW_H / 2 - 5) };
            if let Some(r) = self.vr(self.x0, y, w, high) {
                self.text(r, &name, N::fg(), 14.0, 0.0, HAlign::Left);
            }
            if let Some(r) = self.vr(self.x0, y + high as i32 - 3, w, low).filter(|_| low > 0) {
                self.text(r, &sub, N::dim(), 12.0, 0.0, HAlign::Left);
            }
        }
        self.items.extend(rows);
    }

    /// The rows from here on belong together, on a card of their own.
    pub fn group(&mut self, name: &str) {
        self.close();
        if self.y > self.first {
            self.y += GROUP_GAP;
        }
        self.group = name.to_string();
        if let Some(r) = self.vr(self.x0, self.y, 300, GROUP_H) {
            self.text(r, &name.to_uppercase(), N::small_on(&[]), 11.0, 1.5, HAlign::Left);
        }
        self.y += GROUP_H as i32;
        self.open();
    }

    /// How much the row of that name lights up, as it was gone to.
    pub fn lit(&self, name: &str) -> f32 {
        if self.flash == Some(name) { self.anim.peek(KEY_FLASH).unwrap_or(0.0) } else { 0.0 }
    }

    /// What is open is `h` high from `y` on: it is to be seen whole.
    pub fn open_at(&mut self, y: i32, h: u32) {
        let top = (y - self.first).max(0) as u32;
        self.open = Some((top, top + h));
    }

    /// All down to there the page drew itself: no card goes under it.
    pub fn drawn_to(&mut self, end: i32) {
        (self.y, self.top, self.from) = (end, end, self.items.len());
    }

    /// The end of the page: how high all of it is.
    pub fn end(&mut self) -> u32 {
        self.close();
        (self.y - self.first).max(0) as u32
    }

    /// A row's rect, skipped when fully outside the viewport. Partially
    /// visible rows keep their natural geometry (the render clips them to
    /// the viewport); only the top clamps at 0, where a scrolled row's
    /// coordinates would go negative. (An item taller than the viewport's
    /// top offset, scrolled past the top, keeps its clamped rect's centre:
    /// a tall canvas should clip its own geometry.)
    pub fn vr(&self, x: u32, y: i32, w: u32, h: u32) -> Option<Rect> {
        let bottom = y + h as i32;
        if bottom <= self.vp.y as i32 || y >= self.vp.bottom() as i32 {
            return None;
        }
        let y = y.max(0) as u32;
        Some(Rect::new(x, y, w, (bottom - y as i32) as u32))
    }

    /// A pointer target: the visible part of its rect (presses can't land
    /// on a scrolled-away sliver).
    pub fn hr(&self, r: Rect) -> Rect {
        let y = r.y.max(self.vp.y);
        let bottom = r.bottom().min(self.vp.bottom());
        Rect::new(r.x, y, r.w, bottom.saturating_sub(y))
    }

    pub fn hit(&mut self, r: Rect, target: Target) {
        let area = self.hr(r);
        self.hits.push(Hit { area, track: area, target });
    }

    /// Something on the row that its name is to stay clear of.
    pub fn beside(&mut self, x: u32, y: i32, h: u32) {
        self.controls.push((x, y, h));
    }

    /// A control's vertical centre within its row.
    pub fn mid(&self, y: i32) -> i32 {
        y + (ROW_H as i32 - SEG_H as i32) / 2
    }

    pub fn text(&mut self, r: Rect, t: &str, col: [u8; 4], size: f32, tracking: f32, halign: HAlign) {
        self.items.push(text(self.fonts, r, t, col, size, tracking, halign));
    }

    /// Segmented control: labels in equal cells, the chosen one in accent.
    pub fn seg(&mut self, x: u32, y: i32, cell: u32, labels: &[String], on: Option<usize>, act: &dyn Fn(usize) -> Act) {
        self.beside(x, y, SEG_H);
        let Some(r0) = self.vr(x, y, cell * labels.len() as u32, SEG_H) else { return };
        self.items.push(Item::Panel { rect: r0, style: Style::default().bg(N::track()).radius((SEG_H / 2) as f32), tag: None });
        // The highlight slides from the old choice to the new (keyed by the
        // row's action kind and its unscrolled place), the labels' colours
        // cross-fading under it.
        let row_key = 2 << 24 | (act(0).code().0 as u32) << 16 | ((y + self.scroll as i32) as u32 & 0xffff);
        let pos = on.map(|k| self.anim.get(row_key, k as f32));
        for k in 0..labels.len() {
            let Some(r) = self.vr(x + k as u32 * cell, y, cell, SEG_H) else { continue };
            let t = act(k).target();
            if self.hover == Some(t) && on != Some(k) {
                self.items.push(Item::Pill { x: r.x as f32 + 2.0, y: r.y as f32 + 2.0, w: r.w as f32 - 4.0, h: r.h as f32 - 4.0, color: N::hover_tint() });
            }
            self.hit(r, t);
        }
        if let Some(p) = pos {
            // (A pill's float coordinates survive the scroll; the render
            // clips it to the viewport.)
            let py = y as f32 + 2.0;
            if py + SEG_H as f32 - 4.0 > self.vp.y as f32 && py < self.vp.bottom() as f32 {
                self.items.push(Item::Pill { x: x as f32 + p * cell as f32 + 2.0, y: py, w: cell as f32 - 4.0, h: SEG_H as f32 - 4.0, color: N::accent() });
            }
        }
        for (k, l) in labels.iter().enumerate() {
            let Some(r) = self.vr(x + k as u32 * cell, y, cell, SEG_H) else { continue };
            let t = act(k).target();
            let under = pos.map_or(0.0, |p| (1.0 - (p - k as f32).abs()).clamp(0.0, 1.0));
            let rest = if self.hover == Some(t) { N::fg_on(&[N::track(), N::hover_tint()]) } else { N::dim_on(&[N::track()]) };
            self.text(r, l, mix(rest, N::on_accent(), under), 13.0, 0.0, HAlign::Center);
        }
    }

    /// One of a few names at the row's right end, in cells as wide as the
    /// longest needs.
    pub fn choice(&mut self, y: i32, names: &[&str], on: Option<usize>, act: &dyn Fn(usize) -> Act) {
        let widest = names.iter().map(|n| self.fonts.measure(Family::Sans, n, 13.0, 0.0)).max().unwrap_or(0);
        let (cell, labels) = ((widest + 24).max(52), names.iter().map(|n| n.to_string()).collect::<Vec<_>>());
        self.seg(self.x1 - cell * labels.len() as u32, self.mid(y), cell, &labels, on, act);
    }

    pub fn switch_if(&mut self, x: u32, y: i32, on: bool, t: Target, enabled: bool) {
        let ry = y + (ROW_H as i32 - 24) / 2;
        self.beside(x, ry, 24);
        if !enabled {
            // Greyed out: off, no target.
            if let Some(r) = self.vr(x, ry, SWITCH_W, 24) {
                self.items.push(Item::Pill { x: r.x as f32, y: r.y as f32, w: r.w as f32, h: r.h as f32, color: N::hover_tint() });
                self.items.push(Item::Pill { x: (r.x + 2) as f32, y: (r.y + 2) as f32, w: 20.0, h: 20.0, color: N::dot() });
            }
            return;
        }
        // The knob slides across, the track fading to the accent.
        let f = self.anim.get(key_switch(t), on as u8 as f32);
        let off = if self.hover == Some(t) { N::dot() } else { N::track() };
        if ry + 24 > self.vp.y as i32 && ry < self.vp.bottom() as i32 {
            self.items.push(Item::Pill { x: x as f32, y: ry as f32, w: SWITCH_W as f32, h: 24.0, color: mix(off, N::accent(), f) });
            let kx = x as f32 + 2.0 + f * (SWITCH_W as f32 - 24.0);
            self.items.push(Item::Pill { x: kx, y: (ry + 2) as f32, w: 20.0, h: 20.0, color: mix(N::fg(), N::on_accent(), f) });
        }
        if let Some(r) = self.vr(x, ry, SWITCH_W, 24) {
            self.hit(r, t);
        }
    }

    pub fn switch(&mut self, x: u32, y: i32, on: bool, t: Target) {
        self.switch_if(x, y, on, t, true);
    }

    /// A setting's name, with a quiet line under it when it needs one. It is
    /// drawn as its card is done, as wide as there is room for.
    pub fn label(&mut self, y: i32, name: &str, sub: &str) {
        self.labels.push((y, name.to_string(), sub.to_string()));
        let at = (y - self.first).max(0) as u32;
        self.names.push(Name { page: self.page, group: self.group.clone(), name: name.to_string(), sub: sub.to_string(), also: String::new(), at: Some(at) });
    }

    /// The name of a row that the page draws itself, for the search.
    pub fn name(&mut self, y: i32, group: &str, name: &str, also: &str) {
        let at = (y - self.first).max(0) as u32;
        self.names.push(Name { page: self.page, group: group.into(), name: name.into(), sub: String::new(), also: also.into(), at: Some(at) });
    }

    /// Other words the last row is to be found by.
    pub fn also(&mut self, words: &str) {
        if let Some(n) = self.names.last_mut() {
            n.also = words.to_string();
        }
    }

    /// A row that is on or off.
    pub fn toggle(&mut self, name: &str, sub: &str, on: bool, act: Act) {
        self.toggle_if(name, sub, on, act, true);
    }

    pub fn toggle_if(&mut self, name: &str, sub: &str, on: bool, act: Act, enabled: bool) {
        self.label(self.y, name, sub);
        self.switch_if(self.x1 - SWITCH_W, self.y, on, act.target(), enabled);
        self.y += ROW_I;
    }

    /// A row that is one of a few.
    pub fn choose(&mut self, name: &str, sub: &str, names: &[&str], on: Option<usize>, act: &dyn Fn(usize) -> Act) {
        self.label(self.y, name, sub);
        self.choice(self.y, names, on, act);
        self.y += ROW_I;
    }

    /// A row with a button at its end, `w` wide.
    pub fn push(&mut self, name: &str, sub: &str, (label, w): (&str, u32), act: Act) {
        self.label(self.y, name, sub);
        self.button(self.x1 - w, self.mid(self.y), w, SEG_H, label, act);
        self.y += ROW_I;
    }

    pub fn button(&mut self, x: u32, y: i32, w: u32, h: u32, label: &str, act: Act) {
        self.beside(x, y, h);
        let Some(r) = self.vr(x, y, w, h) else { return };
        let t = act.target();
        let bg = if self.hover == Some(t) { N::sel_tint() } else { N::track() };
        self.items.push(Item::Panel { rect: r, style: Style::default().bg(bg).radius((r.h / 2) as f32), tag: None });
        self.text(r, label, N::fg(), 13.0, 0.0, HAlign::Center);
        self.hit(r, t);
    }

    /// Words on a row, and some at its end. (Not a setting's name, which the
    /// search would find.)
    pub fn line(&mut self, words: &str, ink: [u8; 4], end: &str) {
        if let Some(r) = self.vr(self.x0, self.y, 400, ROW_H) {
            self.text(r, words, ink, 14.0, 0.0, HAlign::Left);
        }
        if let Some(r) = self.vr(self.x1 - 200, self.y, 200, ROW_H).filter(|_| !end.is_empty()) {
            self.text(r, end, N::dim(), 12.0, 0.0, HAlign::Right);
        }
        self.y += ROW_I;
    }

    /// One of a list to press on; `on`: the one that is chosen.
    pub fn entry(&mut self, words: &str, end: &str, on: bool, act: Act) {
        let t = act.target();
        if let Some(rect) = self.vr(X0 - CARD_X + 4, self.y, X1 - X0 + 2 * CARD_X - 8, ROW_H) {
            if on || self.hover == Some(t) {
                let bg = if on { N::sel_tint() } else { N::hover_tint() };
                self.items.push(Item::Panel { rect, style: Style::default().bg(bg).radius(10.0), tag: None });
            }
            self.hit(rect, t);
        }
        self.line(words, N::fg(), end);
    }

    /// Something from end to end on a row whose top is `y`; `on`: it does
    /// something now.
    pub fn slider(&mut self, (x, w): (u32, u32), y: i32, part: f32, on: bool, t: Target) {
        let mid = y + ROW_I / 2;
        self.beside(x, mid - 7, 14);
        let fill = (w as f32 * part.clamp(0.0, 1.0)).round() as u32;
        let ink = if on { N::accent() } else { N::dim() };
        let knob = if self.hover == Some(t) { 16 } else { 14 };
        let bars = [(x, 6, w, N::track()), (x, 6, fill.max(1), ink), ((x + fill).saturating_sub(knob / 2).clamp(x, x + w - knob), knob, knob, ink)];
        for (x, h, w, bg) in bars {
            if let Some(rect) = self.vr(x, mid - h as i32 / 2, w, h) {
                self.items.push(Item::Panel { rect, style: Style::default().bg(bg).radius((h / 2) as f32), tag: None });
            }
        }
        if let Some(r) = self.vr(x, self.mid(y), w, SEG_H) {
            self.hit(r, t);
        }
    }

    /// A single-line text field: shows `text` (or a dim placeholder), tinted
    /// while focused; the whole field is a press target (to focus it).
    pub fn field(&mut self, x: u32, y: i32, w: u32, text: &str, placeholder: &str, focused: bool, act: Act) {
        self.beside(x, y, SEG_H);
        let Some(r) = self.vr(x, y, w, SEG_H) else { return };
        let bg = if focused { N::sel_tint() } else { N::track() };
        self.items.push(Item::Panel { rect: r, style: Style::default().bg(bg).radius((SEG_H / 2) as f32), tag: None });
        let empty = text.is_empty();
        let shown = if empty { placeholder } else { text };
        let inside = Rect::new(r.x + 12, r.y, r.w.saturating_sub(24), r.h);
        self.text(inside, shown, if empty { N::dim() } else { N::fg() }, 13.0, 0.0, HAlign::Left);
        self.hit(r, act.target());
    }
}

/// A line of text, cut to its rect.
pub fn text(fonts: &FontSet, rect: Rect, t: &str, color: [u8; 4], size: f32, tracking: f32, halign: HAlign) -> Item {
    Item::Text { rect, text: fonts.elide(Family::Sans, t, size, rect.w), color, size, family: Family::Sans, tracking, halign, valign: Align::Center, clip: false, tag: None }
}
