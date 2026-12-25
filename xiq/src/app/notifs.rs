//! The notification stack (Quickshell's Notifications.qml): cards roll out
//! of the right screen edge under the bar, on the focused monitor.
//!
//! It's a STACK, not a queue: the newest card rolls in at the BOTTOM
//! (nothing above it ever moves) and cards always leave from the bottom up.
//! An expiring card only leaves once it is the bottom-most one; clicking a
//! card pops it together with everything below it. So no card ever slides
//! along the edge.
//!
//! One overlay surface per monitor holds that monitor's stack (sized to it;
//! unmapped when empty); input only over the unrolled cards.

use std::sync::Arc;

use super::*;
use crate::bar::notifs::{self as card, CARD_W, F, GAP, WIN_W};
use crate::services::notify::{Event, Icon as NIcon, Note, Reason};
use crate::ui::anim::Tween;
use crate::ui::scene::Item;

mod quiet;
pub(super) use quiet::Quiet;

/// At most this many cards per monitor (the oldest is evicted).
const MAX: usize = 10;
/// Expiry when the sender doesn't say (ms).
const DEFAULT_MS: u32 = 5000;
/// Roll in / out (Quickshell: 320 ms InOutCubic).
const ROLL_S: f32 = 0.32;
/// The first card's body starts this far below the bar.
const BELOW_BAR: u32 = 12;

pub struct NCard {
    pub note: Note,
    pub mon: String,
    /// Laid out at full width (card-relative content).
    pub h: u32,
    items: Vec<Item>,
    /// Its action buttons (card-relative), in `Note::buttons` order.
    buttons: Vec<Rect>,
    icon_pending: bool,
    start: Instant,
    total_ms: u32,
    expired: bool,
    out: bool,
    reason: Reason,
    ext: Tween,
}

impl AppState {
    /// The notification server has news.
    pub fn on_notify_readable(&mut self) {
        let Some(n) = self.notifier.as_ref() else { return };
        for ev in n.take() {
            match ev {
                Event::Show(note) => self.heard_note(note),
                Event::Close(id) => {
                    self.close_held(id);
                    // The sender closed it: it leaves like an expiry (bottom-first).
                    if let Some(c) = self.notes.iter_mut().find(|c| c.note.id == id && !c.out) {
                        c.expired = true;
                        c.reason = Reason::Closed;
                    }
                    self.collapse_notes();
                }
            }
        }
        self.dirty_notes();
    }

    /// The app icon for a note: its pixels, or a theme icon once loaded.
    fn note_icon(&mut self, n: &Note) -> (Option<Arc<Vec<u32>>>, bool) {
        match &n.icon {
            NIcon::Pixels(px) => (Some(px.clone()), false),
            NIcon::Name(name) => match self.icons.as_mut().and_then(|i| i.get(name)) {
                Some(px) => (Some(px), false),
                None => (None, self.icons.as_ref().is_some_and(|i| !i.cache.contains_key(name.as_str()))),
            },
            NIcon::None => (None, false),
        }
    }

    fn show_note(&mut self, note: Note) {
        let (icon, pending) = self.note_icon(&note);
        let Some(fonts) = self.fonts.as_ref() else { return };
        let laid = card::layout(&note, icon, fonts);
        // 0 is "never" by the spec: a prompt (hyq's Allow / Deny) stays
        // until it is answered or its sender closes it.
        // One that is critical stays too, unless its sender says how long.
        let total_ms = match note.timeout {
            0 => 0,
            1.. => note.timeout as u32,
            _ if note.critical => 0,
            _ => DEFAULT_MS,
        };
        // A replacement updates the card in place (and restarts its clock).
        if let Some(c) = self.notes.iter_mut().find(|c| c.note.id == note.id && !c.out) {
            c.h = laid.h;
            c.items = laid.items;
            c.buttons = laid.buttons;
            c.icon_pending = pending;
            c.note = note;
            c.start = Instant::now();
            c.total_ms = total_ms;
            c.expired = false;
            return;
        }
        let mon = self
            .outs
            .iter()
            .find(|o| o.name == self.model.comp.focused_output)
            .or(self.outs.first())
            .map(|o| o.name.clone())
            .unwrap_or_default();
        // Hard cap per monitor: silently evict that monitor's oldest (top).
        if self.notes.iter().filter(|c| c.mon == mon).count() >= MAX {
            if let Some(i) = self.notes.iter().position(|c| c.mon == mon && c.note.id != quiet::COUNT) {
                let gone = self.notes.remove(i);
                self.card_gone(gone.note.id, Reason::Expired);
            }
        }
        let mut ext = Tween::new(0.0, ROLL_S);
        ext.to(1.0);
        self.notes.push(NCard {
            note,
            mon,
            h: laid.h,
            items: laid.items,
            buttons: laid.buttons,
            icon_pending: pending,
            start: Instant::now(),
            total_ms,
            expired: false,
            out: false,
            reason: Reason::Expired,
            ext,
        });
    }

