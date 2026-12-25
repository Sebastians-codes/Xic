//! The frame on the picture: what of it the copy shows, for all of the clip
//! or for a part of it, pulled along and by its corners.

use super::view::Page;
use super::*;
use crate::services::xlip::frame::{Area, CLOSEST, EASES};

/// How close it can be stepped to.
const STEPS: [f64; 12] = [1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, CLOSEST];
/// Its middle this near to the picture's is meant to be there.
const MIDDLE_PX: f64 = 8.0;

impl Panel {
    /// All of the picture is shown, with the frame on it.
    pub(super) fn frames(&self) -> bool {
        self.tab == Tab::Picture && !self.large
    }

    /// The size of what the player shows.
    pub(super) fn pictured(&self, of: &Source) -> (u32, u32) {
        if self.frames() { (of.w, of.h) } else { self.edit(of).size(of) }
    }

    /// The part whose frame is set: the one picked, or the one that is there.
    fn zoom_here_is(&self, edit: &Edit) -> Option<usize> {
        let at = self.looked_at();
        let picked = self.block.filter(|&k| k < edit.zooms.len());
        picked.or_else(|| edit.zooms.iter().position(|z| (z.from..z.to).contains(&at)))
    }

    /// The frame to be seen now.
    fn framed(&self, edit: &Edit, of: &Source) -> Area {
        match self.block.and_then(|k| edit.zooms.get(k)).filter(|_| !self.playing) {
            Some(zoom) => edit.area(zoom, of),
            None => edit.seen(of, self.looked_at()),
        }
    }

    /// The part that is seen is the one meant.
    fn pick_here(&mut self) {
        if let Some(of) = self.source().filter(|_| self.block.is_none()) {
            self.block = self.zoom_here_is(&self.edit(&of));
        }
    }

    /// What is held of it.
    pub(super) fn grab_frame(&mut self, act: Act, x: f64, y: f64) -> Option<Hold> {
        let of = self.source()?;
        self.pick_here();
        let edit = self.edit(&of);
        let area = self.framed(&edit, &of);
        Some(match act {
            Act::FrameCorner(k) => {
                // The corner across from it stays.
                let right = matches!(k, 1 | 2);
                let low = k >= 2;
                Hold::FrameCorner(if right { area.x } else { area.x + area.w }, if low { area.y } else { area.y + area.h })
            }
            _ => {
                let (mx, my) = area.middle();
                Hold::Frame { mx, my, x, y, moved: false }
            }
        })
    }

    /// Puts it about `middle`, `by` closer than the largest.
    fn put_frame(&mut self, middle: (f64, f64), by: f64) {
        let block = self.block;
        self.change(|e, of| {
            let all = (of.w as f64, of.h as f64);
            let by = by.clamp(1.0, CLOSEST);
            let share = |a: Area| (a.middle().0 / all.0, a.middle().1 / all.1);
            // Where it can be, not where it was pulled: back again it follows
            // at once.
            if let Some(mut zoom) = block.and_then(|k| e.zooms.get(k)).copied() {
                (zoom.x, zoom.y, zoom.by) = (middle.0 / all.0, middle.1 / all.1, by);
                (zoom.x, zoom.y) = share(e.area(&zoom, of));
                e.zooms[block.unwrap_or(0)] = zoom;
            } else {
                (e.frame.x, e.frame.y, e.frame.by) = (middle.0 / all.0, middle.1 / all.1, by);
                (e.frame.x, e.frame.y) = share(e.base(of));
            }
        });
    }

    /// How much closer it is, and the size it has at once.
    fn closeness(&self, of: &Source) -> (f64, (f64, f64)) {
        let edit = self.edit(of);
        let by = self.block.and_then(|k| edit.zooms.get(k)).map_or(edit.frame.by, |z| z.by);
        let area = self.framed(&edit, of);
        (by, (area.w * by, area.h * by))
    }

    /// The pointer holds it at `x`, `y` over the picture at `r`.
    pub(super) fn pull_frame(&mut self, hold: Hold, r: Rect, x: f64, y: f64) {
        let Some(of) = self.source() else { return };
        let one = of.w as f64 / r.w.max(1) as f64;
        let (by, most) = self.closeness(&of);
        match hold {
            Hold::Frame { mx, my, x: x0, y: y0, .. } => {
                let keep = |at: f64, middle: f64| if (at - middle).abs() < MIDDLE_PX * one { middle } else { at };
                let to = (keep(mx + (x - x0) * one, of.w as f64 / 2.0), keep(my + (y - y0) * one, of.h as f64 / 2.0));
                self.put_frame(to, by);
            }
            Hold::FrameCorner(ox, oy) => {
                let (px, py) = ((x - r.x as f64) * one, (y - r.y as f64) * one);
                let ratio = most.0 / most.1;
                let (right, low) = (px >= ox, py >= oy);
                let room = |at: f64, up: bool, all: u32| if up { all as f64 - at } else { at };
                let largest = most.0.min(room(ox, right, of.w)).min(room(oy, low, of.h) * ratio);
                let w = (px - ox).abs().max((py - oy).abs() * ratio).min(largest).max(most.0 / CLOSEST);
                let side = |at: f64, up: bool, long: f64| if up { at + long / 2.0 } else { at - long / 2.0 };
                self.put_frame((side(ox, right, w), side(oy, low, w / ratio)), most.0 / w);
            }
            _ => {}
        }
    }

