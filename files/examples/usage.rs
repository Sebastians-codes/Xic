//! The disk use view: on a made-up tree, or on the folder given, counted while it is shown.

use std::io;
use std::sync::Arc;

use files::read::Count;
use files::usage::{Piece, Scan, UsageView};
use qxtui::core::{App, Id, Ui};
use qxtui::terminal::{KeyEvent, PosixTerminal};

#[derive(Default)]
struct Shown {
    view: Option<Id<UsageView>>,
}

impl App for Shown {
    /// How many folders are still to be counted.
    type Msg = u32;

    fn update(&mut self, ui: &mut Ui<Self>, left: u32) {
        if let Some(view) = self.view.and_then(|id| ui.get_mut(id)) {
            view.refresh(left);
        }
    }

    fn on_key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) {
        if key.ch == 'q' {
            ui.quit();
        }
    }
}

const MB: u64 = 1_000_000;

fn many(prefix: &str, ending: &str, count: u64, largest: u64) -> Vec<Piece> {
    (1..=count)
        .map(|n| Piece::file(format!("{prefix}-{n:02}.{ending}"), largest * MB / (1 + n / 3)))
        .collect()
}

fn folder(name: &str, below: Vec<Piece>) -> Piece {
    Piece::folder(name, below)
}

fn home() -> Piece {
    let file = |name: &str, mb: u64| Piece::file(name, mb * MB);
    let video = folder(
        "Videos",
        vec![
            folder("holiday", many("day", "mp4", 9, 7200)),
            folder(
                "series",
                vec![
                    folder("season-1", many("ep", "mkv", 8, 3100)),
                    folder("season-2", many("ep", "mkv", 6, 2900)),
                ],
            ),
            file("wedding-raw.mov", 14_200),
            folder("clips", many("clip", "mp4", 40, 300)),
        ],
    );
    let games = folder(
        "Games",
        vec![
            folder(
                "steam",
                vec![
                    folder(
                        "open-world",
                        vec![
                            file("world.pak", 31_000),
                            file("textures.pak", 18_500),
                            folder("audio", many("bank", "bnk", 12, 900)),
                        ],
                    ),
                    folder("racer", many("track", "dat", 14, 2400)),
                    folder("puzzle", many("level", "bin", 30, 60)),
                ],
            ),
            folder("saves", many("slot", "sav", 20, 40)),
        ],
    );
    let projects = folder(
        "projects",
        vec![
            folder(
                "engine",
                vec![
                    folder(
                        "target",
                        vec![
                            folder("release", many("lib", "rlib", 30, 480)),
                            folder("debug", many("dep", "o", 60, 700)),
                        ],
                    ),
                    folder("assets", many("model", "glb", 25, 310)),
                ],
            ),
            folder(
                "website",
                vec![folder("node_modules", many("pkg", "js", 200, 14)), file("video.webm", 640)],
            ),
            folder("notes", many("note", "md", 50, 1)),
        ],
    );
    let photos = folder(
        "Pictures",
        (2019..2027)
            .map(|year| folder(&year.to_string(), many("img", "raw", 24 + year % 7 * 9, 48)))
            .collect(),
    );
    let music = folder(
        "Music",
        vec![
            folder("albums", many("record", "flac", 90, 420)),
            folder("samples", many("kit", "wav", 45, 90)),
        ],
    );
    let downloads = folder(
        "Downloads",
        vec![
            file("distro.iso", 5_900),
            file("backup-old.tar.zst", 9_800),
            folder("installers", many("setup", "run", 11, 700)),
        ],
    );
    folder(
        "home",
        vec![
            video,
            games,
            projects,
            photos,
            music,
            downloads,
            file("swapfile", 8_600),
            folder("Documents", many("scan", "pdf", 70, 25)),
        ],
    )
}

fn main() -> io::Result<()> {
    let mut ui = Ui::new(80, 24);
    ui.connect(PosixTerminal::new()?)?;
    let view = match std::env::args_os().nth(1) {
        Some(folder) => {
            let sender = ui.sender();
            let count = Count::files(folder, move |p| {
                sender.post(p.left);
            });
            let scan = Scan::new(count, false);
            UsageView::new(Arc::new(move |keys, cut| scan.piece(keys, cut)))
        }
        None => UsageView::of(home()),
    };
    let view = ui.root(view);
    ui.focus(view);
    ui.run(&mut Shown { view: Some(view) });
    Ok(())
}