    /// Theme icons arrived: re-lay cards that were waiting for theirs.
    pub(super) fn relayout_notes(&mut self) {
        let waiting: Vec<usize> = (0..self.notes.len()).filter(|i| self.notes[*i].icon_pending).collect();
        for i in waiting {
            let note = self.notes[i].note.clone();
            let (icon, pending) = self.note_icon(&note);
            if pending {
                continue;
            }
            if let Some(fonts) = self.fonts.as_ref() {
                let laid = card::layout(&note, icon, fonts);
                let c = &mut self.notes[i];
                (c.h, c.items, c.buttons, c.icon_pending) = (laid.h, laid.items, laid.buttons, false);
            }
        }
        self.dirty_notes();
    }

    /// Roll each monitor's bottom card up if it's done (expired) — cascades
    /// as cards purge.
    fn collapse_notes(&mut self) {
        let mut seen: Vec<String> = Vec::new();
        for i in (0..self.notes.len()).rev() {
            let m = self.notes[i].mon.clone();
            if seen.contains(&m) {
                continue;
            }
            seen.push(m);
            let c = &mut self.notes[i];
            if !c.out && c.expired {
                c.out = true;
                c.ext.to(0.0);
            }
        }
    }

    /// Card `k` of output `out`'s stack was clicked: its sender hears its
    /// `default` action if it has one, and it and everything below it (on
    /// that monitor) roll up.
    pub(super) fn pop_note(&mut self, out: usize, k: usize) {
        let Some(name) = self.outs.get(out).map(|o| o.name.clone()) else { return };
        if let Some(c) = self.notes.iter().filter(|c| c.mon == name).nth(k) {
            if c.note.has_default() && !c.out {
                if let Some(n) = self.notifier.as_ref() {
                    n.invoke(c.note.id, crate::services::notify::DEFAULT);
                }
            }
        }
        self.pop_note_named(&name, k);
    }

    /// Button `b` of card `k` on output `out` was clicked: its sender hears
    /// that action, and the card leaves (only it, bottom-first like an
    /// expiry: the cards below it stay).
    pub(super) fn note_action(&mut self, out: usize, k: usize, b: usize) {
        let Some(name) = self.outs.get(out).map(|o| o.name.clone()) else { return };
        self.note_action_named(&name, k, b);
    }

    fn note_action_named(&mut self, name: &str, k: usize, b: usize) {
        let Some(c) = self.notes.iter_mut().filter(|c| c.mon == name).nth(k) else { return };
        if c.out || c.expired {
            return;
        }
        let Some(key) = c.note.buttons().nth(b).map(|(k, _)| k.clone()) else { return };
        // The count of those held has the one button.
        if c.note.id == quiet::COUNT {
            return self.show_held();
        }
        if let Some(n) = self.notifier.as_ref() {
            n.invoke(c.note.id, &key);
        }
        c.expired = true;
        c.reason = Reason::Dismissed;
        self.collapse_notes();
        self.dirty_notes();
    }

    fn pop_note_named(&mut self, name: &str, k: usize) {
        let idx: Vec<usize> = (0..self.notes.len()).filter(|i| self.notes[*i].mon == name).collect();
        for &i in idx.iter().skip(k) {
            let c = &mut self.notes[i];
            if !c.out {
                c.out = true;
                c.reason = Reason::Dismissed;
                c.ext.to(0.0);
            }
        }
        self.dirty_notes();
    }

