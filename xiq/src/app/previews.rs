//! Small live pictures of an app's windows, beside the dock while the pointer
//! rests on the app's icon: a click goes to a window, and one under the pointer
//! can be closed. They stay while the pointer is on the icon or on them.
//!
//! xiq draws the panel, its titles and an empty place for each picture. The
//! compositor draws the pictures in those, being told where with the very
//! commit that shows the panel (`Backend::show_pictures`); on one that cannot,
//! there are no previews. The panel's surface is as long as the dock's side of
//! the monitor, so that going on to the next icon is one frame like any other.

use super::dock::Edge;
use super::*;
use crate::services::compositor::WinAction;
use crate::ui::anim::Tween;
use plan::{Plan, Window};

mod plan;

/// How long the pointer rests on an icon before its windows show, and before
/// they take the place of another icon's.
const REST: Duration = Duration::from_millis(350);
const SWITCH: Duration = Duration::from_millis(120);
/// How long it may be off both, as it is on its way from one to the other.
const GRACE: Duration = Duration::from_millis(350);
const FADE_S: f32 = 0.12;
/// Between the dock and the panel, and between that and the screen's sides.
const AWAY: u32 = 6;

/// An icon of a monitor's dock, by its key.
#[derive(Clone, Debug, PartialEq)]
struct On {
    out: usize,
    key: String,
}

/// Where the surface of the panel is: at which side, how far from it and how
/// deep.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Told {
    out: usize,
    edge: Edge,
    from: u32,
    deep: u32,
    scale: f32,
}

impl Told {
    /// Where on the surface a panel of that size goes: `off` its side at the
    /// dock, and with its middle at `middle` as far as the screen, `whole` long
    /// there, has room.
    fn corner(&self, (w, h): (u32, u32), off: u32, middle: i32, whole: u32) -> (u32, u32) {
        match self.edge {
            Edge::Bottom => (along(middle, w, whole), self.deep - off - h),
            Edge::Top => (along(middle, w, whole), off),
            Edge::Left => (off, along(middle, h, whole)),
            Edge::Right => (self.deep - off - w, along(middle, h, whole)),
        }
    }
}

/// A window and its place on the surface, in the compositor's units.
type Picture = (String, [i32; 4]);

pub(super) struct Previews {
    /// Whose windows show.
    open: Option<On>,
    /// The other icon that the pointer rests on, and since when.
    next: Option<(On, Instant)>,
    /// The one that was clicked: its windows don't show again until the pointer
    /// has left it.
    done: Option<On>,
    /// Since when the pointer is on neither the icon nor the panel.
    away: Option<Instant>,
    fade: Tween,
    told: Option<Told>,
    /// The windows drawn, as `Target::Preview` counts them.
    shown: Vec<String>,
    /// The pictures the compositor was last asked for.
    asked: Vec<Picture>,
}

impl Default for Previews {
    fn default() -> Self {
        let fade = Tween::out_cubic(0.0, FADE_S);
        Previews { open: None, next: None, done: None, away: None, fade, told: None, shown: Vec::new(), asked: Vec::new() }
    }
}

impl Previews {
    /// Whether the dock of monitor `out` is to stay for them.
    pub fn hold(&self, out: usize) -> bool {
        self.open.as_ref().is_some_and(|on| on.out == out)
    }

    pub fn active(&self) -> bool {
        self.fade.is_active()
    }

    /// When they are to come, go on to another icon, or go.
    pub fn due(&self) -> Option<Instant> {
        let wait = if self.open.is_some() { SWITCH } else { REST };
        let next = self.next.as_ref().map(|(_, since)| *since + wait);
        next.into_iter().chain(self.away.map(|since| since + GRACE)).min()
    }

    fn close(&mut self) {
        (self.open, self.next, self.away) = (None, None, None);
        self.fade.to(0.0);
    }
}

/// How far along a side `whole` long a panel `long` px long begins that is to
/// have its middle at `middle`.
fn along(middle: i32, long: u32, whole: u32) -> u32 {
    let most = whole.saturating_sub(long + AWAY).max(AWAY);
    (middle - long as i32 / 2).clamp(AWAY as i32, most as i32) as u32
}

impl AppState {
    fn can_preview(&self) -> bool {
        self.backend.as_ref().is_some_and(|b| b.pictures())
    }

    /// The dock icon under the pointer.
    fn icon_under(&mut self) -> Option<On> {
        let p = self.pointer.filter(|p| p.kind == Kind::Dock)?;
        let Target::DockItem(k) = self.hit_at()?.target else { return None };
        let entry = self.dock_entries().into_iter().nth(k as usize)?;
        Some(On { out: p.out, key: entry.key })
    }

