//! What xlip and the soundboard are drawn with: text, panels, and the things to
//! press, each with its target.

use std::marker::PhantomData;

use super::*;
use crate::model::ClipAct;
use crate::ui::scene::{Align, HAlign, Item, Style};

/// The items and targets being gathered.
pub struct Page<'a, A = ClipAct> {
    pub items: Vec<Item>,
    hits: Vec<Hit>,
    hover: Option<Target>,
    pub fonts: &'a FontSet,
    act: PhantomData<A>,
}

impl<'a, A: Copy + Into<Target>> Page<'a, A> {
    pub fn new(hover: Option<Target>, fonts: &'a FontSet) -> Self {
        Page { items: Vec::new(), hits: Vec::new(), hover, fonts, act: PhantomData }
    }

    pub fn done(self) -> (Vec<Item>, Vec<Hit>) {
        (self.items, self.hits)
    }

    pub fn text(&mut self, rect: Rect, text: &str, color: N::Rgba, size: f32, halign: HAlign) {
        let tracking: f32 = if size == 11.0 && halign == HAlign::Left { 1.5 } else { 0.0 };
        // Spaced letters are wider than `elide` counts.
        let room = rect.w.saturating_sub(text.chars().count() as u32 * tracking.ceil() as u32);
        let text = self.fonts.elide(Family::Sans, text, size, room.max(1));
        self.items.push(Item::Text { rect, text, color, size, family: Family::Sans, tracking, halign, valign: Align::Center, clip: false, tag: None });
    }

    /// Small text that `rect` cuts off at its other end.
    pub fn cut_off(&mut self, rect: Rect, text: &str, halign: HAlign) {
        if rect.w > 0 {
            self.items.push(Item::Text { rect, text: text.into(), color: N::dim(), size: 10.0, family: Family::Sans, tracking: 0.0, halign, valign: Align::Center, clip: true, tag: None });
        }
    }

    pub fn panel(&mut self, rect: Rect, color: N::Rgba, radius: f32) {
        if rect.w > 0 && rect.h > 0 {
            self.items.push(Item::Panel { rect, style: Style::default().bg(color).radius(radius), tag: None });
        }
    }

    pub fn hit(&mut self, area: Rect, track: Rect, act: A) {
        if area.w > 0 {
            self.hits.push(Hit { area, track, target: act.into() });
        }
    }

    pub fn over(&self, act: A) -> bool {
        self.hover == Some(act.into())
    }

    /// Choices side by side; those with no act cannot be had.
    pub fn choices(&mut self, r: Rect, of: &[(String, Option<A>)], on: Option<usize>) {
        self.panel(r, N::track(), r.h as f32 / 2.0);
        let each = r.w / of.len().max(1) as u32;
        for (k, (label, act)) in of.iter().enumerate() {
            let cell = Rect::new(r.x + k as u32 * each, r.y, each, r.h);
            if on == Some(k) {
                self.items.push(Item::Pill { x: cell.x as f32 + 2.0, y: cell.y as f32 + 2.0, w: cell.w as f32 - 4.0, h: cell.h as f32 - 4.0, color: N::accent() });
            }
            let over = act.is_some_and(|a| self.over(a));
            let color = match (on == Some(k), over, act) {
                (true, ..) => N::on_accent(),
                (_, true, _) => N::fg_on(&[N::track()]),
                (_, _, Some(_)) => N::dim_on(&[N::track()]),
                _ => N::dot(),
            };
            self.text(cell, label, color, 12.0, HAlign::Center);
            if let Some(act) = *act {
                self.hit(cell, cell, act);
            }
        }
    }

    pub fn button(&mut self, r: Rect, label: &str, act: A, strong: bool) {
        let fill = match (strong, self.over(act)) {
            (true, _) => N::accent(),
            (_, true) => N::press_tint(),
            _ => N::track(),
        };
        self.panel(r, fill, r.h as f32 / 2.0);
        let color = if strong { N::on_accent() } else { N::fg_on(&[fill]) };
        self.text(r, label, color, 12.0, HAlign::Center);
        self.hit(r, r, act);
    }

    pub fn switch(&mut self, r: Rect, on: bool, act: A) {
        let at = Rect::new(r.right() - 38, r.y + (r.h - 20) / 2, 38, 20);
        let fill = if on { N::accent() } else if self.over(act) { N::dot() } else { N::track() };
        self.panel(at, fill, 10.0);
        let x = if on { at.right() as f32 - 17.0 } else { at.x as f32 + 3.0 };
        self.items.push(Item::Pill { x, y: at.y as f32 + 3.0, w: 14.0, h: 14.0, color: if on { N::on_accent() } else { N::fg() } });
        self.hit(at, at, act);
    }

