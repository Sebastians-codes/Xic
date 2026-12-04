//! `xic-watch DIR...`: writes a line each time sources below the directories
//! have changed. It sleeps in between; `scripts/dev.sh` reads the lines.
#![deny(unsafe_code)]

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use xic::backend::inotify::Watcher;
use xic::log::{self, Level};

fn watch(directories: &[PathBuf]) -> io::Result<()> {
    let mut watcher = Watcher::new()?;
    loop {
        // Again each time, to take in directories made since.
        for directory in directories {
            watcher.add_tree(directory)?;
        }
        watcher.wait(None)?;
        let mut out = io::stdout().lock();
        writeln!(out, "changed")?;
        out.flush()?;
    }
}

fn main() -> ExitCode {
    log::init();
    let directories: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if directories.is_empty() {
        xic::log!(Level::Error, "usage: xic-watch DIR...");
        return ExitCode::from(2);
    }
    match watch(&directories) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            xic::log!(Level::Error, "{error}");
            ExitCode::FAILURE
        }
    }
}