    /// None any more for the icon under the pointer, which was pressed. (Also if
    /// it is let go before the next frame, and if its app opens its first window
    /// only then.)
    pub(super) fn previews_done(&mut self) {
        self.previews.done = self.icon_under();
        self.close_previews();
    }

    /// Something else is going on at the dock: a press or a drag, its menu, or
    /// it is not there.
    fn no_previews_now(&self, out: usize) -> bool {
        self.dock_drag.is_some() || self.menu.is_some() || self.outs.get(out).is_none_or(|o| o.gone || o.dock.ext() < 0.95)
    }

    /// Opens, moves and closes them, by where the pointer is.
    pub(super) fn previews_check(&mut self, now: Instant) {
        let on_dock = self.pointer.is_some_and(|p| p.kind == Kind::Dock);
        if self.previews.open.is_none() && !on_dock {
            (self.previews.next, self.previews.done) = (None, None);
            return;
        }
        if !self.can_preview() {
            return self.close_previews();
        }
        let (icon, open) = (self.icon_under(), self.previews.open.clone());
        let out = open.as_ref().or(icon.as_ref()).map(|on| on.out);
        if out.is_some_and(|out| self.no_previews_now(out)) {
            return self.previews_done();
        }
        if self.previews.done != icon {
            self.previews.done = None;
        }
        // (The last of its windows may have closed.)
        if open.is_some_and(|on| self.windows_of(&on.key).is_empty()) {
            return self.close_previews();
        }
        self.follow_pointer(icon, now);
    }

    fn follow_pointer(&mut self, icon: Option<On>, now: Instant) {
        let icon = icon.filter(|on| !self.windows_of(&on.key).is_empty());
        let on_panel = self.pointer.is_some_and(|p| p.kind == Kind::Previews);
        let p = &mut self.previews;
        let another = icon.filter(|on| p.done.as_ref() != Some(on));
        match another {
            _ if on_panel => (p.next, p.away) = (None, None),
            Some(on) if p.open.as_ref() == Some(&on) => (p.next, p.away) = (None, None),
            Some(on) => {
                p.away = None;
                let since = p.next.take().filter(|(next, _)| *next == on).map_or(now, |(_, since)| since);
                p.next = Some((on, since));
                if p.due().is_some_and(|due| due <= now) {
                    self.open_previews();
                }
            }
            None if p.open.is_none() => p.next = None,
            None => {
                p.next = None;
                let since = *p.away.get_or_insert(now);
                if now.saturating_duration_since(since) >= GRACE {
                    self.close_previews();
                }
            }
        }
    }

    /// Those of the icon that the pointer has rested on.
    fn open_previews(&mut self) {
        let Some((on, _)) = self.previews.next.take() else { return };
        self.dirty_previews();
        self.previews.open = Some(on);
        self.previews.fade.to(1.0);
        self.dirty_previews();
    }

    pub(super) fn close_previews(&mut self) {
        self.dirty_previews();
        self.previews.close();
    }

    /// What shows may have changed, on the monitor they are on.
    pub(super) fn dirty_previews(&mut self) {
        let out = self.previews.open.as_ref().map(|on| on.out);
        for out in out.into_iter().chain(self.previews.told.map(|t| t.out)) {
            if let Some(o) = self.outs.get_mut(out) {
                o.drop_mut(Kind::Previews).surf.change = Change::Full;
            }
        }
    }

    /// Per frame: they fade in and out.
    pub(super) fn step_previews(&mut self, dt: f32) -> bool {
        if !self.previews.fade.is_active() {
            return false;
        }
        self.previews.fade.step(dt);
        self.dirty_previews();
        true
    }

    /// When the loop must wake for the pointer that rests or is away.
    pub fn next_preview_deadline(&self) -> Option<Duration> {
        self.previews.due().map(|due| due.saturating_duration_since(Instant::now()))
    }

    /// A click on the panel, or on the button that closes a window.
    pub(super) fn preview_press(&mut self, target: Target) {
        let (k, close) = match target {
            Target::Preview(k) => (k, false),
            Target::PreviewClose(k) => (k, true),
            _ => return,
        };
        let (Some(id), Some(b)) = (self.previews.shown.get(k as usize), self.backend.as_ref()) else { return };
        if close {
            return b.window_action(id, WinAction::Close);
        }
        b.go_to_window(id);
        self.close_previews();
    }

    /// The windows of the icon `key`, most recently used first.
    fn windows_of(&mut self, key: &str) -> Vec<String> {
        self.dock_entries().into_iter().find(|e| e.key == key).map(|e| e.windows).unwrap_or_default()
    }