    /// Per frame: rolls, expiries, purges. True while something moves.
    pub(super) fn step_notes(&mut self, dt: f32) -> bool {
        if self.notes.is_empty() {
            return false;
        }
        let mut moved = false;
        for c in &mut self.notes {
            moved |= c.ext.step(dt);
            if !c.out && !c.expired && c.total_ms > 0 && c.start.elapsed().as_millis() as u32 >= c.total_ms {
                c.expired = true;
            }
        }
        self.collapse_notes();
        // Rolled all the way up: gone (tell the sender), and the next
        // already-expired card is now the bottom one.
        let before = self.notes.len();
        let mut closed = Vec::new();
        self.notes.retain(|c| {
            let done = c.out && !c.ext.is_active() && c.ext.value() < 0.001;
            if done {
                closed.push((c.note.id, c.reason));
            }
            !done
        });
        for (id, why) in closed {
            self.card_gone(id, why);
        }
        if self.notes.len() != before {
            self.collapse_notes();
            moved = true;
        }
        if moved {
            self.dirty_notes();
        }
        moved
    }

    pub(super) fn notes_active(&self) -> bool {
        self.notes.iter().any(|c| c.ext.is_active())
    }

    /// Time until the next card expires (the loop must wake for it).
    pub fn next_note_deadline(&self) -> Option<Duration> {
        self.notes
            .iter()
            .filter(|c| !c.out && !c.expired && c.total_ms > 0)
            .map(|c| Duration::from_millis(c.total_ms as u64).saturating_sub(c.start.elapsed()))
            .min()
    }

    pub(super) fn dirty_notes(&mut self) {
        for o in &mut self.outs {
            o.drop_mut(Kind::Notifs).surf.change = Change::Full;
        }
    }

