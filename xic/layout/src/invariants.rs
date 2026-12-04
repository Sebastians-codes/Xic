//! What must hold after every action. Tests check it after each one; debug
//! builds of xic can too.

use crate::column::FULL;
use crate::model::{Layout, WindowId, WorkspaceId};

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
        self.columns_are_sound()?;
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

    /// With nothing animating, the view target shows the focused column and
    /// leaves no blank space while columns hide.
    fn views_are_settled(&self) -> Check {
        for (i, ws) in self.workspaces.iter().enumerate() {
            let Some(screen) = self.screen_of(WorkspaceId(i)) else {
                continue;
            };
            let focused = screen.spans(ws).nth(ws.focus);
            let fullscreen = ws.focused_column().is_some_and(|c| c.fullscreen);
            let visible = focused.is_none_or(|(x, width)| match fullscreen {
                true => ws.view == screen.fullscreen_view(x),
                false => ws.view <= x && x + width <= ws.view + screen.work.size.w,
            });
            let detail = || format!("workspace {}: view {}", ws.name, ws.view);
            ensure(visible, "inv_focused_column_visible", detail)?;
            let most = (screen.strip_width(ws) - screen.work.size.w).max(0);
            let tight = fullscreen || (0..=most).contains(&ws.view);
            ensure(tight, "inv_no_blank_when_fits", detail)?;
        }
        Ok(())
    }
}