    /// What the panel has of these windows: the `most` used last, in the order
    /// they were opened, so that none moves as another gets the focus.
    fn preview_windows(&self, mut ids: Vec<String>, most: usize) -> Vec<Window> {
        ids.truncate(most);
        ids.sort_by_key(|id| id.parse::<u64>().unwrap_or(u64::MAX));
        let window = |id: String| {
            let w = self.model.comp.windows.iter().find(|w| w.id == id)?;
            let name = if w.title.is_empty() { &w.app_id } else { &w.title };
            Some(Window { name: name.clone(), focused: w.focused, minimized: w.minimized, id })
        };
        ids.into_iter().filter_map(window).collect()
    }

    /// Where the surface goes for the dock of monitor `out`, how far from its
    /// side at the dock the panel is on it, and where along it the middle of
    /// the icon `key` is.
    fn preview_place(&mut self, on: &On) -> Option<(Told, u32, i32)> {
        let entries = self.dock_entries();
        let k = entries.iter().position(|e| e.key == on.key)?;
        let dock = self.dock_plan(on.out, dock::count(&entries));
        let ((ox, oy), icon) = (dock.origin(self.outs[on.out].screen(), self.dock_kept(on.out)), dock.icon(dock.start(k as u32)));
        let column = dock.edge.vertical();
        let middle = if column { oy + (icon.y + icon.h / 2) as i32 } else { ox + (icon.x + icon.w / 2) as i32 };
        // (Its shadow may lie on the dock.)
        let (off, room) = (self.dock_kept(on.out).at(dock.edge) + dock.reaches() + AWAY, dock::dock_room());
        let from = off.saturating_sub(room);
        let deep = off - from + plan::deepest(column) + room;
        let scale = self.outs[on.out].ui_scale();
        Some((Told { out: on.out, edge: dock.edge, from, deep, scale }, off - from, middle))
    }

    /// The surface as told, made if there is none; nowhere else then.
    fn place_previews(&mut self, told: Told, qh: &QueueHandle<AppState>) {
        let (Some(comp), Some(shell)) = (self.comp.as_ref(), self.layer_shell.as_ref()) else { return };
        let o = &mut self.outs[told.out];
        let d = &mut o.drops[Kind::Previews.drop_idx()];
        let anew = d.surf.surface.is_none();
        if anew {
            d.drawn_h = None;
            let id = sid(told.out, Kind::Previews);
            let surface = comp.create_surface(qh, id);
            let layer = shell.get_layer_surface(&surface, Some(&o.output), Layer::Overlay, "xiq-previews".into(), qh, id);
            surface.set_buffer_scale(1);
            (d.surf.surface, d.surf.layer) = (Some(surface), Some(layer));
        }
        if self.previews.told == Some(told) && !anew {
            return;
        }
        // (A mapped one is not moved: it is mapped anew.)
        if d.drawn_h.take().is_some() {
            d.surf.unmap();
        }
        self.previews.asked.clear();
        self.previews.told = Some(told);
        let Some(layer) = &d.surf.layer else { return };
        let (from, deep) = (up(told.from, told.scale), up(told.deep, told.scale));
        let (side, ends) = told.edge.anchors();
        layer.set_layer(Layer::Overlay);
        layer.set_anchor(side | ends);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        // (Of a margin only the one at its side counts.)
        let from = from as i32;
        if told.edge.vertical() {
            layer.set_size(deep, 0);
            layer.set_margin(0, from, 0, from);
        } else {
            layer.set_size(0, deep);
            layer.set_margin(from, 0, from, 0);
        }
    }

    pub(super) fn render_previews(&mut self, i: usize, qh: &QueueHandle<AppState>) {
        let here = self.previews.open.clone().filter(|on| on.out == i && !self.outs[i].gone);
        let placed = here.and_then(|on| Some((self.preview_place(&on)?, self.windows_of(&on.key))));
        let Some(((told, off, middle), ids)) = placed else { return self.previews_going(i, qh) };
        self.place_previews(told, qh);
        if self.outs[i].drop_mut(Kind::Previews).surf.request_map() {
            return;
        }
        let (sw, sh) = self.outs[i].screen();
        let (column, whole) = if told.edge.vertical() { (true, sh) } else { (false, sw) };
        let plan = Plan::new(ids.len(), column, whole.saturating_sub(2 * AWAY));
        let windows = self.preview_windows(ids, plan.cells.len());
        self.draw_previews(i, &plan, windows, told.corner(plan.size, off, middle, whole), qh);
    }

