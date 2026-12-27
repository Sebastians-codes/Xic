//! Dialogs keeping to the middle of their app, and on the screen, until the
//! user puts them elsewhere: any other place a float gets has no `Centred`.

use crate::floating::{Centred, Spot, bounded};
use crate::geom::{Logical, Point, Rect, Size};
use crate::model::{Layout, WindowId, WorkspaceId};

/// How far a float opens off another in its place.
const OFF: Logical = 32;

impl Layout {
    /// Where a window's parent will rest, if both are on workspace `ws`.
    fn parent_rect(&self, ws: WorkspaceId, window: WindowId) -> Option<Rect> {
        let parent = self.windows.get(window)?.parent?;
        if self.workspace_of(parent) != Some(ws) {
            return None;
        }
        let placement = self.placement(parent)?;
        let mut rect = placement.rect;
        if !placement.floating {
            let view = &self.workspaces[ws.0].view;
            rect.loc.x += view.offset - view.target;
        }
        Some(rect)
    }

    /// Puts a float that is still where it was opened back in the middle: of
    /// its parent; of the screen if it never had one; of where it is, if that
    /// parent is gone or elsewhere. Of a size that fits the screen, if its
    /// client takes one.
    fn centre(&mut self, ws: WorkspaceId, window: WindowId, wanted: Size) {
        let over = self.parent_rect(ws, window);
        let here = self.float_rect(ws, window);
        let Some(work) = self.screen_of(ws).map(|s| s.work) else {
            return;
        };
        let Some(state) = self.windows.get_mut(window) else {
            return;
        };
        let orphan = here.filter(|_| state.parent.is_some());
        let mut size = wanted;
        if wanted.w > work.size.w || wanted.h > work.size.h {
            size = state.limits.clamp(Size {
                w: wanted.w.min(work.size.w),
                h: wanted.h.min(work.size.h),
            });
        }
        let spot = Spot::centred(size, over.or(orphan).unwrap_or(work), work);
        let over = over.map(|r| r.size);
        state.spot = Some(Spot {
            centred: Some(Centred { wanted, over }),
            ..spot
        });
    }

    fn still_centred(&self, window: WindowId) -> Option<Centred> {
        self.windows.get(window)?.spot?.centred
    }

    /// The client has made a float that size, or takes others than before.
    /// False if the user has put it where it is.
    pub(super) fn centre_again(&mut self, window: WindowId, size: Option<Size>) -> bool {
        let Some(centred) = self.still_centred(window) else {
            return false;
        };
        let Some(ws) = self
            .workspace_of(window)
            .filter(|_| self.is_floating(window))
        else {
            return false;
        };
        self.centre(ws, window, bounded(size.unwrap_or(centred.wanted)));
        if let Some(state) = self.windows.get_mut(window) {
            // Its picture has jumped to that size: it does not glide there.
            state.slide = Default::default();
        }
        true
    }

    /// Has a float that was just given a spot keep to the middle from now on.
    pub(super) fn keep_centred(&mut self, window: WindowId) {
        let spot = self.windows.get_mut(window).and_then(|s| s.spot.as_mut());
        let Some(spot) = spot else {
            return;
        };
        spot.centred = Some(Centred {
            wanted: spot.size,
            over: None,
        });
        self.centre_again(window, None);
    }

    /// Puts a new float where it opens: in the middle, unless it was given
    /// another place. One that has no parent is a little off any other that
    /// lies just there, so that the one beneath still shows.
    pub(super) fn lay_new(&mut self, ws: WorkspaceId, window: WindowId, size: Size) {
        let centred = self.centre_again(window, Some(size));
        let own = self.windows.get(window).is_some_and(|s| s.parent.is_none());
        let rect = self.float_rect(ws, window);
        let work = self.screen_of(ws).map(|s| s.work);
        if let (true, Some(rect), Some(work)) = (centred && own, rect, work) {
            self.keep_clear(ws, window, rect, work);
        }
    }

    fn keep_clear(&mut self, ws: WorkspaceId, window: WindowId, mut rect: Rect, work: Rect) {
        let taken = |at: Point| {
            let mut others = self.workspaces[ws.0].floating.iter();
            others.any(|&w| {
                let place = self.float_rect(ws, w).filter(|_| w != window);
                place.is_some_and(|r| {
                    (r.loc.x - at.x).abs() < OFF / 2 && (r.loc.y - at.y).abs() < OFF / 2
                })
            })
        };
        let first = rect.loc;
        // Each step is off one more float at least, or back at the corner.
        for _ in 0..self.workspaces[ws.0].floating.len() {
            if !taken(rect.loc) {
                break;
            }
            rect.loc.x += OFF;
            rect.loc.y += OFF;
            if rect.right() > work.right() || rect.bottom() > work.bottom() {
                rect.loc = work.loc;
            }
        }
        if rect.loc != first
            && let Some(state) = self.windows.get_mut(window)
        {
            state.put(Spot::of(rect, work));
        }
    }

    /// Follows a parent, or a screen, that is of another size than it was.
    pub(crate) fn centre_floats(&mut self, ws: WorkspaceId) {
        for at in 0..self.workspaces[ws.0].floating.len() {
            let window = self.workspaces[ws.0].floating[at];
            let Some(centred) = self.still_centred(window) else {
                continue;
            };
            let over = self.parent_rect(ws, window).map(|r| r.size);
            let area = self.windows.get(window).and_then(|s| Some(s.spot?.area));
            let work = self.screen_of(ws).map(|s| s.work.size);
            if over != centred.over || area != work {
                self.centre(ws, window, centred.wanted);
            }
        }
    }
}
