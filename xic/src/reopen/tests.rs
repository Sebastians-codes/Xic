use layout::{Fill, Horizontal, Lying, Point, Size, Width};

use super::*;

fn window(app: &str, stand: Stand) -> Window {
    Window {
        app: app.into(),
        process: 0,
        workspace: "web".into(),
        stand,
        fullscreen: false,
        focused: false,
    }
}

const TILED: Stand = Stand::Tiled {
    column: 2,
    row: 1,
    width: Width::User(1.0 / 3.0),
    pinned: true,
    share: Some(0.7),
};

fn session() -> Session {
    let lying = Lying {
        at: Point { x: -5, y: 40 },
        size: Size { w: 640, h: 480 },
        area: Size { w: 2560, h: 1560 },
    };
    let screen = MonitorId::new("ACME Corp.", "50% wide", "");
    Session {
        shown: vec![(screen.clone(), "web".into())],
        homes: vec![("web".into(), screen.clone()), ("två".into(), screen)],
        focus: Some("web".into()),
        windows: vec![
            window("org.example.one", TILED),
            Window {
                process: 1,
                fullscreen: true,
                focused: true,
                ..window(
                    "with space\nand line",
                    Stand::Tiled {
                        column: 0,
                        row: 0,
                        width: Width::Auto,
                        pinned: false,
                        share: None,
                    },
                )
            },
            window(
                "float",
                Stand::Floating {
                    rank: 3,
                    lying,
                    fill: None,
                    scratched: true,
                },
            ),
            window(
                "filled",
                Stand::Floating {
                    rank: 4,
                    lying,
                    fill: Some(Fill::Half(Horizontal::Left)),
                    scratched: true,
                },
            ),
            window(
                "plain",
                Stand::Floating {
                    rank: 5,
                    lying,
                    fill: Some(Fill::All),
                    scratched: false,
                },
            ),
            window("hidden", Stand::Scratchpad { rank: 0, lying }),
        ],
        programs: vec![(1, b"/opt/an app/\xff".to_vec())],
    }
}

fn written(session: &Session) -> String {
    let mut out = String::new();
    write(session, &mut out);
    for (number, path) in &session.programs {
        program(*number, path, &mut out);
    }
    end(&mut out);
    out
}

#[test]
fn what_is_written_is_read_back() {
    assert_eq!(parse(&written(&session())), Ok(session()));
    let nothing = Session::default();
    assert_eq!(parse(&written(&nothing)), Ok(nothing));
}

#[test]
fn an_app_id_cannot_pass_for_another_line() {
    let text = written(&session());
    assert!(text.contains("window with%20space%0Aand%20line 1 web fullscreen,focused"));
    assert!(text.is_ascii());
}

#[test]
fn rejects_a_text_cut_anywhere() {
    let text = written(&session());
    for at in 0..text.len() - 1 {
        assert!(parse(&text[..at]).is_err(), "cut at {at}");
    }
}

#[test]
fn rejects_another_version_and_what_follows_the_end() {
    let text = written(&session());
    assert_eq!(
        parse(&text.replace("xic-reopen 1", "xic-reopen 2")),
        Err(Damaged(1))
    );
    assert!(parse(&(text + "end\n")).is_err());
}

#[test]
fn rejects_damaged_lines() {
    let good = "window a 0 web - tiled 0 0 auto - auto";
    let read = |line: &str| parse(&format!("xic-reopen 1\n{line}\nend\n"));
    assert!(read(good).is_ok());
    // As written before a float could be put against an edge.
    assert!(read("window a 0 web - floating 0 1 2 3 4 5 6 scratchpad").is_ok());
    for bad in [
        "window",
        "window % 0 web - tiled 0 0 auto - auto",
        "window a -1 web - tiled 0 0 auto - auto",
        "window a 0 web maximized tiled 0 0 auto - auto",
        "window a 0 web - tiled 0 0 NaN - auto",
        "window a 0 web - tiled 0 0 auto - inf",
        "window a 0 web - tiled 0 0 auto - auto more",
        "window a 0 web - floating 0 1 2 3 4 5 -",
        "window a 0 web - floating 0 1 2 3 4 5 6 up",
        "window a 0 web - floating 0 1 2 3 4 5 6 left,right",
        "window a 0 web - floating 0 1 2 3 4 5 6 full,",
        "window a 0 web - floating 0 1 2 3 4 5 6 scratchpad,scratchpad",
        "window %f 0 web - tiled 0 0 auto - auto",
        "window %FF 0 web - tiled 0 0 auto - auto",
        "title a",
        "",
    ] {
        assert_eq!(read(bad), Err(Damaged(2)), "{bad:?}");
    }
}

#[test]
fn rejects_more_windows_and_text_than_we_write() {
    let line = "window a 0 web - tiled 0 0 auto - auto\n";
    let of = |n: usize| format!("xic-reopen 1\n{}end\n", line.repeat(n));
    assert!(parse(&of(MOST_WINDOWS)).is_ok());
    assert!(parse(&of(MOST_WINDOWS + 1)).is_err());
    assert!(parse(&"x".repeat(MOST_TEXT + 1)).is_err());
}

#[test]
fn any_bytes_are_an_error_and_never_a_panic() {
    let mut rng = layout::rng::Rng::new(7);
    let text = written(&session()).into_bytes();
    for _ in 0..2000 {
        let mut bytes = text.clone();
        for _ in 0..3 {
            let at = rng.below(bytes.len());
            bytes[at] = rng.below(256) as u8;
        }
        let _ = parse(&String::from_utf8_lossy(&bytes));
    }
}

#[test]
fn accepts_an_app_id_and_rejects_none_and_a_very_long_one() {
    assert!(remembers("org.example.one"));
    assert!(remembers(&"a".repeat(LONGEST_APP)));
    assert!(!remembers(""));
    assert!(!remembers(&"a".repeat(LONGEST_APP + 1)));
}
