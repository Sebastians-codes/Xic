//! `xic shot` as xic starts it: the binary with a picture as its input and a
//! trusted connection to a headless xic. Alone in its file, since a started
//! process shares the test's sockets until it is running.

mod client;

use std::fs::{self, File};
use std::io::Read;
use std::os::fd::AsFd;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use client::{Seen, TestClient, scratch, screen};
use wire::proto::wl_data_offer;
use xic::backend::child::Child;
use xic::backend::poll::never_wait;
use xic::backend::trusted;
use xic::event_loop::EventLoop;

/// Turns the server until `done`.
fn until(server: &mut EventLoop, what: &str, mut done: impl FnMut(&mut EventLoop) -> bool) {
    let start = Instant::now();
    while !done(server) {
        server.turn(Some(Duration::from_millis(1))).unwrap();
        assert!(start.elapsed() < Duration::from_secs(2), "{what}");
    }
}

/// Saves the 4×2 middle of an 8×4 picture, with `home` as its home.
fn save(server: &mut EventLoop, home: &Path) -> Child {
    let pixels = home.join("pixels");
    let words = (0..32_u32).map(|i| i * 0x0001_0203);
    fs::write(
        &pixels,
        words.flat_map(u32::to_ne_bytes).collect::<Vec<_>>(),
    )
    .unwrap();
    // Its own notifier, which must not reach the user's session.
    let bin = home.join("bin");
    fs::create_dir_all(&bin).unwrap();
    // It answers as if the button named in `$HOME/clicked` was, if there is one.
    let keep = |name: &str| {
        format!(
            "printf '%s\\n' \"$@\" >\"$HOME/{name}.part\"\nmv \"$HOME/{name}.part\" \"$HOME/{name}\"\n"
        )
    };
    // (It looks before it tells, as the button of the next may be named then.)
    let looks = "clicked=$(cat \"$HOME/clicked\" 2>/dev/null) || true\n";
    let notifier = looks.to_owned() + &keep("told") + "echo \"$clicked\"\n";
    for (name, does) in [("notify-send", notifier), ("xiq", keep("opened"))] {
        let program = bin.join(name);
        fs::write(&program, format!("#!/bin/sh\n{does}")).unwrap();
        let mut mode = fs::metadata(&program).unwrap().permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut mode, 0o755);
        fs::set_permissions(&program, mode).unwrap();
    }
    let path = std::env::var("PATH").unwrap();
    let argv = [
        env!("CARGO_BIN_EXE_xic"),
        "shot",
        "8",
        "4",
        "2",
        "1",
        "4",
        "2",
    ];
    let (child, socket) = trusted::start(&argv, |command| {
        command.stdin(Stdio::from(File::open(&pixels).unwrap()));
        command.env("HOME", home).env_remove("XDG_PICTURES_DIR");
        command.env("PATH", format!("{}:{path}", bin.display()));
        command.env("XIC_XIQ", bin.join("xiq"));
    })
    .unwrap();
    server.connect_trusted(socket).unwrap();
    child
}

fn offered(c: &TestClient) -> Option<u32> {
    c.seen.iter().rev().find_map(|e| match e {
        Seen::Selection(offer) => Some(*offer),
        _ => None,
    })?
}

/// An app with the focus, and what it is offered.
fn app(server: &mut EventLoop) -> TestClient {
    let mut app = TestClient::connect(server);
    app.get_registry();
    app.roundtrip(server);
    let shell = app.shell();
    app.clipboard(shell);
    app.open_window(server, shell);
    app
}

#[test]
fn a_screenshot_is_saved_told_of_and_pasted_until_something_else_is_copied() {
    let home = scratch("sb");
    let mut server = screen();
    let mut app = app(&mut server);
    let mut child = save(&mut server, &home);
    until(&mut server, "nothing copied", |server| {
        app.roundtrip(server);
        offered(&app).is_some()
    });
    let offer = offered(&app).unwrap();
    let (mut reader, writer) = std::io::pipe().unwrap();
    app.send(|out| wl_data_offer::req::receive(out, offer, "image/png", writer.into()));
    app.pump(&mut server);
    never_wait(reader.as_fd()).unwrap();
    let mut pasted = Vec::new();
    until(&mut server, "nothing pasted", |_| {
        reader.read_to_end(&mut pasted).is_ok()
    });
    assert_eq!(pasted[..8], *b"\x89PNG\r\n\x1a\n");
    assert_eq!(pasted[16..24], [0, 0, 0, 4, 0, 0, 0, 2]);
    until(&mut server, "nobody told", |_| home.join("told").exists());
    let told = fs::read_to_string(home.join("told")).unwrap();
    let told: Vec<_> = told.lines().collect();
    let ["--action=edit=Edit", "-i", file, "Screenshot copied", _] = told[..] else {
        panic!("{told:?}");
    };
    assert!(file.contains("/Pictures/Screenshots/xic-"), "{file}");
    assert!(fs::read(file).unwrap() == pasted);
    // It is there for as long as it can be pasted, and no longer.
    assert!(!child.has_ended());
    assert!(!home.join("opened").exists());
    fs::remove_file(home.join("told")).unwrap();
    fs::write(home.join("clicked"), "edit\n").unwrap();
    let second = save(&mut server, &home);
    until(&mut server, "still there", |_| child.has_ended());
    assert!(child.reap().unwrap().success());
    // Not while its notifier still writes here.
    until(&mut server, "nobody told", |_| home.join("told").exists());
    // Its button opens that very picture.
    until(&mut server, "not opened", |_| home.join("opened").exists());
    let told = fs::read_to_string(home.join("told")).unwrap();
    let opened = fs::read_to_string(home.join("opened")).unwrap();
    let file = told.lines().last().unwrap();
    assert_eq!(
        opened,
        format!("terminal\n--app-id\nxic.shots\nshots\n{file}\n")
    );
    drop(second);
}
