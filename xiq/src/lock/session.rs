//! The boot lock's switch to another compositor: which one runs, which others
//! there are to go to, and going there. `~/.zprofile` reads the choice at the
//! login that follows.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compositor {
    Xic,
    Niri,
    Hyprland,
}

/// In the order they are offered.
const ALL: [Compositor; 3] = [Compositor::Xic, Compositor::Niri, Compositor::Hyprland];

impl Compositor {
    /// As the session file names it.
    pub fn name(self) -> &'static str {
        match self {
            Compositor::Xic => "xic",
            Compositor::Niri => "niri",
            Compositor::Hyprland => "hyprland",
        }
    }

    /// What its button says.
    pub fn label(self) -> &'static str {
        match self {
            Compositor::Xic => "Switch to xic",
            Compositor::Niri => "Switch to niri",
            Compositor::Hyprland => "Switch to Hyprland",
        }
    }

    /// What there is of it on disk, if installed.
    fn program(self, home: &Path) -> PathBuf {
        match self {
            Compositor::Xic => home.join(".local/bin/xic"),
            Compositor::Niri => PathBuf::from("/usr/bin/niri-session"),
            Compositor::Hyprland => PathBuf::from("/usr/share/wayland-sessions/hyprland-uwsm.desktop"),
        }
    }
}

/// The compositor we run in, by what it sets for its programs.
pub fn current(set: impl Fn(&str) -> bool) -> Option<Compositor> {
    if set("XIC_SOCKET") {
        Some(Compositor::Xic)
    } else if set("NIRI_SOCKET") {
        Some(Compositor::Niri)
    } else if set("HYPRLAND_INSTANCE_SIGNATURE") {
        Some(Compositor::Hyprland)
    } else {
        None
    }
}

/// The others there are to switch to; none from a compositor we do not know
/// how to end.
pub fn offered(running: Option<Compositor>, installed: impl Fn(Compositor) -> bool) -> Vec<Compositor> {
    match running {
        Some(running) => ALL.into_iter().filter(|&c| c != running && installed(c)).collect(),
        None => Vec::new(),
    }
}

/// What this session can switch to.
pub fn choices() -> Vec<Compositor> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let running = current(|name| std::env::var_os(name).is_some());
    offered(running, |c| c.program(&home).exists())
}

/// Ends xic, which started us: asked over its sockets a locked xic refuses,
/// but the signal ends it in order. The session that follows starts locked.
fn end_xic() {
    let parent = std::os::unix::process::parent_id();
    let name = std::fs::read_to_string(format!("/proc/{parent}/comm")).unwrap_or_default();
    match libc::pid_t::try_from(parent) {
        // SAFETY: no memory involved.
        Ok(pid) if name.trim() == "xic" => unsafe {
            libc::kill(pid, libc::SIGTERM);
        },
        _ => eprintln!("xiq lock: xic did not start us; not ending the session"),
    }
}

fn run(argv: &[&str]) {
    let _ = std::process::Command::new(argv[0]).args(&argv[1..]).status();
}

/// Start `to` from now on, written in `state`, and end this session: tty1 logs
/// in again and starts it, at its boot lock.
pub fn switch(to: Compositor, state: Option<PathBuf>) {
    if let Some(dir) = state {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("session"), format!("{}\n", to.name()));
    }
    match current(|name| std::env::var_os(name).is_some()) {
        Some(Compositor::Xic) => end_xic(),
        Some(Compositor::Niri) => run(&["niri", "msg", "action", "quit", "--skip-confirmation"]),
        Some(Compositor::Hyprland) => run(&["hyprctl", "dispatch", "exit"]),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_compositor_offers_the_others_installed_xic_first() {
        let all = |_| true;
        assert_eq!(offered(Some(Compositor::Niri), all), [Compositor::Xic, Compositor::Hyprland]);
        assert_eq!(offered(Some(Compositor::Xic), all), [Compositor::Niri, Compositor::Hyprland]);
        let no_xic = |c| c != Compositor::Xic;
        assert_eq!(offered(Some(Compositor::Hyprland), no_xic), [Compositor::Niri]);
    }

    #[test]
    fn nothing_is_offered_from_a_compositor_we_do_not_know() {
        assert!(offered(None, |_| true).is_empty());
        assert_eq!(current(|_| false), None);
    }

    #[test]
    fn xic_is_known_by_its_socket_even_where_another_s_variable_is_left() {
        assert_eq!(current(|n| n == "XIC_SOCKET" || n == "NIRI_SOCKET"), Some(Compositor::Xic));
        assert_eq!(current(|n| n == "NIRI_SOCKET"), Some(Compositor::Niri));
    }
}
