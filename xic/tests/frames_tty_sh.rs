//! What `scripts/frames-tty.sh` does around `tty-run.sh`, with scripts
//! standing in for xic, gamescope and vkcube.

#[path = "../src/scratch.rs"]
mod scratch;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use scratch::Scratch;

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/frames-tty.sh");

/// An xic that names its monitor as xic does, says where clients connect,
/// waits a little for the game to start and ends; asked to give the
/// terminal back or to set something, it does nothing.
const XIC: &str = r#"#!/bin/sh
dir=$(dirname "$0")
[ "$1" = vt-restore ] || [ "$1" = set ] && exit 0
echo '[info] xic::backend::drm::output: monitor 0 on eDP-2: AU Optronics 0xC1A5 at 2560x1600@165.040' >&2
echo '[info] xic::backend::drm::output: monitor 1 on HDMI-A-1: ASUS VG278HV at 1920x1080@60.000' >&2
echo 'info: clients can connect with WAYLAND_DISPLAY=wayland-7' >&2
tries=0
while [ ! -s "$dir/game" ] && [ $tries -lt 100 ]; do sleep 0.02; tries=$((tries + 1)); done
exit 3
"#;

fn tool(dir: &Path, name: &str, text: &str) {
    let path = dir.join(name);
    fs::write(&path, text).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Runs the script as if on `tty`, its log in `dir`.
fn run(dir: &Path, tty: &str) -> Output {
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let game = format!("#!/bin/sh\necho \"$*\" >'{}'\n", dir.join("game").display());
    tool(&bin, "gamescope", &game);
    tool(&bin, "vkcube", "#!/bin/sh\nexit 0\n");
    tool(dir, "xic", XIC);
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let mut command = Command::new(SCRIPT);
    for name in [
        "XIC_TTY_DIRECT",
        "XIC_TTY_TIMEOUT",
        "XIC_TTY_GRACE",
        "XIC_TTY_CLIENT",
    ] {
        command.env_remove(name);
    }
    command
        .env("PATH", path)
        .env("XIC_TTY_NAME", tty)
        .env("XIC_TTY_BINARY", dir.join("xic"))
        .env("XIC_TTY_LOG", dir.join("log"))
        .env("XIC_FRAMES_SECONDS", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn rejects_a_terminal_that_is_no_virtual_one_with_tty_runs_status_and_no_report() {
    // No log at all, and one an earlier run left, which is no report of
    // this one.
    for earlier in [None, Some("[debug] frames: frame 1 0\n")] {
        let dir = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), "frames-tty-refused");
        if let Some(text) = earlier {
            fs::write(dir.join("log"), text).unwrap();
        }
        let output = run(&dir, "/dev/pts/4");
        let said = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{said}");
        assert!(said.contains("virtual terminal"), "{said}");
        assert!(!said.contains("Traceback"), "{said}");
        for name in ["log", "log.report", "log.phases", "log.sched", "log.clocks"] {
            assert!(!dir.join(name).exists(), "{name} is left");
        }
    }
}

#[test]
fn accepts_a_virtual_terminal_and_reports_on_the_log_with_xics_status() {
    let dir = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), "frames-tty-ran");
    let output = run(&dir, "/dev/tty3");
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(3), "{said}");
    assert!(!said.contains("Traceback"), "{said}");
    assert!(dir.join("log.report").exists(), "{said}");
    // The game, and gamescope around it, run at the size of the monitor the
    // focus starts on, so that its buffer can be all of the picture.
    let game = fs::read_to_string(dir.join("game")).unwrap_or_default();
    assert!(
        game.starts_with(
            "-f -W 2560 -H 1600 -w 2560 -h 1600 -- vkcube --wsi xcb --width 2560 --height 1600"
        ),
        "{game:?}"
    );
}
