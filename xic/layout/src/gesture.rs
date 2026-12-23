//! The focused strip, or a monitor's workspaces, held by fingers: it goes
//! where they go, past its ends ever less, and when let go it springs from
//! there, at their speed, to where that would have carried it.

use std::time::Duration;

use crate::actions::Vertical;
use crate::anim::Spring;
use crate::geom::Logical;
use crate::model::{Layout, WorkspaceId};
use crate::monitor::MonitorKey;
use crate::motion::Switch;
use crate::strip::Screen;
use crate::view::ViewMode;
use crate::workspace::Workspace;

/// What a swipe moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Swipe {
    Strip,
    Workspaces,
}

/// What fingers hold, and how far they have taken it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Hold {
    /// The view offset they would have it at, were there no ends.
    Strip { ws: WorkspaceId, at: f64 },
    /// How far down the shown workspace would be drawn.
    Workspaces { monitor: MonitorKey, at: f64 },
}

/// How much of the screen the rubber band can give.
const GIVE_STRIP: f64 = 0.5;
const GIVE_END: f64 = 0.3;

/// What `over` pixels past an end show as: less and less, never `limit`.
fn rubber(over: f64, limit: f64) -> f64 {
    limit * (1.0 - 1.0 / (over * 0.55 / limit + 1.0))
}

/// `at` kept within `low..=high`, but for the rubber band.
fn banded(at: f64, (low, high): (f64, f64), limit: f64) -> f64 {
    if at < low {
        low - rubber(low - at, limit)
    } else if at > high {
        high + rubber(at - high, limit)
    } else {
        at
    }
}

/// A view a strip can rest at, and the column that gives it.
#[derive(Clone, Copy)]
struct Rest {
    view: Logical,
    column: usize,
}

impl Screen<'_> {
    /// The last view that leaves no blank space.
    fn most_view(&self, ws: &Workspace) -> Logical {
        (self.strip_width(ws) - self.work.size.w).max(0)
    }

    /// Where a strip let go to come to `aim` rests: at a column's edge, or
    /// its middle in the centred mode, whichever is nearest.
    fn rest_near(&self, ws: &Workspace, aim: f64) -> Option<Rest> {
        let most = self.most_view(ws);
        let gaps = self.config.gaps;
        let spans = self.spans(ws).zip(&ws.columns).enumerate();
        let rests = spans.flat_map(|(column, ((x, width), held))| {
            let views = if held.fullscreen {
                [self.fullscreen_view(x); 2]
            } else if self.config.view_mode == ViewMode::Center {
                [(x - (self.work.size.w - width) / 2).clamp(0, most); 2]
            } else {
                [x - gaps, x + width + gaps - self.work.size.w].map(|v| v.clamp(0, most))
            };
            views.map(|view| Rest { view, column })
        });
        // Of two columns resting at one view, the one further from the focus:
        // the one the fingers brought in.
        let far = |rest: &Rest| (f64::from(rest.view) - aim).abs();
        let new = |rest: &Rest| rest.column.abs_diff(ws.focus);
        rests.min_by(|a, b| far(a).total_cmp(&far(b)).then(new(b).cmp(&new(a))))
    }

    /// Whether the focused column is wholly in sight at `view`.
    fn focus_in_sight(&self, ws: &Workspace, view: Logical) -> bool {
        let fullscreen = ws.focused_column().is_some_and(|c| c.fullscreen);
        let found = self.spans(ws).nth(ws.focus);
        !fullscreen && found.is_some_and(|(x, w)| view <= x && x + w <= view + self.work.size.w)
    }
}

impl Layout {
    pub(crate) fn grab(&mut self, what: Swipe) {
        self.release_hold();
        let monitor = self.monitors.get(self.focused);
        self.hold = match (what, monitor) {
            (_, None) => None,
            (Swipe::Strip, Some(_)) => {
                let ws = self.current;
                let view = &mut self.workspaces[ws.0].view;
                view.motion = None;
                let at = f64::from(view.offset);
                Some(Hold::Strip { ws, at })
            }
            (Swipe::Workspaces, Some(monitor)) => {
                // One still settling is taken where it is.
                let at = monitor.switch.map_or(0.0, |s| f64::from(s.away));
                let monitor = monitor.key;
                Some(Hold::Workspaces { monitor, at })
            }
        };
        self.follow_workspaces();
    }

    /// Whether fingers hold this workspace's strip.
    pub(crate) fn holds(&self, ws: WorkspaceId) -> bool {
        matches!(self.hold, Some(Hold::Strip { ws: held, .. }) if held == ws)
    }

    pub(crate) fn drag(&mut self, by: f64) {
        match &mut self.hold {
            // The strip goes with the fingers: its view the other way.
            Some(Hold::Strip { at, .. }) => *at -= by,
            Some(Hold::Workspaces { at, .. }) => *at += by,
            None => return,
        }
        self.follow_workspaces();
    }

