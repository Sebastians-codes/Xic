use super::*;
use crate::app::input::tests::two_monitors;
use crate::app::menu::{choices, layout, size, Choice, Content, DockMenu};
use crate::ui::render::font::{FontSet, Painter};

fn entry(id: i32, label: &str) -> MenuEntry {
    MenuEntry { id, label: label.into(), enabled: true, separator: false, check: None, depth: 0, submenu: false }
}

fn line() -> MenuEntry {
    MenuEntry { separator: true, ..entry(0, "") }
}

fn games(names: &[&str]) -> Vec<Game> {
    names.iter().zip(1..).map(|(n, id)| Game { id, name: n.to_string() }).collect()
}

fn item(id: &str, title: &str, program: &str) -> TrayItem {
    let key = format!("{id}{title}{program}|/StatusNotifierItem");
    TrayItem { key, id: id.into(), title: title.into(), status: "Active".into(), icon_name: String::new(), px: None, menu: Some("/MenuBar".into()), program: program.into() }
}

fn app(id: &str, name: &str, exec: &str) -> App {
    App { id: format!("{id}.desktop"), name: name.into(), exec_name: exec.into(), argv: vec![exec.into()], ..Default::default() }
}

/// Steam's menu in the dock, with what it offers.
fn steam(more: More, wins: usize) -> DockMenu {
    DockMenu {
        floats: true,
        icon: true,
        launchable: true,
        actions: ["Store", "Library", "Servers", "News"].map(String::from).to_vec(),
        more,
        tall: 1080,
        pin: Some(true),
        shelved: Some(false),
        look: DockLook::Droplet,
        edge: Edge::Bottom,
        mode: Mode::Dodge,
        wins: (0..wins).map(|k| (k.to_string(), format!("window {k}"))).collect(),
        others: Vec::new(),
    }
}

/// What it offers in the tray while it runs.
fn tray_menu() -> Vec<MenuEntry> {
    vec![entry(1, "ASKA"), entry(2, "Overwatch"), line(), entry(3, "Store"), entry(4, "Library"), line(), entry(5, "Exit Steam")]
}

#[test]
fn an_app_is_known_in_the_tray_by_its_names_or_its_program() {
    let apps = [app("discord", "Discord", "discord"), app("steam", "Steam", "steam"), app("spotify-launcher", "Spotify (Launcher)", "spotify-launcher"), app("org.telegram.desktop", "Telegram", "Telegram")];
    let items = [item("chrome_status_icon_1", "", ""), item("chrome_status_icon_1", "", "spotify"), item("Discord", "", "Discord"), item("x", "Steam", "")];
    let of = |app: usize, classes: &[&str]| tray_of(&items, &apps, Some(app), classes).map(|t| t.key.as_str());
    assert_eq!(of(0, &[]), Some(items[2].key.as_str()));
    assert_eq!(of(1, &[]), Some(items[3].key.as_str()));
    assert_eq!(of(2, &["Spotify"]), Some(items[1].key.as_str()), "as its windows are called");
    assert_eq!(of(2, &[]), Some(items[1].key.as_str()), "or would be, had it any");
    assert_eq!(of(3, &["org.telegram.desktop"]), None);
    assert_eq!(tray_of(&items, &apps, None, &["foot"]), None);
    let silent = [TrayItem { menu: None, ..item("steam", "Steam", "steam") }];
    assert_eq!(tray_of(&silent, &apps, Some(1), &[]), None, "it has nothing to offer");
}

#[test]
fn steam_that_does_not_run_offers_the_games_played_last() {
    let more = More::new(String::new(), Vec::new(), games(&["ASKA", "Overwatch"]));
    let rows = choices(&Content::Dock(&steam(more, 0)));
    assert_eq!(rows[..3], [Choice::NewWindow, Choice::Game(0), Choice::Game(1)]);
    assert_eq!(rows[3..7], [0, 1, 2, 3].map(Choice::AppAction), "and what it did before");
}

#[test]
fn what_it_has_in_the_tray_is_there_once() {
    let more = More::new("k".into(), tray_menu(), games(&["Overwatch", "ASKA"]));
    assert!(more.games.is_empty(), "they are in its own menu");
    let dm = steam(more, 1);
    let rows = choices(&Content::Dock(&dm));
    assert_eq!(rows[..7], [Choice::Tray(0), Choice::Tray(1), Choice::Tray(3), Choice::Tray(4), Choice::Tray(6), Choice::AppAction(2), Choice::AppAction(3)]);
    let without = More::new("k".into(), vec![entry(1, "Exit Steam")], games(&["ASKA"]));
    assert_eq!(without.games.len(), 1, "a menu of its own with no games in it");
}