    /// Closer, or further away, by so many steps of the wheel.
    pub(super) fn wheel_frame(&mut self, steps: i32) {
        let Some(of) = self.source() else { return };
        self.pick_here();
        let (by, _) = self.closeness(&of);
        let middle = self.framed(&self.edit(&of), &of).middle();
        self.put_frame(middle, by * 1.08f64.powi(steps));
    }
}

impl AppState {
    /// The pointer goes to `x`, `y` with the frame, or a corner of it, which
    /// is over the picture at `r`.
    pub(super) fn frame_motion(&mut self, hold: Hold, r: Rect, x: f64, y: f64) {
        let mut hold = hold;
        if let Hold::Frame { x: x0, y: y0, moved: false, .. } = hold {
            if (x - x0).hypot(y - y0) < DRAG_PX {
                return;
            }
            // What plays would go on under it.
            self.pause();
            let grabbed = self.xlip.panel.as_mut().and_then(|p| p.grab_frame(Act::Frame, x0, y0));
            let Some(Hold::Frame { mx, my, .. }) = grabbed else { return };
            hold = Hold::Frame { mx, my, x: x0, y: y0, moved: true };
        }
        if let Some(p) = self.xlip.panel.as_mut() {
            p.hold = Some((hold, r));
            p.pull_frame(hold, r, x, y);
        }
        self.dirty_xlip();
    }

    /// What is done to the frame, and to what comes and goes.
    pub(super) fn frame_act(&mut self, act: Act) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let Some(of) = p.source() else { return };
        match act {
            Act::Shape(k) => {
                p.block = None;
                p.change(|e, _| e.frame.shape = k);
            }
            Act::Whole => {
                p.block = None;
                p.change(|e, _| e.frame.whole = !e.frame.whole);
            }
            Act::FrameBy(up) => {
                p.pick_here();
                let (by, _) = p.closeness(&of);
                let to = if up { STEPS.into_iter().find(|s| *s > by + 1e-6) } else { STEPS.into_iter().rev().find(|s| *s < by - 1e-6) };
                let middle = p.framed(&p.edit(&of), &of).middle();
                p.put_frame(middle, to.unwrap_or(by));
            }
            Act::Ease(up) => {
                let k = p.block;
                p.change(|e, _| {
                    if let Some(zoom) = k.and_then(|k| e.zooms.get_mut(k)) {
                        zoom.ease = stepped(&EASES, Some(zoom.ease), up).unwrap_or(0);
                    }
                });
            }
            Act::BlockGone => p.remove_block(),
            _ => {}
        }
    }
}