    /// Lets go without settling: whatever comes next says where things are.
    pub(crate) fn release_hold(&mut self) {
        if let Some(Hold::Workspaces { .. }) = self.hold.take() {
            for monitor in &mut self.monitors {
                monitor.switch = monitor.switch.filter(|s| s.spring.is_some());
            }
        }
    }

    /// Where the view of a held strip is shown.
    pub(crate) fn held_offset(&self, ws: WorkspaceId, screen: &Screen<'_>) -> Option<Logical> {
        let Some(Hold::Strip { ws: held, at }) = self.hold else {
            return None;
        };
        let strip = &self.workspaces[ws.0];
        let most = f64::from(screen.most_view(strip));
        let limit = f64::from(screen.work.size.w) * GIVE_STRIP;
        (held == ws).then(|| banded(at, (0.0, most), limit).round() as Logical)
    }

    /// The monitor of the held workspaces, its height, how far they are
    /// drawn and the one coming into sight.
    fn held_workspaces(&self) -> Option<(usize, f64, f64, Option<WorkspaceId>)> {
        let Some(Hold::Workspaces { monitor, at }) = self.hold else {
            return None;
        };
        let index = self.monitors.iter().position(|m| m.key == monitor)?;
        let shown = self.monitors[index].active?;
        let height = f64::from(self.monitors[index].info.rect.size.h);
        // Dragged up, the one below comes.
        let to = match at < 0.0 {
            true => Vertical::Down,
            false => Vertical::Up,
        };
        let next = self.beside(index, shown, to).filter(|_| at != 0.0);
        let (end, limit) = match next {
            Some(_) => (height, height * GIVE_END),
            None => (0.0, height * GIVE_END),
        };
        Some((index, height, banded(at, (-end, end), limit), next))
    }

    /// Draws the held workspaces where the fingers have them.
    fn follow_workspaces(&mut self) {
        let Some((index, _, away, from)) = self.held_workspaces() else {
            return;
        };
        self.monitors[index].switch = Some(Switch {
            from,
            spring: None,
            away: away.round() as Logical,
            down: away > 0.0,
        });
    }

    pub(crate) fn let_go(&mut self, velocity: f64, throw: Duration, now: Duration) {
        match self.hold {
            Some(Hold::Strip { ws, at }) => self.settle_strip(ws, at, -velocity, throw, now),
            Some(Hold::Workspaces { at, .. }) => self.settle_workspaces(at, velocity, throw, now),
            None => {}
        }
        self.hold = None;
    }

    fn settle_strip(
        &mut self,
        id: WorkspaceId,
        at: f64,
        velocity: f64,
        throw: Duration,
        now: Duration,
    ) {
        let Some(screen) = self.screen_of(id) else {
            return;
        };
        let ws = &self.workspaces[id.0];
        let Some(from) = self.held_offset(id, &screen) else {
            return;
        };
        // Past an end the band pulls back, whatever the fingers did.
        let inside = (0.0..=f64::from(screen.most_view(ws))).contains(&at);
        let velocity = if inside { velocity } else { 0.0 };
        let aim = at + velocity * throw.as_secs_f64();
        let Some(rest) = screen.rest_near(ws, aim) else {
            return;
        };
        let keeps =
            screen.config.view_mode != ViewMode::Center && screen.focus_in_sight(ws, rest.view);
        let stiffness = self.config.spring_stiffness;
        let spring = Spring::new(
            f64::from(from),
            velocity,
            f64::from(rest.view),
            stiffness,
            now,
        );
        let ws = &mut self.workspaces[id.0];
        if !keeps {
            ws.focus = rest.column;
        }
        ws.view.follow();
        ws.view.target = rest.view;
        ws.view.motion = spring.sample(now).map(|_| spring);
    }

    fn settle_workspaces(&mut self, at: f64, velocity: f64, throw: Duration, now: Duration) {
        let Some((index, height, away, next)) = self.held_workspaces() else {
            return;
        };
        let inside = next.is_some() && at.abs() <= height;
        let velocity = if inside { velocity } else { 0.0 };
        let aim = at + velocity * throw.as_secs_f64();
        let far = aim * at > 0.0 && aim.abs() > height / 2.0;
        let Some(shown) = self.monitors[index].active else {
            return;
        };
        // What is shown, what leaves and how far the shown one has to go.
        let (from, away) = match next.filter(|_| far) {
            Some(next) => {
                if index == self.focused {
                    self.current = next;
                }
                let monitor = &mut self.monitors[index];
                (monitor.active, monitor.showing) = (Some(next), Some(next));
                (Some(shown), away - height * at.signum())
            }
            None => (next, away),
        };
        let spring = Spring::new(away, velocity, 0.0, self.config.spring_stiffness, now);
        let animate = self.config.animate_windows && spring.sample(now).is_some();
        // The leaving one is above if the shown one has yet to come down to
        // it, or, going back, if the other was above.
        let down = if far && next.is_some() {
            at < 0.0
        } else {
            at > 0.0
        };
        self.monitors[index].switch = animate.then_some(Switch {
            from,
            spring: Some(spring),
            away: away.round() as Logical,
            down,
        });
    }
}
