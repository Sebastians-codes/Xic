//! The layout as text, for `xic dump` and snapshot tests. `*` marks focus.

use std::fmt::{self, Write};

use crate::arrange::each_window;
use crate::column::{Column, Width};
use crate::geom::Rect;
use crate::model::{Layout, WorkspaceId};
use crate::workspace::Workspace;

fn mark(focused: bool) -> &'static str {
    if focused { "*" } else { "" }
}

struct Area(Rect);

impl fmt::Display for Area {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Rect { loc, size } = self.0;
        write!(f, "{}x{}{:+}{:+}", size.w, size.h, loc.x, loc.y)
    }
}

fn column_line(out: &mut String, column: &Column, focused: bool) -> fmt::Result {
    write!(out, "  column{}", mark(focused))?;
    match column.width {
        Width::Auto => write!(out, " auto")?,
        Width::User(p) => write!(out, " user {p:.3}")?,
    }
    if column.pinned {
        write!(out, " pinned")?;
    }
    if column.fullscreen {
        write!(out, " fullscreen")?;
    }
    writeln!(out)
}

impl Layout {
    pub fn dump(&self) -> String {
        let mut out = String::new();
        // Writing to a String can't fail.
        let _ = self.write_dump(&mut out);
        out
    }

    fn write_dump(&self, out: &mut String) -> fmt::Result {
        for (i, m) in self.monitors.iter().enumerate() {
            let info = &m.info;
            writeln!(
                out,
                "monitor{} {} \"{}\" {} work {} shows {}",
                mark(i == self.focused),
                info.connector,
                info.id,
                Area(info.rect),
                Area(info.work),
                m.active.map_or("nothing", |ws| &self.workspaces[ws.0].name),
            )?;
        }
        for (i, ws) in self.workspaces.iter().enumerate() {
            self.write_workspace(out, WorkspaceId(i), ws)?;
        }
        if !self.scratch.is_empty() {
            writeln!(out, "scratchpad {:?}", self.scratch)?;
        }
        for (window, WorkspaceId(ws)) in self.minimized() {
            writeln!(out, "minimized {window:?} of {}", self.workspaces[ws].name)?;
        }
        Ok(())
    }

    fn write_workspace(&self, out: &mut String, id: WorkspaceId, ws: &Workspace) -> fmt::Result {
        let host = self
            .host_index(id)
            .map(|i| &self.monitors[i].info.connector);
        write!(
            out,
            "workspace{} {} on {} view {}",
            mark(id == self.current),
            ws.name,
            host.map_or("no monitor", String::as_str),
            ws.view.target,
        )?;
        if ws.view.motion.is_some() {
            write!(out, " moving from {}", ws.view.offset)?;
        }
        if ws.view.held {
            write!(out, " held")?;
        }
        writeln!(out)?;
        let mut rects = Vec::new();
        if let Some(screen) = self.screen_of(id) {
            each_window(&screen, ws, |window, rect, _| rects.push((window, rect)));
        }
        for (c, column) in ws.columns.iter().enumerate() {
            column_line(out, column, c == ws.focus)?;
            for (w, &window) in column.windows.iter().enumerate() {
                write!(out, "    {window:?}{}", mark(w == column.focus))?;
                if let Some((_, rect)) = rects.iter().find(|(id, _)| *id == window) {
                    write!(out, " {}", Area(*rect))?;
                }
                writeln!(out)?;
            }
        }
        for &window in &ws.floating {
            let focused = ws.float_focus == Some(window);
            write!(out, "  floating {window:?}{}", mark(focused))?;
            if let Some(rect) = self.float_rect(id, window) {
                write!(out, " {}", Area(rect))?;
            }
            writeln!(out)?;
        }
        Ok(())
    }
}
