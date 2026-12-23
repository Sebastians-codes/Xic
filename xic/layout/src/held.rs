//! What each row of the overview covers: its monitor, and sideways what of
//! its strip and floats lies beyond, gliding after them as they change.

use std::time::Duration;

use crate::anim::Spring;
use crate::arrange::each_window;
use crate::geom::Rect;
use crate::model::{Layout, WorkspaceId};

/// The left and right a row covers, from its monitor's left: on their way
/// to `aim` as its windows slide to their places.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Held {
    at: [f64; 2],
    aim: [f64; 2],
    pub(crate) springs: Option<[Spring; 2]>,
}

impl Layout {
    /// What the row is drawn as covering now.
    pub(crate) fn held(&self, ws: WorkspaceId) -> Option<Rect> {
        let Some(held) = self.workspaces[ws.0].held else {
            return self.extent(ws);
        };
        let monitor = self.screen_of(ws)?.monitor;
        let [left, right] = held.at.map(|x| x.round() as i32);
        let at = monitor.loc.x + left;
        Some(Rect::new(at, monitor.loc.y, right - left, monitor.size.h))
    }

    /// Moves what a row covers on to `now`, after what it has at rest unless
    /// `still`.
    pub(crate) fn hold_row(&mut self, ws: WorkspaceId, still: bool, now: Duration) {
        let (Some(rect), Some(screen)) = (self.extent(ws), self.screen_of(ws)) else {
            return;
        };
        let (origin, width) = (screen.monitor.loc.x, screen.monitor.size.w);
        // Under the fingers the strip goes where it is taken, and the row
        // with it: a spring that started anew each tick would stand still.
        let tied = self.holds(ws);
        let view = self.workspaces[ws.0].view.motion;
        let view = view.and_then(|m| m.sample(now)).map_or(0.0, |at| at.1);
        let aim = [rect.loc.x, rect.right()].map(|x| f64::from(x - origin));
        let mut held = self.workspaces[ws.0].held.unwrap_or(Held {
            at: aim,
            aim,
            springs: None,
        });
        if tied {
            (held.at, held.aim, held.springs) = (aim, aim, None);
        } else if held.aim != aim && !still {
            let speed = held.springs.and_then(|s| {
                let at = s.map(|s| s.sample(now));
                Some([at[0]?.1, at[1]?.1])
            });
            // Let go of with a flick, the view is moving as the row sets off:
            // so are the row's ends that lie on the strip's.
            let edge = [0.0, f64::from(width)];
            let flung = [0, 1].map(|i| if aim[i] == edge[i] { 0.0 } else { -view });
            let speed = speed.unwrap_or(flung);
            held.aim = aim;
            let stiffness = self.config.spring_stiffness;
            let toward = |i: usize| Spring::new(held.at[i], speed[i], aim[i], stiffness, now);
            held.springs = self.config.animate_windows.then(|| [toward(0), toward(1)]);
            if held.springs.is_none() {
                held.at = aim;
            }
        }
        if let Some(springs) = held.springs {
            let at = springs.map(|s| s.sample(now));
            if at == [None; 2] {
                (held.at, held.springs) = (held.aim, None);
            } else {
                held.at = [0, 1].map(|i| at[i].map_or(held.aim[i], |a| a.0));
            }
        }
        self.workspaces[ws.0].held = Some(held);
    }

    /// Lets go of what the rows covered: the next overview starts from rest.
    pub(crate) fn drop_rows(&mut self) {
        self.workspaces.iter_mut().for_each(|w| w.held = None);
    }

    /// What a workspace's row covers at full size: its monitor, and sideways
    /// what of its strip and floats lies beyond.
    pub(crate) fn extent(&self, ws: WorkspaceId) -> Option<Rect> {
        let screen = self.screen_of(ws)?;
        let (mut left, mut right) = (screen.monitor.loc.x, screen.monitor.right());
        let mut take = |rect: Rect| {
            (left, right) = (left.min(rect.loc.x), right.max(rect.right()));
        };
        let strip = &self.workspaces[ws.0];
        // Where the view is going, not where it is on the way there: the row
        // is sprung alongside it, and an aim that moves would be chased.
        let to_come = strip.view.offset - strip.view.target;
        each_window(&screen, strip, |_, mut rect, _| {
            rect.loc.x += to_come;
            take(rect);
        });
        let resting = strip
            .floating
            .iter()
            .filter(|&&w| !self.carried_small_is(w));
        resting
            .filter_map(|&w| self.float_rect(ws, w))
            .for_each(take);
        let Rect { loc, size } = screen.monitor;
        Some(Rect::new(left, loc.y, right - left, size.h))
    }
}
