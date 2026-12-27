use super::super::tests::{fonts, one_monitor, view};
use super::*;

/// A home with folders of pictures in it, gone with the test.
struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let home = Home(std::env::temp_dir().join(format!("xiq-walls-{name}-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&home.0);
        for file in ["Documents/a.txt", "Pictures/one.png", "Pictures/Woods/oak.jpg", "Pictures/Woods/elm.JPG", "Pictures/Work/plan.txt", ".hidden/x.png"] {
            let file = home.0.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, b"x").unwrap();
        }
        home
    }

    fn look(&self, typed: &str) -> Look {
        Look::at(typed.into(), &self.0)
    }

    fn typed(&self, folder: &str) -> String {
        self.0.join(folder).display().to_string()
    }
}

impl std::ops::Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn names(look: &Look) -> Vec<&str> {
    look.there.iter().map(|(name, _)| name.as_str()).collect()
}

#[test]
fn a_folder_is_written_from_home_and_read_back() {
    let home = Path::new("/home/me");
    for (typed, path) in [("~", "/home/me"), ("~/", "/home/me"), ("~/Pictures//Woods/", "/home/me/Pictures/Woods"), ("/srv/walls/", "/srv/walls"), ("/", "/")] {
        assert_eq!(path_of(typed, home).as_deref(), Some(Path::new(path)), "{typed}");
    }
    for typed in ["", "Pictures", "~me/Pictures"] {
        assert_eq!(path_of(typed, home), None, "{typed}");
    }
    let said = |path: &str| said(Path::new(path), home);
    assert_eq!([said("/home/me"), said("/home/me/Pictures"), said("/home/mel"), said("/srv")], ["~", "~/Pictures", "/home/mel", "/srv"]);
    assert_eq!([into(Path::new("/"), home), into(home, home)], ["/", "~/"]);
}

#[test]
fn what_is_typed_says_which_folders_there_are() {
    let home = Home::new("typed");
    let at = home.look("~/");
    assert_eq!(at.there, [("Pictures".to_string(), 1), ("Documents".to_string(), 0)], "those with pictures first, no hidden ones");
    assert_eq!(at.pictures, Some(0));
    assert_eq!(names(&home.look("~/.h")), [".hidden"]);
    // Whatever the case, and what is not finished is no folder yet.
    let begun = home.look("~/pictures");
    assert_eq!((names(&begun), begun.pictures), (vec!["Pictures"], None));
    let woods = home.look("~/Pictures/Wo");
    assert_eq!((names(&woods), woods.pictures), (vec!["Woods", "Work"], None));
    assert_eq!(home.look("~/Pictures/Woods").pictures, Some(2));
    for nowhere in ["", "Pictures/", "~/gone/"] {
        assert_eq!((home.look(nowhere).pictures, names(&home.look(nowhere))), (None, vec![]), "{nowhere}");
    }
}

#[test]
fn it_goes_into_a_folder_and_out_again() {
    let home = Home::new("goes");
    let at = home.look("~/Pic");
    assert_eq!(at.on_to(0).as_deref(), Some("~/Pictures/"));
    assert_eq!(at.on_to(1), None);
    let up = |typed: &str| home.look(typed).up(&home.0);
    assert_eq!(up("~/Pictures/Woods/").as_deref(), Some("~/Pictures/"));
    assert_eq!(up("~/").as_deref(), Some(into(home.0.parent().unwrap(), &home.0).as_str()));
    assert_eq!(up("/"), None);
}

#[test]
fn of_very_many_folders_some_are_listed() {
    let home = Home::new("many");
    (0..MOST + 3).for_each(|k| std::fs::create_dir_all(home.0.join(format!("many/{k:02}"))).unwrap());
    let look = home.look("~/many/");
    assert_eq!((look.there.len(), look.more), (MOST, 3));
}

/// For the preview of the page: with that typed.
pub fn looking_at(typed: &str) -> State {
    let now = WallSettings::default_dir();
    State { now: (said(&now, &home()), list(&now).len()), look: Some(Look::at(typed.into(), &home())) }
}