    pub(super) fn render_notes(&mut self, i: usize, qh: &QueueHandle<AppState>) {
        let name = self.outs[i].name.clone();
        let mine: Vec<usize> = (0..self.notes.len()).filter(|k| self.notes[*k].mon == name).collect();
        if mine.is_empty() || self.outs[i].screen_w == 0 {
            let d = self.outs[i].drop_mut(Kind::Notifs);
            if d.drawn_h.is_some() {
                d.surf.unmap();
                d.drawn_h = None;
                d.geom = None;
                self.trim_due = true;
            }
            d.surf.change = Change::Nothing;
            return;
        }
        // Stack positions: each card's body top, from the first one down,
        // starting under the bar as always. A right dock in the way: a card
        // climbs onto its flat face — whole, fillets included — or, if it
        // can't fit there, skips past the dock back to the screen edge. Never
        // half on, half off.
        let face = self.dock_face(i);
        let first = self.outs[i].bar_h() + BELOW_BAR;
        let base = first - F; // surface top, screen y
        let dock_px = face.map_or(0, |f| f.2);
        let win_w = WIN_W + dock_px;
        let mut tops = Vec::new();
        let mut on_dock = Vec::new();
        let mut y = F;
        for &k in &mine {
            let h = self.notes[k].h;
            let mut on = false;
            if let Some((ft, fb, _)) = face {
                // Card + fillets in screen y.
                let span = |y: u32| (base + y - F, base + y + h + F);
                let (a, b) = span(y);
                if b > ft.saturating_sub(F) && a < fb + F {
                    if a >= ft && b <= fb {
                        on = true;
                    } else if a < ft && ft + h + 2 * F <= fb {
                        // Above the face, would straddle it: step down onto it.
                        y = ft + F - base;
                        on = true;
                    } else {
                        // Doesn't fit on it: past the dock's lower end.
                        y = (fb + 18 + 2 * F).saturating_sub(base);
                    }
                }
            }
            tops.push(y);
            on_dock.push(on);
            y += h + GAP;
        }
        let total_h = y - GAP + F;
        // Shadows on: room around the cards for their shadow (the surface
        // hangs off the top-right corner, so it grows left and down), and
        // above them as far as the screen goes (`e`, past the fillet's `F`).
        let m = if N::shadows() { crate::ui::render::deco::SHADOW_MARGIN } else { 0 };
        let e = m.saturating_sub(F).min(first.saturating_sub(F));
        let g = crate::bar::nowplaying::Geom { margin_left: 0, w: win_w + m, h: total_h + m + e, body_w: CARD_W };
        self.place_notes(i, g, (first - F - e) as i32, qh);

        // Per card: shape, content (card-relative -> surface), its clip.
        let bg = N::bar_bg();
        // The button under the pointer, if it is on this monitor's stack.
        let hovered = match self.drop_hover_target {
            Some(Target::NotifAction(j, b)) if self.pointer.is_some_and(|p| p.kind == Kind::Notifs && p.out == i) => Some((j as usize, b as usize)),
            _ => None,
        };
        let mut cards: Vec<(Item, Vec<Item>, Rect)> = Vec::new();
        let mut input = Vec::new();
        let mut hits = Vec::new();
        for (j, &k) in mine.iter().enumerate() {
            let c = &self.notes[k];
            let top = tops[j];
            let ext_w = (WIN_W as f32 * c.ext.value()).round() as u32;
            // Out of the dock's face, or the screen edge.
            let edge = if on_dock[j] { WIN_W } else { win_w };
            let lead = edge - ext_w;
            let past = if on_dock[j] { 0.0 } else { crate::ui::render::deco::PAST };
            let shape = Item::SideDrop {
                edge: edge as f32 + past,
                top: top as f32,
                h: c.h as f32,
                ext: ext_w as f32 + past,
                fillet: F as f32,
                radius: card::RADIUS,
                color: bg,
                left: false,
            };
            let mut content = c.items.clone();
            for it in &mut content {
                translate(it, edge - WIN_W, top);
            }
            if let Some(r) = hovered.filter(|h| h.0 == j).and_then(|h| c.buttons.get(h.1)) {
                let r = Rect::new(r.x + edge - WIN_W, r.y + top, r.w, r.h);
                for it in &mut content {
                    match it {
                        Item::Panel { rect, style, .. } if *rect == r => style.bg = Some(N::press_tint()),
                        Item::Text { rect, color, .. } if *rect == r => *color = N::fg_on(&[N::press_tint()]),
                        _ => {}
                    }
                }
            }
            let clip = Rect::new(lead, top, ext_w, c.h);
            if c.ext.value() > 0.5 {
                input.push([lead as i32, top as i32, ext_w as i32, c.h as i32]);
                // The buttons first: the first hit found wins.
                for (b, r) in c.buttons.iter().enumerate() {
                    let r = Rect::new(r.x + edge - WIN_W, r.y + top, r.w, r.h);
                    let r = Rect::intersect(r, clip);
                    if r.w > 0 && r.h > 0 {
                        hits.push(Hit { area: r, track: r, target: Target::NotifAction(j as u8, b as u8) });
                    }
                }
                hits.push(Hit { area: clip, track: clip, target: Target::Notif(j as u8) });
            }
            cards.push((shape, content, clip));
        }
        // (Everything moved by the room for the shadow left of and above it.)
        if m > 0 {
            for (shape, content, clip) in &mut cards {
                crate::ui::scene::translate_items(std::slice::from_mut(shape), m, e);
                crate::ui::scene::translate_items(content, m, e);
                clip.x += m;
                clip.y += e;
            }
            for r in &mut input {
                r[0] += m as i32;
                r[1] += e as i32;
            }
            for h in &mut hits {
                (h.area.x, h.area.y) = (h.area.x + m, h.area.y + e);
                (h.track.x, h.track.y) = (h.track.x + m, h.track.y + e);
            }
        }
        let animating = mine.iter().any(|&k| self.notes[k].ext.is_active());
        let blur = self.blur();
        let frosted = AppState::frost_theme();
        let AppState { fonts, outs, shm, comp, .. } = self;
        let (Some(fonts), Some(shm), Some(comp)) = (fonts.as_ref(), shm.as_ref(), comp.as_ref()) else { return };
        let d = outs[i].drop_mut(Kind::Notifs);
        if d.surf.request_map() {
            return;
        }
        d.hits = hits;
        let flat: Vec<Item> = cards.iter().flat_map(|(s, c, _)| std::iter::once(s.clone()).chain(c.iter().cloned())).collect();
        // While cards roll, the clips move with them: full frames. At rest,
        // only what changed.
        let changed = if animating {
            None
        } else {
            match crate::ui::scene::damage(&d.surf.prev_items, &flat, fonts) {
                Some(r) => Some(r),
                None if d.surf.input.as_ref() == Some(&input) && d.drawn_h.is_some() && d.surf.settled() => {
                    d.surf.change = Change::Nothing;
                    return;
                }
                None => None,
            }
        };
        // Traced from the cards themselves (edge fillets included).
        let shapes: Vec<Item> = cards.iter().map(|(s, _, _)| s.clone()).collect();
        // (Over the whole surface: the shapes sit one shadow margin right —
        // traced over the cards' width alone, their last `m` px along the
        // screen edge went unblurred.)
        let frost = d.surf.frost(frosted, &shapes, g.w, g.h, fonts);
        d.surf.set_blur(blur.as_ref(), comp, qh, frost);
        // Outline (Settings → Theme); the cards grow out of the screen's
        // right edge: none along it.
        let deco = N::chrome_deco();
        let open = crate::ui::render::deco::Open { right: true, ..crate::ui::render::deco::Open::NONE };
        let mut dc = d.surf.deco.take_out();
        let committed = d.surf.present(shm, comp, qh, sid(i, Kind::Notifs), input, changed, |b, clip| {
            b.clipped(clip).fill(0);
            dc.under(&mut b.clipped(clip), &shapes, deco, open, fonts);
            let r = crate::ui::scene::CpuRenderer::new(fonts);
            for (shape, content, cclip) in &cards {
                r.render(std::slice::from_ref(shape), &mut b.clipped(clip));
                let c = Rect::intersect(*cclip, clip);
                if c.w > 0 && c.h > 0 {
                    r.render(content, &mut b.clipped(c));
                }
            }
            dc.over(&mut b.clipped(clip), deco);
        });
        d.surf.deco = dc;
        if committed {
            d.drawn_h = Some(total_h);
            d.surf.prev_items = flat;
        }
    }

