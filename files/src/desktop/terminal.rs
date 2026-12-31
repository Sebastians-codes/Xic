//! The terminal to open: `$TERMINAL`, else the first known one installed.

use super::Dirs;
use super::run::Cmd;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Tried in this order when `$TERMINAL` names none. hyq first: it is where files
/// belongs when it is there.
pub const KNOWN: [&str; 7] = ["hyq", "ghostty", "foot", "alacritty", "kitty", "konsole", "xterm"];

/// The terminal's program.
pub fn find(dirs: &Dirs) -> Option<PathBuf> {
    let asked = dirs.terminal.as_ref().and_then(|t| dirs.which(t));
    asked.or_else(|| KNOWN.iter().find_map(|n| dirs.which(n)))
}

/// A terminal window in `folder`.
pub fn here(dirs: &Dirs, folder: &Path) -> Option<Cmd> {
    let program = find(dirs)?;
    Some(Cmd { args: in_folder(&program, folder), cwd: Some(folder.to_path_buf()), program })
}

/// `cmd` run in a new terminal window.
pub fn run_in(dirs: &Dirs, cmd: Cmd) -> Option<Cmd> {
    let program = find(dirs)?;
    let mut args = cmd.cwd.as_deref().map(|c| in_folder(&program, c)).unwrap_or_default();
    args.extend(before_command(&program).iter().map(OsString::from));
    args.push(cmd.program.into());
    args.extend(cmd.args);
    Some(Cmd { program, args, cwd: cmd.cwd })
}

fn name(terminal: &Path) -> &str {
    terminal.file_name().and_then(OsStr::to_str).unwrap_or("")
}

/// A terminal's own option beats a working folder in its settings; one without an
/// option inherits ours.
fn in_folder(terminal: &Path, folder: &Path) -> Vec<OsString> {
    let joined = |flag: &str| {
        let mut a = OsString::from(flag);
        a.push(folder);
        vec![a]
    };
    let apart = |flag: &str| vec![flag.into(), folder.into()];
    match name(terminal) {
        "ghostty" | "foot" => joined("--working-directory="),
        "alacritty" => apart("--working-directory"),
        "kitty" => apart("--directory"),
        "konsole" => apart("--workdir"),
        _ => Vec::new(),
    }
}

/// What stands between a terminal and the command it is to run.
fn before_command(terminal: &Path) -> &'static [&'static str] {
    match name(terminal) {
        "kitty" => &[],
        "wezterm" => &["start", "--"],
        _ => &["-e"],
    }
}
