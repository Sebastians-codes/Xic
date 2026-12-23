//! Windows opening as something other than what they are by themselves:
//! where, how and whether with the focus, as a rule says.

use crate::column::Column;
use crate::effects::Effect;
use crate::floating::{Centred, Spot};
use crate::geom::{Point, Rect, Size};
use crate::model::{Layout, Window, WindowId, WorkspaceId};
use crate::monitor::MonitorId;

/// Where a window is to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dest {
    Workspace(WorkspaceId),
    /// Whatever that monitor shows, if it is there.
    Monitor(MonitorId),
}

/// Where a float lies on its work area, in hundredths of the room it leaves:
/// `(0, 0)` is the top left corner, `(100, 100)` the bottom right.
pub type Place = (u8, u8);

/// What a new window is to open as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opening {
    pub float: bool,
    /// Of a float; its client's own, or the one asked for.
    pub size: Size,
    pub place: Option<Place>,
    pub parent: Option<WindowId>,
    pub on: Option<Dest>,
    /// Takes the focus on its workspace.
    pub focus: bool,
}

/// What is to change of a window that is open already.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Change {
    pub float: Option<bool>,
    pub size: Option<Size>,
    pub place: Option<Place>,
    pub on: Option<Dest>,
}

impl Layout {
    fn destination(&self, dest: &Dest) -> Option<WorkspaceId> {
        match dest {
            Dest::Workspace(ws) => self.workspace(*ws).map(|_| *ws),
            Dest::Monitor(id) => {
                let found = self.monitors.iter().find(|m| m.info.id == *id);
                found.and_then(|m| m.active)
            }
        }
    }

    /// The spot of a float of `size` on `ws`: at `place`, else one that keeps
    /// to the middle, which `centre_again` then finds.
    fn spot_on(&self, ws: WorkspaceId, size: Size, place: Option<Place>) -> Spot {
        let centred = place.is_none().then_some(Centred {
            wanted: size,
            over: None,
        });
        let Some(work) = self.screen_of(ws).map(|s| s.work) else {
            return Spot {
                at: Point::default(),
                size,
                area: size,
                centred,
                far: (None, None),
                asked: size,
            };
        };
        // Told nothing of its size, a client may ask for more than fits.
        let size = Size {
            w: size.w.min(work.size.w),
            h: size.h.min(work.size.h),
        };
        let Some((x, y)) = place else {
            let spot = Spot::centred(size, work, work);
            return Spot { centred, ..spot };
        };
        let along = |room: i32, share: u8| room * i32::from(share.min(100)) / 100;
        let x = work.loc.x + along(work.size.w - size.w, x);
        let y = work.loc.y + along(work.size.h - size.h, y);
        Spot::of(Rect::new(x, y, size.w, size.h), work)
    }

    pub(super) fn open_as(&mut self, how: &Opening, out: &mut Vec<Effect>) {
        let parent = how.parent.filter(|&p| self.contains(p));
        let ws = how.on.as_ref().and_then(|d| self.destination(d));
        let ws = ws.or_else(|| parent.and_then(|p| self.workspace_of(p)));
        let ws = ws.unwrap_or(self.current);
        let window = self.windows.insert(Window {
            parent,
            ..Window::default()
        });
        if how.float {
            let spot = self.spot_on(ws, how.size, how.place);
            if let Some(state) = self.windows.get_mut(window) {
                state.spot = Some(spot);
            }
            let strip = &mut self.workspaces[ws.0];
            strip.floating.push(window);
            if how.focus {
                strip.focus_float(window);
            }
            self.centre_again(window, Some(how.size));
        } else {
            let strip = &mut self.workspaces[ws.0];
            match how.focus || strip.columns.is_empty() {
                true => strip.insert_after_focus(Column::new(window)),
                false => strip.columns.insert(strip.focus + 1, Column::new(window)),
            }
        }
        out.push(Effect::Opened(window));
    }

    pub(super) fn change(&mut self, window: WindowId, to: &Change) {
        if let Some(float) = to.float {
            // One that never floated has no place of the user's to go back to.
            let spot = self.windows.get(window).and_then(|s| s.spot);
            let new = float && spot.is_none();
            self.set_floating(window, float);
            if new && to.place.is_none() {
                self.keep_centred(window);
            }
        }
        let dest = to.on.as_ref().and_then(|d| self.destination(d));
        if let (Some(from), Some(dest)) = (self.workspace_of(window), dest)
            && from != dest
        {
            self.take_to(window, from, dest);
        }
        let Some(ws) = self.workspace_of(window) else {
            return;
        };
        if !self.is_floating(window) || (to.size.is_none() && to.place.is_none()) {
            return;
        }
        let had = self.windows.get(window).and_then(|s| s.spot);
        let Some(size) = to.size.or(had.map(|s| s.size)) else {
            return;
        };
        let spot = self.spot_on(ws, size, to.place);
        if let Some(state) = self.windows.get_mut(window) {
            state.spot = Some(spot);
        }
        self.centre_again(window, Some(size));
    }

    /// Takes a window to another workspace; the focus stays where the user is.
    fn take_to(&mut self, window: WindowId, from: WorkspaceId, to: WorkspaceId) {
        let float = self.is_floating(window);
        let source = &mut self.workspaces[from.0];
        let focused = source.float_focus == Some(window);
        source.remove_window(window);
        if focused {
            source.float_focus = source.floating.last().copied();
        }
        let target = &mut self.workspaces[to.0];
        match float {
            true => target.floating.push(window),
            false => target.insert_after_focus(Column::new(window)),
        }
    }
}