/// The page with another folder looked for, as it is after those keys.
fn looking(keys: &[Key]) -> AppState {
    let mut app = one_monitor();
    (app.settings, app.settings_page) = (Some(0), PAGE_PANELS);
    app.settings_press(Act::FolderChange.target());
    app.settings_key(Key::BackAll);
    keys.iter().for_each(|k| app.settings_key(k.clone()));
    app
}

#[test]
fn accepts_a_folder_with_pictures() {
    let home = Home::new("accepts");
    let mut app = looking(&[Key::Text(home.typed("Pictures/Wo")), Key::Tab]);
    assert_eq!(app.settings_walls.look.as_ref().unwrap().typed, home.typed("Pictures/Woods/"));
    app.settings_press(Act::FolderUse.target());
    assert_eq!(app.wall.dir, home.0.join("Pictures/Woods"));
    assert_eq!((app.settings_walls.now.1, &app.settings_walls.look), (2, &None));
}

#[test]
fn rejects_a_folder_without_pictures() {
    let home = Home::new("rejects");
    for folder in ["Documents", "gone"] {
        let mut app = looking(&[Key::Text(home.typed(folder)), Key::Enter]);
        assert_eq!(app.wall.dir, PathBuf::new(), "{folder}");
        assert!(app.settings_walls.look.is_some(), "still looking");
        assert!(!app.wallpapers_from(home.0.join(folder)));
    }
}

#[test]
fn a_wallpaper_from_elsewhere_makes_way_and_one_from_there_stays() {
    let home = Home::new("shows");
    let mut app = one_monitor();
    // (Somewhere to put wallpapers, or it draws none.)
    let (sock, peer) = std::os::unix::net::UnixStream::pair().unwrap();
    std::mem::forget(peer);
    let backend = wayland_client::backend::Backend::connect(sock).unwrap();
    app.layer_shell = Some(wayland_client::Proxy::inert(backend.downgrade()));
    let (one, woods) = (home.0.join("Pictures/one.png"), home.0.join("Pictures/Woods"));
    app.wall.current = Some(one.clone());
    assert!(app.wallpapers_from(home.0.join("Pictures")));
    assert_eq!(app.wall.current, Some(one));
    assert!(app.wallpapers_from(woods.clone()));
    assert_eq!(app.wall.current.as_deref().and_then(Path::parent), Some(woods.as_path()));
}

#[test]
fn keys_are_the_field_s_only_while_a_folder_is_looked_for() {
    let mut app = looking(&[Key::Text("/q".into()), Key::BackWord, Key::Text("q".into())]);
    assert_eq!(app.settings_walls.look.as_ref().unwrap().typed, "/q");
    app.settings_press(Act::FolderChange.target());
    assert_eq!(app.settings_walls.look, None);
    app.settings_key(Key::Text("f".into()));
    assert!(app.settings_find.on, "it looks for a setting again");
}

/// A page with a folder open: all of it is inside the panel, and a folder can
/// only be used once it has pictures.
#[test]
fn the_folders_are_on_the_page() {
    let (home, f) = (Home::new("page"), fonts());
    let page = |typed: &str| {
        let walls = State { now: ("~/Pictures".into(), 1), look: Some(home.look(typed)) };
        let d = super::super::layout(&View { page: PAGE_PANELS, walls, ..view(1) }, None, &f, &SetAnim::default(), 300);
        assert!(d.hits.iter().filter(|h| matches!(h.target, Target::Setting(129..=134, ..))).all(|h| h.area.x >= X0 - CARD_X && h.area.right() <= X1 + CARD_X));
        [Act::FolderChange, Act::FolderField, Act::FolderUp, Act::FolderUsual, Act::FolderInto(1), Act::FolderUse].map(|a| d.hits.iter().any(|h| h.target == a.target()))
    };
    assert_eq!(page("~/"), [true, true, true, true, true, false]);
    assert_eq!(page("~/Pictures/"), [true; 6]);
}
