//! The open windows as `xic windows` says them: what a rule is written by,
//! which matched, and where each is.

use std::fmt::Write;

use super::{Server, WindowRef};
use crate::shell::Kind;

/// What the server does not know of a window itself.
#[derive(Default)]
pub struct Whereabouts<'a> {
    /// The connector of the monitor it is on, shown there or not.
    pub monitor: Option<&'a str>,
    /// Its program's process.
    pub process: Option<u32>,
    /// What the shell calls it by.
    pub number: Option<u32>,
}

impl Server {
    /// A line for each mapped window.
    pub fn list_windows<'a>(&self, of: impl Fn(WindowRef) -> Whereabouts<'a>) -> String {
        let mut out = String::new();
        for (id, client) in self.clients.iter() {
            let x11 = self.shared.proxy == Some(id);
            for (xdg, x) in client.resources.shell.iter() {
                let Kind::Toplevel(t) = &x.kind else {
                    continue;
                };
                if !x.mapped {
                    continue;
                }
                let window = WindowRef { client: id, xdg };
                let _ = write!(out, "app_id {:?}  title {:?}", t.app_id, t.title);
                let Whereabouts {
                    monitor,
                    process,
                    number,
                } = of(window);
                if let Some(connector) = monitor {
                    let _ = write!(out, "  on {connector}");
                }
                if let Some(process) = process {
                    let _ = write!(out, "  process {process}");
                }
                if let Some(number) = number {
                    let _ = write!(out, "  window {number}");
                }
                for (is, word) in [(x11, "  x11"), (t.is_dialog(), "  dialog")] {
                    out.push_str(if is { word } else { "" });
                }
                for (at, number) in t.ruled.numbers().enumerate() {
                    out.push_str(if at == 0 { "  rules " } else { ", " });
                    let _ = write!(out, "{number}");
                }
                if self.is_game(window) {
                    out.push_str("  game");
                }
                out.push('\n');
            }
        }
        out
    }
}
