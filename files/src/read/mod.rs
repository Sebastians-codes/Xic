//! Reading folders: sorting, filtering, watching, sizes and search.
//!
//! [`Folder::open`] reads a folder on threads of its own and keeps it up to date until it is
//! dropped. Each time there is something new to show it calls `send` with a [`Shown`]: the rows
//! as they are to be drawn, sorted and filtered already. The window only swaps the one it has:
//!
//! ```no_run
//! # use files::read::{Folder, Look, Shown};
//! # struct Msg(Shown);
//! # fn post(_: Msg) {}
//! let folder = Folder::open("/usr/bin", Look::default(), |shown| post(Msg(shown)));
//! folder.set_look(Look { filter: "zip".into(), ..Look::default() });
//! ```
//!
//! [`Search`] finds files below a folder by name or content while somebody types, and [`Count`]
//! says how much each folder below one holds.
//!
//! [`Unfolded`] shows folders below one in place, among its rows.
//!
//! With QxTui, `send` is `let sender = ui.sender(); move |s| sender.post(Msg::Shown(pane, s))`.

mod count;
mod entry;
mod folder;
mod group;
mod key;
mod lines;
mod look;
mod results;
mod search;
mod stat;
mod tree;
mod unfold;
mod watch;

pub use count::{At, Count, Counted, CountedFile, CountedFolder, FolderState, Progress, Size};
pub use entry::{Entry, Facts, Id, Kind};
pub use folder::{Folder, Shown, State};
pub use group::{Category, Group};
pub use lines::Line;
pub use look::{Filter, Look, Sort};
pub use results::Results;
pub use search::{Found, Hit, LIMIT, Query, Search, Within};
pub use unfold::Unfolded;
pub(crate) use watch::{Watch, watch as watch_folder};

/// A new empty folder for one test, beside the test program in the build folder.
#[cfg(test)]
fn place(name: &str) -> std::path::PathBuf {
    let program = std::env::current_exe().unwrap();
    let place = program.parent().unwrap().join(format!("read-{name}"));
    let _ = std::fs::remove_dir_all(&place);
    std::fs::create_dir_all(&place).unwrap();
    place
}
