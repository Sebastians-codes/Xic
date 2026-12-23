//! The open windows as `xic windows` says them: what a rule is written by,
//! and which matched.

use std::fmt::Write;

use super::{Server, WindowRef};
use crate::shell::Kind;

impl Server {
    /// A line for each mapped window.
    pub fn list_windows(&self) -> String {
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
                let _ = write!(out, "app_id {:?}  title {:?}", t.app_id, t.title);
                for (is, word) in [(x11, "  x11"), (t.is_dialog(), "  dialog")] {
                    out.push_str(if is { word } else { "" });
                }
                for (at, number) in t.ruled.numbers().enumerate() {
                    out.push_str(if at == 0 { "  rules " } else { ", " });
                    let _ = write!(out, "{number}");
                }
                if self.is_game(WindowRef { client: id, xdg }) {
                    out.push_str("  game");
                }
                out.push('\n');
            }
        }
        out
    }
}
