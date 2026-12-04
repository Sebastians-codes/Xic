//! Out of descriptors, the loop stops watching the socket instead of waking
//! for it again and again. Alone in its file: the limit is per process.

mod client;

use std::fs;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use xic::event_loop::EventLoop;
use xic::server::Settings;

fn limit(soft: libc::rlim_t) -> libc::rlim_t {
    let mut now = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `now` is writable for the call.
    assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut now) }, 0);
    let old = now.rlim_cur;
    now.rlim_cur = soft;
    // SAFETY: `now` is readable for the call.
    assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &now) }, 0);
    old
}

#[test]
fn out_of_descriptors_the_loop_does_not_spin() {
    let dir =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("rtlimit-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let mut server = EventLoop::headless(Settings::default());
    let name = server.listen(&dir).unwrap().to_owned();
    let _waiting = UnixStream::connect(dir.join(name)).unwrap();
    // The next descriptor to be handed out is the first one refused.
    let probe = fs::File::open(&dir).unwrap();
    let next = std::os::fd::AsRawFd::as_raw_fd(&probe);
    drop(probe);
    let old = limit(next as libc::rlim_t);
    server.turn(Some(Duration::ZERO)).unwrap();
    let idle = server.turn(Some(Duration::ZERO)).unwrap();
    limit(old);
    assert_eq!(idle, 0, "still waking for what it cannot accept");
    assert_eq!(server.server().clients().count(), 0);
    server.frame();
    server.turn(Some(Duration::ZERO)).unwrap();
    assert_eq!(server.server().clients().count(), 1);
}
