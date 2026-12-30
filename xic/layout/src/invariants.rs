//! What must hold after every action. Tests check it after each one; debug
//! builds of xic can too.

use crate::column::FULL;
use crate::model::{Layout, WindowId, WorkspaceId};
use crate::strip::Screen;
use crate::workspace::Workspace;

#[derive(Debug, Clone, PartialEq)]
pub struct Violation {
    pub invariant: &'static str,
    pub detail: String,
}

type Check = Result<(), Violation>;

fn ensure(holds: bool, invariant: &'static str, detail: impl FnOnce() -> String) -> Check {
    match holds {
        true => Ok(()),
        false => Err(Violation {
            invariant,
            detail: detail(),
        }),
    }
}

impl Layout {
    /// The first invariant that doesn't hold. Later checks rely on earlier
    /// ones, so their order matters.
    pub fn check(&self) -> Result<(), Violation> {
        self.workspaces_fixed()?;
        self.windows_in_one_place()?;
        self.no_empty_columns()?;
        self.focus_is_live()?;
        self.workspaces_on_one_monitor()?;
        self.free_go_along()?;
        self.columns_are_sound()?;
        self.floats_are_sound()?;
        let carried = self.carried();
        ensure(
            carried.is_none_or(|w| self.is_floating(w)),
            "inv_carried_floats",
            || format!("{carried:?}"),
        )?;
        self.views_are_settled()
    }

    fn workspaces_fixed(&self) -> Check {
        let names = self.workspaces.iter().map(|w| &w.name);
        let same = names.eq(self.config.workspaces.iter().map(|d| &d.name));
        ensure(same, "inv_workspaces_fixed", || {
            format!(
                "{} workspaces differ from the config",
                self.workspaces.len()
            )
        })
    }

    fn windows_in_one_place(&self) -> Check {
        const NAME: &str = "inv_window_in_exactly_one_place";
        let mut seen: Vec<WindowId> = Vec::new();
        for ws in &self.workspaces {
            let tiled = ws.columns.iter().flat_map(|c| &c.windows);
            for &window in tiled.chain(&ws.floating) {
                ensure(self.contains(window), NAME, || {
                    format!("{window:?} on {} is gone", ws.name)
                })?;
                ensure(!seen.contains(&window), NAME, || {
                    format!("{window:?} is in two places")
                })?;
                seen.push(window);
            }
        }
        let minimized = self.minimized.iter().map(|m| m.window);
        for window in self.scratch.iter().copied().chain(minimized) {
            ensure(
                self.contains(window) && !seen.contains(&window),
                NAME,
                || format!("{window:?}, which is hidden, is gone or placed"),
            )?;
            seen.push(window);
        }
        let live = self.windows.len();
        ensure(seen.len() == live, NAME, || {
            format!("{live} windows, {} placed", seen.len())
        })
    }

    fn no_empty_columns(&self) -> Check {
        for ws in &self.workspaces {
            let full = ws.columns.iter().all(|c| !c.windows.is_empty());
            ensure(full, "inv_no_empty_columns", || {
                format!("workspace {}", ws.name)
            })?;
        }
        Ok(())
    }

    fn focus_is_live(&self) -> Check {
        for ws in &self.workspaces {
            let column = ws.focused_column();
            let live = match ws.columns.is_empty() {
                true => ws.focus == 0,
                false => column.is_some_and(|c| c.focused().is_some()),
            };
            let inner = ws.columns.iter().all(|c| c.focus < c.windows.len());
            ensure(live && inner, "inv_focus_is_live", || {
                format!("workspace {}", ws.name)
            })?;
        }
        Ok(())
    }

    fn workspaces_on_one_monitor(&self) -> Check {
        const NAME: &str = "inv_workspace_on_one_monitor";
        for (i, monitor) in self.monitors.iter().enumerate() {
            let hosts_any =
                (0..self.workspaces.len()).any(|ws| self.host_index(WorkspaceId(ws)) == Some(i));
            let ok = match monitor.active {
                Some(ws) => self.host_index(ws) == Some(i),
                None => !hosts_any,
            };
            ensure(ok, NAME, || {
                format!("{} shows {:?}", monitor.info.id, monitor.active)
            })?;
        }
        let current = self.monitors.get(self.focused).map(|m| m.active);
        let agrees = match current {
            Some(active) => active == Some(self.current),
            None => self.monitors.is_empty(),
        };
        ensure(agrees, NAME, || {
            format!("focus on monitor {} but {:?}", self.focused, self.current)
        })
    }

