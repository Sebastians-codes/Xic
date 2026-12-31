//! Shows the files it is given, one at a time: the preview on its own.

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use files::desktop::Dirs;
use files::desktop::mime::MimeDb;
use files::preview::{Thumbs, view};

fn main() -> std::io::Result<()> {
    let mut arguments = std::env::args_os().skip(1).map(PathBuf::from);
    let Some(cache) = arguments.next() else {
        eprintln!("view <folder for thumbnails> <file>…");
        return Ok(());
    };
    let paths = arguments.map(std::path::absolute).collect::<Result<_, _>>()?;
    // read by the first job that asks, so that the window doesn't wait for it
    let types = LazyLock::new(|| MimeDb::load(&Dirs::from_env(|name| std::env::var_os(name))));
    view(paths, Arc::new(move |path: &Path| types.of(path)), Thumbs::new(&cache))
}
