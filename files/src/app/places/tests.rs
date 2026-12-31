//! The places, clicked in the window, with stand-ins for the programs that reach the system.

use std::path::{Path, PathBuf};

use qxtui::core::{App, Ui};
use qxtui::terminal::{Key, KeyEvent, MouseEvent, MouseKind};

use super::super::tests::{until, window};
use super::super::{Files, Msg};
use super::{Act, ShelfKind};

fn screen(ui: &Ui<Files>) -> String {
    (0..30).map(|y| ui.screen().row_text(y) + "\n").collect()
}

/// Draws until the screen says `words`.
fn sees(ui: &mut Ui<Files>, app: &mut Files, words: &str) {
    for _ in 0..1000 {
        ui.frame(app, &mut Vec::new());
        if screen(ui).contains(words) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("never said {words:?}:\n{}", screen(ui));
}

/// Clicks where the screen first says `words`.
fn click(ui: &mut Ui<Files>, app: &mut Files, words: &str, button: i32) {
    sees(ui, app, words);
    press_at(ui, app, |row| row.find(words), button);
}

/// Clicks `words` where they follow `before` on its row.
fn click_after(ui: &mut Ui<Files>, app: &mut Files, before: &str, words: &str) {
    sees(ui, app, before);
    press_at(ui, app, |row| row.find(before).and_then(|at| Some(at + row[at..].find(words)?)), 0);
}

fn press_at(
    ui: &mut Ui<Files>,
    app: &mut Files,
    find: impl Fn(&str) -> Option<usize>,
    button: i32,
) {
    let (x, y) = (0..30)
        .find_map(|y| {
            let row = ui.screen().row_text(y);
            let at = find(&row)?;
            Some((row[..at].chars().count() as i32, y))
        })
        .unwrap();
    for kind in [MouseKind::Press, MouseKind::Release] {
        let (px, py, shift, ctrl, alt) = (-1, -1, false, false, false);
        let event = MouseEvent { x, y, button, kind, px, py, shift, ctrl, alt };
        ui.dispatch_mouse(app, &event);
    }
    ui.frame(app, &mut Vec::new());
}

fn act(ui: &mut Ui<Files>, app: &mut Files, act: Act) {
    app.update(ui, Msg::Side(act));
    ui.frame(app, &mut Vec::new());
}

/// Puts the stand-ins where the window looks its programs up, and gives that folder.
fn tools(app: &mut Files, home: &Path, names: &[&str]) -> PathBuf {
    let bin = home.parent().unwrap().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let stand_in = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake/tool");
    for name in names {
        std::os::unix::fs::symlink(&stand_in, bin.join(name)).unwrap();
    }
    app.env.desktop.path = vec![bin.clone()];
    bin
}

fn asked(bin: &Path) -> String {
    std::fs::read_to_string(bin.join("log")).unwrap_or_default()
}

/// Lays `name`, once at `home/box/name`, in the test's own trash.
fn trashed(home: &Path, name: &str) -> PathBuf {
    let trash = home.parent().unwrap().join("data/Trash");
    std::fs::create_dir_all(trash.join("files")).unwrap();
    std::fs::create_dir_all(trash.join("info")).unwrap();
    std::fs::write(trash.join("files").join(name), name).unwrap();
    let info = format!(
        "[Trash Info]\nPath={}\nDeletionDate=2026-03-04T05:06:07\n",
        home.join("box").join(name).display()
    );
    std::fs::write(trash.join("info").join(format!("{name}.trashinfo")), info).unwrap();
    trash.join("files").join(name)
}

#[test]
fn the_trash_says_whence_and_when_and_is_emptied_only_when_asked_twice() {
    let (mut ui, mut app, home) = window("side-trash");
    let (back, gone) = (trashed(&home, "back"), trashed(&home, "gone"));
    until(&mut ui, &mut app, |app| app.listing().len() == 2);
    click(&mut ui, &mut app, "Trash", 0);
    assert_eq!(app.shelf_kind(), Some(ShelfKind::Trash));
    until(&mut ui, &mut app, |app| app.listing().len() == 2);
    // each says it on a row of its own, under its name
    let shown = screen(&ui);
    let said = shown.matches("from ~/box · deleted 2026-03-04 05:06").count();
    assert_eq!(said, 2, "{shown}");
    assert!(!shown.contains("Trash › files"), "{shown}");

    click(&mut ui, &mut app, "back", 2);
    click(&mut ui, &mut app, "Put back", 0);
    until(&mut ui, &mut app, |app| app.jobs.is_empty() && app.listing().len() == 1);
    assert_eq!(std::fs::read_to_string(home.join("box/back")).unwrap(), "back");
    assert!(!back.exists());

    act(&mut ui, &mut app, Act::AskEmpty);
    sees(&mut ui, &mut app, "cannot be undone");
    ui.dispatch_key(&mut app, &KeyEvent::of(Key::Escape));
    ui.frame(&mut app, &mut Vec::new());
    assert!(gone.exists());

    act(&mut ui, &mut app, Act::AskEmpty);
    sees(&mut ui, &mut app, "Delete “gone” for good?");
    // the chip, right of "Keep": the title says "Delete" too
    click_after(&mut ui, &mut app, "Keep", "Delete");
    until(&mut ui, &mut app, |app| app.jobs.is_empty() && app.listing().len() == 0);
    assert!(!gone.exists());
}

/// A disk inside the machine that is not mounted, and a stick mounted at `stick`.
fn disks(data: Option<&Path>, stick: &Path) -> String {
    let data = data.map(|at| at.display().to_string()).unwrap_or_default();
    format!(
        "NAME=\"/dev/sdz\" TYPE=\"disk\" RM=\"1\" TRAN=\"usb\"\n\
         NAME=\"/dev/nvme9n1p2\" TYPE=\"part\" FSTYPE=\"ext4\" LABEL=\"attic\" MOUNTPOINT=\"{data}\" TRAN=\"nvme\"\n\
         NAME=\"/dev/sdz1\" PKNAME=\"/dev/sdz\" TYPE=\"part\" FSTYPE=\"vfat\" LABEL=\"stick\" MOUNTPOINT=\"{}\" RM=\"1\" TRAN=\"usb\"\n",
        stick.display()
    )
}

#[test]
fn a_drive_is_mounted_by_a_click_and_ejected_from_its_row() {
    let (mut ui, mut app, home) = window("side-drives");
    let at = home.parent().unwrap();
    let (attic, stick) = (at.join("attic"), at.join("stick"));
    std::fs::create_dir_all(&attic).unwrap();
    std::fs::create_dir_all(&stick).unwrap();
    let bin = tools(&mut app, &home, &["lsblk", "udisksctl", "eject"]);
    std::fs::write(bin.join("lsblk.out"), disks(None, &stick)).unwrap();
    std::fs::write(bin.join("after"), disks(Some(&attic), &stick)).unwrap();
    // mounting changes what lsblk says; unmounting is refused while `busy` lies there
    let script = "[ \"$1\" = mount ] && cp \"$here/after\" \"$here/lsblk.out\"\n\
                  if [ -f \"$here/busy\" ]; then echo 'target is busy' >&2; exit 1; fi\n";
    std::fs::write(bin.join("udisksctl.sh"), script).unwrap();
    until(&mut ui, &mut app, |app| app.listing().len() == 2);
    app.load_drives(&ui);

    click(&mut ui, &mut app, "attic", 0);
    until(&mut ui, &mut app, |app| app.tab().folder.path() == attic);
    assert!(asked(&bin).contains("udisksctl mount -b /dev/nvme9n1p2"));

    // another program stands in the drive, and is the one said to use it
    let mut held =
        std::process::Command::new("sleep").arg("30").current_dir(&stick).spawn().unwrap();
    std::fs::write(bin.join("busy"), "").unwrap();
    click(&mut ui, &mut app, "stick", 2);
    click(&mut ui, &mut app, "Eject", 0);
    // by its name alone: this program is not one of them
    sees(&mut ui, &mut app, "“stick” is still used by sleep ");
    held.kill().unwrap();
    held.wait().unwrap();
    std::fs::remove_file(bin.join("busy")).unwrap();

    click(&mut ui, &mut app, "stick", 2);
    click(&mut ui, &mut app, "Eject", 0);
    sees(&mut ui, &mut app, "can be taken out now");
    let off = |line: &str| line.contains("power-off -b /dev/sdz ");
    assert!(asked(&bin).lines().any(off), "{}", asked(&bin));
}

#[test]
fn a_server_is_connected_to_shown_and_left() {
    let (mut ui, mut app, home) = window("side-network");
    let mount = home.parent().unwrap().join("run/gvfs/sftp:host=nas,user=me");
    let bin = tools(&mut app, &home, &["gio"]);
    let script = format!(
        "case \"$*\" in\n\
         'mount -u '*) rmdir '{0}';;\n\
         'mount '*) mkdir -p '{0}';;\n\
         'info '*) echo 'local path: {0}';;\n\
         esac\n",
        mount.display()
    );
    std::fs::write(bin.join("gio.sh"), script).unwrap();
    until(&mut ui, &mut app, |app| app.listing().len() == 2);

    click(&mut ui, &mut app, "Connect to", 0);
    for ch in "sftp://me@nas".chars() {
        ui.dispatch_key(&mut app, &KeyEvent { ch, ..KeyEvent::of(Key::Char) });
        ui.frame(&mut app, &mut Vec::new());
    }
    ui.dispatch_key(&mut app, &KeyEvent::of(Key::Enter));
    until(&mut ui, &mut app, |app| app.tab().folder.path() == mount);
    assert!(asked(&bin).contains("gio mount sftp://me@nas"));

    click(&mut ui, &mut app, "me@nas (sftp)", 2);
    click(&mut ui, &mut app, "Disconnect", 0);
    until(&mut ui, &mut app, |app| app.shares.is_empty() && app.tab().folder.path() == home);
    assert!(asked(&bin).contains("gio mount -u"));
}

#[test]
fn bookmarks_are_added_named_ordered_and_removed() {
    let (mut ui, mut app, home) = window("side-marks");
    std::fs::create_dir(home.join("tools")).unwrap();
    until(&mut ui, &mut app, |app| app.listing().len() == 3);
    let file = home.parent().unwrap().join("config/gtk-3.0/bookmarks");
    let kept = || std::fs::read_to_string(&file).unwrap();
    let line = |name: &str| format!("file://{}", home.join(name).display());

    act(&mut ui, &mut app, Act::Mark(home.join("box")));
    act(&mut ui, &mut app, Act::Mark(home.join("tools")));
    act(&mut ui, &mut app, Act::Mark(home.join("tools")));
    assert_eq!(kept(), format!("{}\n{}\n", line("box"), line("tools")));

    act(&mut ui, &mut app, Act::MarkNamed(line("tools"), "Bench".to_owned()));
    act(&mut ui, &mut app, Act::MoveMark(line("tools"), -1));
    assert_eq!(kept(), format!("{} Bench\n{}\n", line("tools"), line("box")));
    sees(&mut ui, &mut app, "Bench");
    // a name of blanks is none: the row and the file have the folder's own again
    act(&mut ui, &mut app, Act::MarkNamed(line("tools"), "  ".to_owned()));
    assert_eq!(kept(), format!("{}\n{}\n", line("tools"), line("box")));
    sees(&mut ui, &mut app, "tools");
    act(&mut ui, &mut app, Act::MarkNamed(line("tools"), "Bench".to_owned()));

    // and so is the prompt emptied
    click(&mut ui, &mut app, "Bench", 2);
    click(&mut ui, &mut app, "Rename…", 0);
    sees(&mut ui, &mut app, "Name in the sidebar");
    for _ in 0.."Bench".len() {
        ui.dispatch_key(&mut app, &KeyEvent::of(Key::Backspace));
    }
    ui.dispatch_key(&mut app, &KeyEvent::of(Key::Enter));
    ui.frame(&mut app, &mut Vec::new());
    assert_eq!(kept(), format!("{}\n{}\n", line("tools"), line("box")));
    act(&mut ui, &mut app, Act::MarkNamed(line("tools"), "Bench".to_owned()));

    click(&mut ui, &mut app, "Bench", 2);
    click(&mut ui, &mut app, "Remove from the sidebar", 0);
    assert_eq!(kept(), format!("{}\n", line("box")));
}

#[test]
fn recent_files_are_a_place_that_forgets_what_it_is_told_to() {
    let (mut ui, mut app, home) = window("side-recent");
    std::fs::write(home.join("box/letter"), "x").unwrap();
    std::fs::write(home.join("box/poem"), "x").unwrap();
    for name in ["letter", "poem"] {
        let now = std::time::SystemTime::now();
        let path = home.join("box").join(name);
        crate::desktop::recent::add(&app.env.desktop, &path, "text/plain", "files", "files", now)
            .unwrap();
    }
    until(&mut ui, &mut app, |app| app.listing().len() == 2);
    click(&mut ui, &mut app, "Recent", 0);
    sees(&mut ui, &mut app, "in ~/box");
    assert_eq!(app.listing().len(), 2);
    // the line under a name says where it is; nothing beside the name says it again
    let shown = screen(&ui);
    let beside = shown.lines().find(|line| line.contains("poem")).unwrap();
    assert!(!beside.contains("box"), "{shown}");

    click(&mut ui, &mut app, "poem", 2);
    click(&mut ui, &mut app, "Remove from this list", 0);
    until(&mut ui, &mut app, |app| app.listing().len() == 1);
    // forgotten, not thrown away
    assert!(home.join("box/poem").exists());

    act(&mut ui, &mut app, Act::ClearRecent);
    until(&mut ui, &mut app, |app| app.listing().len() == 0);
    sees(&mut ui, &mut app, "No recent files");
}

#[test]
fn the_trash_is_read_in_the_half_beside_too() {
    let (mut ui, mut app, home) = window("side-beside");
    trashed(&home, "old");
    until(&mut ui, &mut app, |app| app.listing().len() == 2);
    let trash = home.parent().unwrap().join("data/Trash/files");
    app.open_beside(&mut ui, trash.clone());
    sees(&mut ui, &mut app, "from ~/box");

    // a half made on the trash, not gone there, is read as well
    app.show_two(&mut ui, false);
    app.show_two(&mut ui, true);
    app.open(&mut ui, trash);
    app.new_tab(&mut ui, home.clone());
    app.open_beside(&mut ui, home.parent().unwrap().join("data/Trash/files"));
    sees(&mut ui, &mut app, "from ~/box");
}

#[test]
fn keys_on_a_shelf_leave_the_real_files_alone() {
    let (mut ui, mut app, home) = window("side-keys");
    let names = ["one", "two", "three", "four"];
    for name in names {
        let path = home.join("box").join(name);
        std::fs::write(&path, "x").unwrap();
        let now = std::time::SystemTime::now();
        crate::desktop::recent::add(&app.env.desktop, &path, "text/plain", "files", "files", now)
            .unwrap();
    }
    until(&mut ui, &mut app, |app| app.listing().len() == 2);
    click(&mut ui, &mut app, "Recent", 0);
    until(&mut ui, &mut app, |app| app.listing().len() == 4);

    // each of these throws a file away in a folder; here it only leaves the list
    let delete = KeyEvent::of(Key::Delete);
    let shifted = KeyEvent { shift: true, ..delete };
    let typed = |ch| KeyEvent { ch, ..KeyEvent::of(Key::Char) };
    for (left, key) in [delete, shifted, typed('X'), typed('D')].iter().enumerate() {
        ui.dispatch_key(&mut app, &KeyEvent::of(Key::Home));
        ui.dispatch_key(&mut app, key);
        until(&mut ui, &mut app, |app| app.listing().len() == 3 - left);
    }
    assert!(names.iter().all(|name| home.join("box").join(name).exists()));
    assert!(app.jobs.is_empty());
    sees(&mut ui, &mut app, "No recent files");

    let old = trashed(&home, "old");
    click(&mut ui, &mut app, "Trash", 0);
    until(&mut ui, &mut app, |app| app.listing().len() == 1);
    for key in [delete, shifted, typed('D')] {
        ui.dispatch_key(&mut app, &KeyEvent::of(Key::Home));
        ui.dispatch_key(&mut app, &key);
        sees(&mut ui, &mut app, "Delete “old” for good?");
        ui.dispatch_key(&mut app, &KeyEvent::of(Key::Escape));
        ui.frame(&mut app, &mut Vec::new());
    }
    ui.dispatch_key(&mut app, &typed('X'));
    click_after(&mut ui, &mut app, "Keep", "Delete");
    until(&mut ui, &mut app, |app| app.jobs.is_empty() && app.listing().len() == 0);
    // gone with its note
    assert!(!old.exists());
    assert!(!home.parent().unwrap().join("data/Trash/info/old.trashinfo").exists());
    sees(&mut ui, &mut app, "The trash is empty");
}

#[test]
fn ctrl_d_marks_the_folder_however_the_terminal_says_it() {
    let (mut ui, mut app, home) = window("side-mark");
    until(&mut ui, &mut app, |app| app.listing().len() == 2);
    app.open(&mut ui, home.join("box"));
    let marks = |app: &Files| crate::desktop::bookmarks::load(&app.env.desktop).unwrap_or_default();
    // the control byte alone, as an old terminal sends it
    ui.dispatch_key(&mut app, &KeyEvent { ch: '\u{4}', ..KeyEvent::of(Key::Char) });
    until(&mut ui, &mut app, |app| marks(app).len() == 1);
    app.open(&mut ui, home.clone());
    ui.dispatch_key(&mut app, &KeyEvent { ch: 'd', ctrl: true, ..KeyEvent::of(Key::Char) });
    until(&mut ui, &mut app, |app| marks(app).len() == 2);
}