/// The windows' and the dock's own rows are always there.
#[test]
fn a_low_screen_has_less_of_the_apps_own() {
    let p = || Painter::new(N::MONO_FONTS[0]).unwrap();
    let fonts = FontSet::new(p(), p());
    let mut entries = tray_menu();
    entries.extend((10..40).map(|k| entry(k, "One more")));
    let whole = steam(More::new("k".into(), entries, Vec::new()), 2);
    let (high, all) = (size(&Content::Dock(&DockMenu { tall: 9999, ..whole.clone() }), &fonts).1, whole.more.entries.len());
    for tall in [600, 800, 1080] {
        let dm = DockMenu { tall, ..whole.clone() };
        let c = Content::Dock(&dm);
        let rows = choices(&c);
        assert!(high > tall && size(&c, &fonts).1 <= tall);
        assert!(!rows.iter().any(|r| matches!(r, Choice::AppAction(_))), "its shortcuts go first");
        assert!(rows.iter().filter(|r| matches!(r, Choice::Tray(_))).count() < all);
        assert!(rows.contains(&Choice::Tray(0)) && rows.contains(&Choice::DockPin) && rows.ends_with(&[Choice::WinClose, Choice::WinCloseAll]));
        assert_eq!(layout(&c, None, &fonts).1.len(), rows.len());
    }
}

/// A dock with Steam on it, whose tray item was asked and has not answered.
fn asked() -> AppState {
    let mut app = two_monitors(STYLE_FULL, 0);
    (app.outs[0].geom_w, app.outs[0].geom_h) = (1920, 1080);
    let p = || Painter::new(N::MONO_FONTS[0]).unwrap();
    app.fonts = Some(FontSet::new(p(), p()));
    app.dock.enabled = true;
    app.dock_apps = vec![self::app("steam", "Steam", "steam")];
    app.dock_scan = Some(Instant::now());
    app.dock.pinned = vec!["steam.desktop".into()];
    let plan = app.dock_plan(0, 1);
    app.outs[0].dock.told = Some(Told { plan, reserve: false, kept: Default::default(), bar: 0 });
    app.dock_asked = Some(Asked { what: Opening::Dock { out: 0, key: ("steam.desktop".into(), true), at: (40.0, 40.0) }, until: Instant::now() + WAIT });
    app
}

#[test]
fn the_menu_opens_with_what_the_app_answers() {
    let mut app = asked();
    app.asked_check(Instant::now());
    assert!(app.menu.is_none() && app.next_asked().is_some(), "it waits");
    app.on_offers(Some("k".into()), tray_menu(), Vec::new());
    assert!(app.menu.is_some_and(|m| m.widget == Kind::Dock) && app.next_asked().is_none());
    assert_eq!((app.dock_more.tray.as_str(), app.dock_more.entries.len()), ("k", 7));
}

#[test]
fn an_app_that_does_not_answer_has_its_menu_all_the_same() {
    let mut app = asked();
    app.asked_check(Instant::now() + WAIT);
    assert!(app.menu.is_some() && app.dock_more == More::default());
    app.close_menu();
    app.on_offers(Some("k".into()), tray_menu(), Vec::new());
    assert!(app.menu.is_none(), "too late: nothing opens by itself");
    assert_eq!(app.dock_more, More::default());
}

/// `XIQ_PREVIEW=/path.ppm cargo test dock_menu_preview -- --ignored`: Steam's
/// menu while it runs, and while it does not.
#[test]
#[ignore]
fn dock_menu_preview() {
    let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
    crate::config::accents::of_preview();
    let load = |l: &[&str]| l.iter().find_map(|p| Painter::new(p).ok()).unwrap();
    let fonts = FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS));
    let own = steam(More::new("k".into(), tray_menu(), Vec::new()), 1);
    let closed = steam(More::new(String::new(), Vec::new(), games(&["Overwatch\u{ae}", "ASKA"])), 0);
    let dock = DockMenu { icon: false, ..own.clone() };
    let menus = [own, closed, dock];
    let (w, h) = (3 * 230, 640);
    let mut fb = crate::ui::render::fb::Framebuf::new(w, h);
    fb.view().fill(0xFF_44_55_66);
    for (k, dm) in menus.iter().enumerate() {
        let (mut items, _) = layout(&Content::Dock(dm), Some(Target::MenuRow(1)), &fonts);
        crate::ui::scene::translate_items(&mut items, 10 + k as u32 * 230, 10);
        crate::ui::scene::CpuRenderer::new(&fonts).render(&items, &mut fb.view());
    }
    let mut out = format!("P6 {w} {h} 255\n").into_bytes();
    for p in (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| fb.pixel(x, y)) {
        out.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
    }
    std::fs::write(path, out).unwrap();
}