    /// Draws the panel with its corner there on the surface, and asks for the
    /// pictures on it.
    fn draw_previews(&mut self, i: usize, plan: &Plan, windows: Vec<Window>, (dx, dy): (u32, u32), qh: &QueueHandle<AppState>) {
        let (blur, frosted, id) = (self.blur(), AppState::frost_theme(), sid(i, Kind::Previews));
        // (Another window may have come under a pointer that rests.)
        let hover = self.pointer.filter(|p| p.kind == Kind::Previews).and_then(|p| plan.at(p.x - dx as f64, p.y - dy as f64));
        if hover.is_some() {
            self.drop_hover_target = hover;
        }
        let AppState { fonts, outs, shm, comp, fade_mgr, previews, backend, .. } = self;
        let (Some(fonts), Some(shm), Some(comp), Some(backend)) = (fonts.as_ref(), shm.as_ref(), comp.as_ref(), backend.as_ref()) else { return };
        let (items, hits) = plan.draw(&windows, hover, (dx, dy), fonts);
        let s = outs[i].ui_scale();
        let d = outs[i].drop_mut(Kind::Previews);
        d.hits = hits.into_iter().map(|(area, target)| Hit { area, track: area, target }).collect();
        let pictures = pictures(plan, &windows, (dx, dy), s);
        previews.shown = windows.into_iter().map(|w| w.id).collect();
        // Both of these come with the next commit.
        let mut news = d.surf.veil(fade_mgr.as_ref(), qh, previews.fade.value());
        if let Some(surface) = d.surf.surface.as_ref().filter(|_| previews.asked != pictures) {
            backend.show_pictures(surface, &pictures);
            previews.asked = pictures;
            news = true;
        }
        let changed = crate::ui::scene::damage(&d.surf.prev_items, &items, fonts);
        if changed.is_none() && d.drawn_h.is_some() {
            match news {
                true => d.surf.recommit(qh, id),
                false => d.surf.change = Change::Nothing,
            }
            return;
        }
        let frost = d.surf.frost(frosted, &items[..1], fonts);
        d.surf.set_blur(blur.as_ref(), comp, qh, frost);
        let (w, h) = plan.size;
        let input = vec![[dx as i32, dy as i32, w as i32, h as i32]];
        let changed = changed.filter(|_| d.drawn_h.is_some());
        let deco = N::chrome_deco();
        let mut dc = d.surf.deco.take_out();
        let committed = d.surf.present(shm, comp, qh, id, input, changed, |b, clip| {
            b.clipped(clip).fill(0);
            dc.under(&mut b.clipped(clip), &items[..1], deco, crate::ui::render::deco::Open::NONE, fonts);
            crate::ui::scene::CpuRenderer::new(fonts).render(&items, &mut b.clipped(clip));
            dc.over(&mut b.clipped(clip), deco);
        });
        d.surf.deco = dc;
        if committed {
            d.drawn_h = Some(h);
            d.surf.prev_items = items;
        }
    }

    /// What is left of them on monitor `i`: as they were, fainter and fainter,
    /// and clicks go through them.
    fn previews_going(&mut self, i: usize, qh: &QueueHandle<AppState>) {
        let AppState { outs, comp, fade_mgr, previews, .. } = self;
        let d = outs[i].drop_mut(Kind::Previews);
        d.surf.change = Change::Nothing;
        d.hits.clear();
        let fades = previews.open.is_none() && previews.fade.is_active() && fade_mgr.is_some();
        if let Some(comp) = comp.as_ref().filter(|_| fades && d.drawn_h.is_some()) {
            d.surf.let_through(comp, qh);
            d.surf.veil(fade_mgr.as_ref(), qh, previews.fade.value());
            return d.surf.recommit(qh, sid(i, Kind::Previews));
        }
        if d.drawn_h.take().is_some() {
            d.surf.unmap();
        }
        // (An unmap forgets where it was, and what was on it.)
        if previews.told.is_some_and(|t| t.out == i) {
            previews.told = None;
            previews.asked.clear();
            previews.shown.clear();
        }
    }
}

/// The places of the pictures on the surface at that UI scale.
fn pictures(plan: &Plan, windows: &[Window], (dx, dy): (u32, u32), s: f32) -> Vec<Picture> {
    let place = |r: Rect| {
        let (x, y) = (up(r.x + dx, s), up(r.y + dy, s));
        [x, y, up(r.right() + dx, s) - x, up(r.bottom() + dy, s) - y].map(|v| v as i32)
    };
    plan.cells.iter().zip(windows).map(|(cell, w)| (w.id.clone(), place(cell.picture))).collect()
}

#[cfg(test)]
#[path = "previews/tests.rs"]
mod tests;