    /// Create / resize output `i`'s notification surface: an overlay pinned
    /// to the top-right corner, flush with the right edge, under the bar
    /// (`top` px below the screen's edge).
    fn place_notes(&mut self, i: usize, g: crate::bar::nowplaying::Geom, top: i32, qh: &QueueHandle<AppState>) {
        let (Some(comp), Some(shell)) = (self.comp.clone(), self.layer_shell.clone()) else { return };
        // (Always at the screen edge under the bar; the surface widens over
        // a right dock so cards can climb onto it.)
        let right = 0;
        if self.outs[i].gone { return; }
        let output = self.outs[i].output.clone();
        let d = self.outs[i].drop_mut(Kind::Notifs);
        if d.surf.surface.is_none() {
            let id = sid(i, Kind::Notifs);
            let surface = comp.create_surface(qh, id);
            let layer = shell.get_layer_surface(&surface, Some(&output), Layer::Overlay, "xiq-notifications".into(), qh, id);
            surface.set_buffer_scale(1);
            d.surf.surface = Some(surface);
            d.surf.layer = Some(layer);
        }
        if d.geom != Some(g) || d.pos != Some((right, top)) {
            if let (Some(layer), Some(surface)) = (&d.surf.layer, &d.surf.surface) {
                layer.set_layer(Layer::Overlay);
                layer.set_anchor(Anchor::Top | Anchor::Right);
                layer.set_exclusive_zone(-1); // ignore reserved space (bar / dock): stay on the screen edge
                layer.set_keyboard_interactivity(KeyboardInteractivity::None);
                layer.set_size(crate::app::up(g.w, d.surf.sc()), crate::app::up(g.h, d.surf.sc()));
                layer.set_margin(crate::app::upi(top, d.surf.sc()), crate::app::upi(right, d.surf.sc()), crate::app::upi(0, d.surf.sc()), crate::app::upi(0, d.surf.sc()));
                if d.geom == Some(g) {
                    // Only moved (riding the dock): no new buffer needed.
                    surface.commit();
                }
                if d.drawn_h.is_none() {
                    surface.commit();
                }
            }
            d.geom = Some(g);
            d.pos = Some((right, top));
            d.surf.change = Change::Full;
        }
    }
}