    /// A free workspace would open on the monitor with the focus.
    fn free_go_along(&self) -> Check {
        for ws in (0..self.workspaces.len()).map(WorkspaceId) {
            let host = self.host_index(ws);
            let ok = !self.is_free(ws) || host.is_none_or(|i| i == self.focused);
            ensure(ok, "inv_free_go_along", || format!("{ws:?} is on {host:?}"))?;
        }
        Ok(())
    }

    fn columns_are_sound(&self) -> Check {
        for (i, ws) in self.workspaces.iter().enumerate() {
            let screen = self.screen_of(WorkspaceId(i));
            let alone = ws.is_alone();
            for column in &ws.columns {
                let share = column.proportion(alone, &self.config);
                let fits = screen.is_none_or(|s| {
                    let limit = if column.fullscreen { s.monitor } else { s.work };
                    (1..=limit.size.w).contains(&s.column_width(column, alone))
                });
                let ok = share > 0.0 && share <= FULL && fits;
                ensure(ok, "inv_widths_positive", || {
                    format!("workspace {}: share {share}", ws.name)
                })?;
                let single = !column.fullscreen || column.windows.len() == 1;
                ensure(single, "inv_fullscreen_column_is_single", || {
                    format!("workspace {}", ws.name)
                })?;
            }
        }
        Ok(())
    }

    fn floats_are_sound(&self) -> Check {
        for (i, ws) in self.workspaces.iter().enumerate() {
            let here = ws.float_focus.is_none_or(|w| ws.floating.contains(&w));
            let taken =
                ws.float_focus.is_some() || !ws.columns.is_empty() || ws.floating.is_empty();
            ensure(here && taken, "inv_float_focus", || {
                format!("workspace {}: {:?}", ws.name, ws.float_focus)
            })?;
            let Some(screen) = self.screen_of(WorkspaceId(i)) else {
                continue;
            };
            for &window in &ws.floating {
                let rect = self.float_rect(WorkspaceId(i), window);
                let reached = rect
                    .is_some_and(|r| r.size.w > 0 && r.size.h > 0 && r.intersects(&screen.work));
                ensure(reached, "inv_float_in_reach", || {
                    format!("{window:?} on {} at {rect:?}", ws.name)
                })?;
            }
        }
        Ok(())
    }

    /// Where each view will rest shows the focused column and leaves no blank
    /// space while columns hide; with nothing moving, it is there.
    fn views_are_settled(&self) -> Check {
        for (i, ws) in self.workspaces.iter().enumerate() {
            let Some(screen) = self.screen_of(WorkspaceId(i)) else {
                continue;
            };
            // A strip fingers hold is wherever they have it.
            if self.holds(WorkspaceId(i)) {
                continue;
            }
            let view = &ws.view;
            let detail = || {
                format!(
                    "workspace {}: view {} at {}",
                    ws.name, view.target, view.offset
                )
            };
            let fullscreen = ws.focused_column().is_some_and(|c| c.fullscreen);
            let visible = column_shows(&screen, ws, fullscreen);
            let arrived = view.motion.is_some() || view.offset == view.target;
            ensure(visible && arrived, "inv_focused_column_visible", detail)?;
            let (least, most) = screen.ends(ws);
            // When all columns fit these are one: all visible, against a side.
            let empty = ws.columns.is_empty() && view.target == 0;
            let tight = fullscreen || empty || (least..=most).contains(&view.target);
            ensure(tight, "inv_no_blank_when_fits", detail)?;
        }
        Ok(())
    }
}

/// The focused column is entirely in the resting view, or as much of it as
/// fits. Only while the pointer holds the view may it be partly out, and one
/// that is fullscreen or pinned to full width never.
fn column_shows(screen: &Screen, ws: &Workspace, fullscreen: bool) -> bool {
    let Some((x, width)) = screen.spans(ws).nth(ws.focus) else {
        return true;
    };
    let (left, right) = (ws.view.target, ws.view.target + screen.work.size.w);
    if fullscreen {
        left == screen.fullscreen_view(x)
    } else if ws.view.held && !ws.focused_column().is_some_and(|c| c.pinned) {
        x < right && left < x + width
    } else {
        let narrow = width + 2 * screen.config.gaps > screen.work.size.w;
        narrow || (left <= x && x + width <= right)
    }
}