    /// `label  - value +`, `w` wide in all.
    /// A stepper whose value is typed after a press on it, `typing` now.
    pub fn number(&mut self, r: Rect, value: &str, typing: bool, press: A, act: impl Fn(bool) -> A) {
        self.stepper(r, "", value, act);
        let middle = Rect::new(r.x + 24, r.y, r.w.saturating_sub(48), r.h);
        if typing || self.over(press) {
            let fill = if typing { N::field_tint() } else { N::press_tint() };
            self.panel(middle, fill, 8.0);
            self.text(middle, value, N::fg(), 12.0, HAlign::Center);
        }
        self.hit(middle, middle, press);
    }

    pub fn stepper(&mut self, r: Rect, label: &str, value: &str, act: impl Fn(bool) -> A) {
        let label_w = if label.is_empty() { 0 } else { self.fonts.measure(Family::Sans, label, 11.0, 1.5) + 8 };
        self.text(Rect::new(r.x, r.y, label_w + 12, r.h), label, N::dim(), 11.0, HAlign::Left);
        let pill = Rect::new(r.x + label_w, r.y, r.w.saturating_sub(label_w), r.h);
        self.panel(pill, N::track(), r.h as f32 / 2.0);
        for (up, sign, x) in [(false, "\u{2212}", pill.x), (true, "+", pill.right().saturating_sub(24))] {
            let cell = Rect::new(x, r.y, 24, r.h);
            let color = if self.over(act(up)) { N::fg_on(&[N::track()]) } else { N::dim_on(&[N::track()]) };
            self.text(cell, sign, color, 14.0, HAlign::Center);
            self.hit(cell, cell, act(up));
        }
        let middle = Rect::new(pill.x + 22, r.y, pill.w.saturating_sub(44), r.h);
        self.text(middle, value, N::fg_on(&[N::track()]), 12.0, HAlign::Center);
    }

    /// `text` on as many lines as it takes, at most `most`; where it ends.
    pub fn wrapped(&mut self, r: Rect, text: &str, color: N::Rgba, size: f32, most: usize) -> u32 {
        let high = (size * 1.45).round() as u32;
        let lines = crate::bar::notifs::wrap(self.fonts, text, size, r.w, most);
        for (n, line) in lines.iter().enumerate() {
            self.text(Rect::new(r.x, r.y + n as u32 * high, r.w, high), line, color, size, HAlign::Left);
        }
        r.y + lines.len() as u32 * high
    }

    /// Something to pull along `r`, `share` of the way now.
    pub fn slider(&mut self, r: Rect, share: f32, act: A) {
        const KNOB: f32 = 14.0;
        let line = Rect::new(r.x, r.y + r.h / 2 - 2, r.w, 4);
        let at = share.clamp(0.0, 1.0) * r.w as f32;
        self.panel(line, N::track(), 2.0);
        self.panel(Rect { w: at.round() as u32, ..line }, N::accent(), 2.0);
        let size = if self.over(act) { KNOB + 2.0 } else { KNOB };
        self.items.push(Item::Pill { x: r.x as f32 + at - size / 2.0, y: line.y as f32 + 2.0 - size / 2.0, w: size, h: size, color: N::fg() });
        self.hit(Rect::new(r.x.saturating_sub(8), r.y, r.w + 16, r.h), r, act);
    }

    /// Draws what of it lies in `r`: a panel is cut off there, and what has to
    /// be whole to be read is left out.
    pub fn within(&mut self, r: Rect, draw: impl FnOnce(&mut Self)) {
        let (items, hits) = (self.items.len(), self.hits.len());
        draw(self);
        let inside = |x: f32, y: f32, w: f32, h: f32| x >= r.x as f32 && y >= r.y as f32 && x + w <= r.right() as f32 && y + h <= r.bottom() as f32;
        let whole = |o: &Rect| inside(o.x as f32, o.y as f32, o.w as f32, o.h as f32);
        let drawn = self.items.split_off(items);
        self.items.extend(drawn.into_iter().filter_map(|item| match item {
            Item::Panel { rect, style, tag } => Some(Rect::intersect(rect, r)).filter(|r| r.w > 0 && r.h > 0).map(|rect| Item::Panel { rect, style, tag }),
            Item::Pill { x, y, w, h, .. } => inside(x, y, w, h).then_some(item),
            Item::Text { rect, .. } | Item::Icon { rect, .. } | Item::Bars { rect, .. } => whole(&rect).then_some(item),
            other => Some(other),
        }));
        let there = self.hits.split_off(hits);
        self.hits.extend(there.into_iter().map(|h| Hit { area: Rect::intersect(h.area, r), ..h }).filter(|h| h.area.w > 0 && h.area.h > 0));
    }
}
