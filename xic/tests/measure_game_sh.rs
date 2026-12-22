//! `scripts/measure-game.sh` with a stand-in for xic that says a game is
//! fullscreen, or not, and writes a short trace when asked for one; `sleep`
//! does nothing.

#[path = "../src/scratch.rs"]
mod scratch;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

use scratch::Scratch;

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/measure-game.sh");

/// Two frames, a refresh apart, of a surface whose parent is committed twice
/// for each with nothing new, each on the screen 3 ms after its commit; and
/// two reads of the mouse, 40 and 90 µs after the kernel had them.
const XIC: &str = r#"#!/bin/sh
case $1 in
dump) printf 'workspace* 1 on eDP-2 view 0\n  column* auto%s\n' "$SHAPE" ;;
--version) echo "xic stand-in" ;;
trace)
    echo "$*" >>"$ASKED"
    [ "$3" = frames ] && for n in 1 2; do
        t=$((n * 6000))
        echo "[debug] frames: applied $t 1:0.1:0 7 2560x1600"
        echo "[debug] frames: applied $t 1:0.1:0 7 2560x1600"
        echo "[debug] frames: applied $t 1:1.1:1 $n 2560x1600"
        echo "[debug] frames: composed $t $n 0"
        echo "[debug] frames: shows 1:1.1:1 $n 2560x1600"
        echo "[debug] frames: sent $t $n 0"
        echo "[debug] frames: shown $n 0 $((t + 3000)) 6060000 8"
    done >>"$XIC_MEASURE_LOG"
    [ "$3" = latency ] && cat >>"$XIC_MEASURE_LOG" <<'END'
latency 1030000 evdev 1 1000000 1000000
latency 1035000 relative 1 0 1
latency 1040000 sent 1
latency 2050000 evdev 2 2000000 2040000
latency 2060000 relative 1 0 2
latency 2090000 sent 1
latency 3050000 evdev 1 3000000 3000000
latency 3060000 key 1
latency 3990000 sent 1
END
    ;;
esac
exit 0
"#;

fn program(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Runs the script in `dir` with a game that is `shape`.
fn run(dir: &Path, shape: &str, args: &[&str]) -> Output {
    let bin = dir.join("bin");
    fs::create_dir(&bin).unwrap();
    program(&bin.join("xic"), XIC);
    program(&bin.join("sleep"), "#!/bin/sh\n");
    let log = dir.join("session.log");
    fs::write(&log, "latency 1 slow of-before 0 9000000\n").unwrap();
    let path = std::env::var("PATH").unwrap();
    Command::new(SCRIPT)
        .args(args)
        .env("PATH", format!("{}:{path}", bin.display()))
        .env("XIC_BINARY", bin.join("xic"))
        .env("XIC_MEASURE_LOG", log)
        .env("XDG_CACHE_HOME", dir)
        .env("ASKED", dir.join("asked"))
        .env("SHAPE", shape)
        .output()
        .unwrap()
}

fn scratch() -> Scratch {
    Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), "mg")
}

#[test]
fn a_game_is_measured_and_the_report_kept() {
    let dir = scratch();
    let output = run(&dir, " fullscreen", &["direct"]);
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(output.status.success(), "{output:?}");
    let asked = fs::read_to_string(dir.join("asked")).unwrap();
    assert_eq!(asked, "trace 20 frames\ntrace 10 latency\n");
    assert!(said.contains("3 reports in 2 reads"), "{said}");
    assert!(said.contains("game surface 1:1.1:1"), "{said}");
    let game = said.lines().find(|l| l.contains("kernel to the game"));
    let numbers: Vec<_> = game.unwrap().split_whitespace().skip(4).collect();
    assert_eq!(numbers, ["90", "90", "90", "90"], "{said}");
    assert!(!said.contains("of-before"), "of an earlier trace: {said}");
    let kept = fs::read_dir(dir.join("xic/measure")).unwrap().next();
    let kept = fs::read_to_string(kept.unwrap().unwrap().path().join("report")).unwrap();
    assert!(said.ends_with(&kept), "{kept}");
}

#[test]
fn without_a_game_or_a_name_nothing_is_traced() {
    for (shape, args) in [
        ("", &["direct"][..]),
        (" fullscreen", &[]),
        (" fullscreen", &["../x"]),
    ] {
        let dir = scratch();
        let output = run(&dir, shape, args);
        assert!(!output.status.success(), "{shape:?} {args:?}: {output:?}");
        assert!(!dir.join("asked").exists());
    }
}
