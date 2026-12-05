//! For tests of helper processes, with stand-ins on a `PATH` of their own:
//! that one does not outlive a bar that is killed, and that nothing else is
//! touched.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Which test this process is to play the bar for.
const PLAYING: &str = "XIQ_TEST_BAR";
const LIMIT: Duration = Duration::from_secs(5);

fn script(dir: &Path, name: &str, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A directory to be all of `PATH`, so that nothing of the desktop's is
/// reached: a stand-in for `program` that notes its pid and stays.
fn stand_ins(program: &str) -> PathBuf {
    // Tests of one program may run at once: each gets its own.
    static MADE: AtomicU32 = AtomicU32::new(0);
    let nth = MADE.fetch_add(1, Ordering::Relaxed);
    let name = format!("orphan-{program}-{}-{nth}", std::process::id());
    let dir = std::env::current_exe().unwrap().with_file_name(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let at = dir.display();
    script(&dir, program, &format!("echo $$ >'{at}/part' && /bin/mv '{at}/part' '{at}/pid'\nexec /bin/sleep 20"));
    dir
}

/// Whether process `pid` is still running: not once it is a zombie, or in
/// the dead state it passes through as it is collected.
fn runs(pid: i32) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"));
    stat.is_ok_and(|s| s.rsplit_once(") ").is_some_and(|(_, rest)| !rest.starts_with(['Z', 'X'])))
}

fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(start.elapsed() < LIMIT, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Whether a process nobody here started, though it is another `program`, is
/// left alone by `act`, run as `test` again in a process of its own whose
/// `pkill` and `killall` would end it as the real ones would by name.
pub fn assert_spares_strangers(test: &str, program: &str, act: impl FnOnce()) {
    if std::env::var(PLAYING).is_ok_and(|t| t == test) {
        act();
        return;
    }
    let dir = stand_ins(program);
    let mut stranger = Command::new("/bin/sleep").arg("20").spawn().unwrap();
    let by_name = format!("kill {}\nexit 0", stranger.id());
    script(&dir, "pkill", &by_name);
    script(&dir, "killall", &by_name);
    let bar = Command::new(std::env::current_exe().unwrap())
        .args([test, "--exact", "--test-threads=1"])
        .env(PLAYING, test)
        .env("PATH", &dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    // Its signal, had one been sent, has had time to arrive.
    std::thread::sleep(Duration::from_millis(50));
    let spared = stranger.try_wait().unwrap().is_none();
    let _ = stranger.kill();
    let _ = stranger.wait();
    let _ = std::fs::remove_dir_all(dir);
    assert!(bar.success(), "the bar's part failed");
    assert!(spared, "a {program} xiq never started was ended");
}

/// Runs `test` again as a process of its own, which `start`s the helper that
/// `program` names; kills that process outright and waits for the helper to
/// end. `test` is the calling test's full name.
pub fn assert_dies_with_its_parent<T>(test: &str, program: &str, start: impl FnOnce() -> T) {
    if std::env::var(PLAYING).is_ok_and(|t| t == test) {
        let _kept = start();
        std::thread::sleep(Duration::from_secs(20));
        return;
    }
    let dir = stand_ins(program);
    let mut bar = Command::new(std::env::current_exe().unwrap())
        .args([test, "--exact", "--test-threads=1"])
        .env(PLAYING, test)
        .env("PATH", &dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pid: i32 = until("the helper to start", || std::fs::read_to_string(dir.join("pid")).ok()?.trim().parse().ok());
    assert!(runs(pid), "the helper is gone already");
    bar.kill().unwrap();
    bar.wait().unwrap();
    let start = Instant::now();
    while runs(pid) && start.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(5));
    }
    let left = runs(pid);
    if left {
        // SAFETY: signals the process this test had started.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
    let _ = std::fs::remove_dir_all(dir);
    assert!(!left, "{program} outlived the bar");
}