/// Move an item by (dx, dy) (content laid out card-relative).
fn translate(it: &mut Item, dx: u32, dy: u32) {
    let r = |rc: &mut Rect| *rc = Rect::new(rc.x + dx, rc.y + dy, rc.w, rc.h);
    match it {
        Item::Text { rect, .. } | Item::Panel { rect, .. } | Item::Image { rect, .. } | Item::Icon { rect, .. } => r(rect),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: u32, timeout: i32) -> Note {
        Note { id, app: "t".into(), summary: format!("n{id}"), body: String::new(), icon: NIcon::None, image: None, critical: false, timeout, actions: Vec::new() }
    }

    fn app() -> AppState {
        let p = || crate::ui::render::font::Painter::new(N::MONO_FONTS[0]).unwrap();
        AppState { runner: None, fonts: Some(FontSet::new(p(), p())), ..Default::default() }
    }

    fn settle(a: &mut AppState) {
        for _ in 0..40 {
            a.step_notes(1.0 / 60.0);
        }
    }

    #[test]
    fn newest_at_the_bottom_and_expired_leave_bottom_first() {
        let mut a = app();
        a.show_note(note(1, 60_000)); // stays
        a.show_note(note(2, 1)); // expires at once...
        a.show_note(note(3, 60_000)); // ...but 3 is below it
        a.notes[1].expired = true; // (simulated time outruns the real 1 ms clock)
        settle(&mut a);
        let ids: Vec<u32> = a.notes.iter().map(|c| c.note.id).collect();
        assert_eq!(ids, [1, 2, 3], "2 waits: it isn't the bottom card");
        // Click 3 (index 2): it pops, then 2 (expired) is the bottom and goes too.
        a.pop_note_named("", 2);
        for _ in 0..60 {
            a.step_notes(1.0 / 60.0);
        }
        let ids: Vec<u32> = a.notes.iter().map(|c| c.note.id).collect();
        assert_eq!(ids, [1]);
    }

    #[test]
    fn clicking_pops_it_and_everything_below() {
        let mut a = app();
        for id in 1..=4 {
            a.show_note(note(id, 60_000));
        }
        settle(&mut a);
        a.pop_note_named("", 1);
        for _ in 0..60 {
            a.step_notes(1.0 / 60.0);
        }
        assert_eq!(a.notes.iter().map(|c| c.note.id).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn a_button_sends_its_action_and_only_its_card_leaves() {
        let mut a = app();
        let (tx, rx) = std::sync::mpsc::channel();
        a.notifier = crate::services::notify::Notifier::spawn_with(move |_cmd, cmds, _ev, _wake| {
            for c in cmds {
                if let crate::services::notify::Cmd::Action(id, key) = c {
                    let _ = tx.send((id, key));
                }
            }
            Ok(())
        });
        let acts = ["default", "", "allow", "Allow", "deny", "Deny"].chunks(2).map(|p| (p[0].to_string(), p[1].to_string())).collect();
        a.show_note(Note { actions: acts, ..note(1, 0) });
        a.show_note(note(2, 60_000));
        assert_eq!(a.notes[0].buttons.len(), 2);
        assert_eq!(a.notes[0].total_ms, 0, "timeout 0 never expires");
        settle(&mut a);
        // Card 1 is above card 2: it leaves only once 2 has gone.
        a.note_action_named("", 0, 1);
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), (1, "deny".to_string()));
        settle(&mut a);
        assert_eq!(a.notes.len(), 2, "waits above the card below it");
        a.pop_note_named("", 1);
        for _ in 0..60 {
            a.step_notes(1.0 / 60.0);
        }
        assert!(a.notes.is_empty());
    }

    #[test]
    fn replacing_updates_in_place_and_the_cap_evicts_the_oldest() {
        let mut a = app();
        a.show_note(note(1, 60_000));
        a.show_note(Note { summary: "changed".into(), ..note(1, 60_000) });
        assert_eq!(a.notes.len(), 1);
        assert_eq!(a.notes[0].note.summary, "changed");
        for id in 2..=12 {
            a.show_note(note(id, 60_000));
        }
        assert_eq!(a.notes.len(), MAX);
        assert_eq!(a.notes[0].note.id, 3, "1 and 2 evicted");
    }

    #[test]
    fn a_critical_card_stays_unless_its_sender_says_how_long() {
        let mut a = app();
        let critical = |id, timeout| Note { critical: true, ..note(id, timeout) };
        a.show_note(critical(1, 3000));
        a.show_note(critical(2, -1));
        assert_eq!([a.notes[0].total_ms, a.notes[1].total_ms], [3000, 0]);
    }
}