/// The frame over the picture at `r`, with what it leaves out darkened.
pub fn draw(page: &mut Page, p: &Panel, of: &Source, r: Rect) {
    let edit = p.edit(of);
    let area = p.framed(&edit, of);
    let one = r.w as f64 / of.w.max(1) as f64;
    let x = |at: f64| r.x + ((at * one).round() as u32).min(r.w);
    let y = |at: f64| r.y + ((at * one).round() as u32).min(r.h);
    let (x0, y0, x1, y1) = (x(area.x), y(area.y), x(area.x + area.w), y(area.y + area.h));
    let out = [0, 0, 0, 165];
    page.panel(Rect::new(r.x, r.y, r.w, y0 - r.y), out, 0.0);
    page.panel(Rect::new(r.x, y1, r.w, r.bottom() - y1), out, 0.0);
    page.panel(Rect::new(r.x, y0, x0 - r.x, y1 - y0), out, 0.0);
    page.panel(Rect::new(x1, y0, r.right() - x1, y1 - y0), out, 0.0);
    let held = matches!(p.hold, Some((Hold::Frame { .. } | Hold::FrameCorner(..), _)));
    let (w, h) = (x1 - x0, y1 - y0);
    let line = [255, 255, 255, if held || page.over(Act::Frame) { 255 } else { 190 }];
    for side in [Rect::new(x0, y0, w, 2), Rect::new(x0, y1.saturating_sub(2), w, 2), Rect::new(x0, y0, 2, h), Rect::new(x1.saturating_sub(2), y0, 2, h)] {
        page.panel(side, line, 0.0);
    }
    if held {
        // By thirds, for what is to be where.
        for k in [1, 2] {
            page.panel(Rect::new(x0 + w * k / 3, y0, 1, h), [255, 255, 255, 90], 0.0);
            page.panel(Rect::new(x0, y0 + h * k / 3, w, 1), [255, 255, 255, 90], 0.0);
        }
    }
    // All of it is seen: there is nothing to be pulled.
    if !(edit.is_whole() && p.zoom_here_is(&edit).is_none()) {
        for (k, (cx, cy)) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].into_iter().enumerate() {
            let act = Act::FrameCorner(k as u8);
            let d = if page.over(act) { 14 } else { 10 };
            let at = Rect::new(cx.saturating_sub(d / 2).clamp(r.x, r.right() - d), cy.saturating_sub(d / 2).clamp(r.y, r.bottom() - d), d, d);
            page.panel(at, N::fg(), 3.0);
            page.hit(Rect::new(at.x.saturating_sub(5).max(r.x), at.y.saturating_sub(5).max(r.y), d + 8, d + 8), r, act);
        }
    }
    page.hit(r, r, Act::Frame);
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, edit_of, hit, OF};
    use super::*;

    fn framing(shape: u8) -> AppState {
        let mut app = app(1);
        app.xlip_act(Tab::Picture.act());
        app.xlip_act(Act::Shape(shape));
        app
    }

    /// Presses the middle of what `act` is on, goes on by shares of the
    /// picture and lets go.
    fn pull(app: &mut AppState, act: Act, dx: f64, dy: f64) {
        let on = hit(app, act);
        let (x, y) = (on.area.x as f64 + on.area.w as f64 / 2.0, on.area.y as f64 + on.area.h as f64 / 2.0);
        app.xlip_press(on, x, y);
        app.xlip_motion(x + dx * on.track.w as f64, y + dy * on.track.h as f64);
        app.xlip_release();
    }

    #[test]
    fn the_frame_goes_with_the_pointer_and_no_further_than_the_picture() {
        let mut app = framing(2);
        pull(&mut app, Act::Frame, 0.1, 0.0);
        let near = |a: f64, b: f64| (a - b).abs() < 0.01;
        assert!(near(edit_of(&app).frame.x, 0.6), "{:?}", edit_of(&app).frame);
        // Far past the edge and a little back is that little from the edge.
        pull(&mut app, Act::Frame, 3.0, 0.0);
        pull(&mut app, Act::Frame, -0.1, 0.0);
        let base = edit_of(&app).base(&OF);
        assert!(near((base.x + base.w) / 2560.0, 0.9), "{base:?}");
        // Near the middle, the middle is meant.
        let back = 0.5 - edit_of(&app).frame.x + 0.005;
        pull(&mut app, Act::Frame, back, 0.0);
        assert_eq!(edit_of(&app).frame.x, 0.5);
    }

    #[test]
    fn a_corner_makes_it_smaller_with_the_one_across_in_its_place() {
        let mut app = framing(3);
        let before = edit_of(&app).base(&OF);
        pull(&mut app, Act::FrameCorner(2), -0.3125, -0.5);
        let (edit, now) = (edit_of(&app), edit_of(&app).base(&OF));
        assert!((now.x - before.x).abs() < 2.0 && now.y < 1.0 && (now.w - 800.0).abs() < 20.0 && (now.w - now.h).abs() < 1e-6, "{now:?}");
        assert!((edit.frame.by - 2.0).abs() < 0.05);
        // Out again it is no larger than fits.
        pull(&mut app, Act::FrameCorner(2), 1.0, 1.0);
        assert!((edit_of(&app).base(&OF).w - 1600.0).abs() < 1.0);
    }

    #[test]
    fn a_part_has_a_frame_of_its_own() {
        let mut app = framing(0);
        app.xlip.panel.as_mut().unwrap().add_block(5.0, Some(10.0));
        pull(&mut app, Act::Frame, -0.25, 0.0);
        app.xlip_act(Act::FrameBy(true));
        let edit = edit_of(&app);
        assert!(edit.frame == Default::default() && edit.zooms[0].x < 0.4 && edit.zooms[0].by == 2.5, "{edit:?}");
        app.xlip_key(Key::Escape);
        assert!(app.xlip.panel.as_ref().unwrap().block.is_none() && app.xlip.panel.as_ref().unwrap().tab == Tab::Picture);
        // A press on its frame, while it is seen, picks it again.
        app.xlip.panel.as_mut().unwrap().at = 7.0;
        pull(&mut app, Act::Frame, 0.0, 0.1);
        assert_eq!(app.xlip.panel.as_ref().unwrap().block, Some(0));
        assert!(edit_of(&app).zooms[0].y > 0.55 && edit_of(&app).frame == Default::default());
    }

    #[test]
    fn a_click_on_the_picture_plays_it_as_anywhere() {
        let mut app = framing(2);
        app.xlip.worker = Worker::spawn();
        pull(&mut app, Act::Frame, 0.0, 0.0);
        assert!(app.xlip.panel.as_ref().unwrap().playing && edit_of(&app).frame.x == 0.5);
    }

    #[test]
    fn elsewhere_the_player_has_the_shape_of_the_copy() {
        let mut app = framing(2);
        let of = OF;
        assert_eq!(app.xlip.panel.as_ref().unwrap().pictured(&of), (2560, 1600));
        app.xlip_act(Tab::Edit.act());
        assert_eq!(app.xlip.panel.as_ref().unwrap().pictured(&of), (900, 1600));
        let r = hit(&app, Act::Player).area;
        assert!((r.w as f64 / r.h as f64 - 0.5625).abs() < 0.02, "{r:?}");
    }
}
