use super::*;
use crate::launcher::Key;

pub(super) fn fonts() -> FontSet {
    let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
    FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS))
}

/// What xic tells of, but for what it takes; each of them changed.
const TOLD: &str = "\
focus-follows-mouse|off|choice off on
new-windows|tile|choice tile float
workspace-windows|auto|text
titlebars|off|choice off on
titlebar-colour|1c1c24|colour
scale|1.0833|number 1 3 0.25
gaps|8|number 0 256 2
default-width|0.5|number 0.1 1 0.05
presets|0.3333333333333333,0.5,0.6666666666666666,1|text
width-step|0.1|number 0.05 0.5 0.05
min-width|0.1|number 0.05 0.5 0.05
wheel-cooldown-ms|150|number 0 1000 50
view-mode|snap|choice snap center
spring-stiffness|800|number 100 10000 100
background|#1d1f21|colour
focus-ring|#d8647e|colour
focus-ring-width|3|number 0 16 1
client-ring-width|2|number 0 16 1
blur|on|choice off on
blur-passes|3|number 1 6 1
blur-offset|4|number 0 32 1
blur-ceiling|42|number 0 100 1
corner-radius|10|number 0 128 2
layer-corner-radius|12|number 0 128 2
active-opacity|1|number 0.1 1 0.05
inactive-opacity|0.9|number 0.1 1 0.05
overlay|off|choice off on
direct-scanout|on|choice off on
animations|on|choice off on
animation-ms|200|number 0 2000 50
swipe-speed|25|number 5 100 5
swipe-throw|300|number 0 1000 50
clips|on|choice off on
binds|none|text
clip-key|Alt+F10|text
record-key|Alt+F9|text
clip-seconds|30|number 10 120 5
clip-megabits|40|number 10 100 10
clip-rate|60|choice 30 60 120
clip-sound|all|choice all game off
clip-microphone|off|choice off on
sound-clips|off|choice off on
sound-key|Mod+Shift+A|text
sound-microphone|off|choice off on
game-mode|on|choice off on
game-notifications|on|choice off on
game-night-light|on|choice off on
game-builds|on|choice off on
night-light|off|choice off on
night-temperature|4500|number 2500 6500 100
night-hours|always|text
night-except|none|text
night-fullscreen|on|choice off on
reopen|off|choice off on
free-workspaces|off|choice off on
focus-ring-end|#ffc53d|colour
focus-ring-angle|135|number 0 360 15
focus-ring-opacity|1|number 0.1 1 0.05
focus-fade-ms|150|number 0 500 25
shadow|on|choice off on
shadow-radius|24|number 0 64 2
shadow-offset|6|number -16 32 1
shadow-colour|#000000|colour
shadow-strength|0.45|number 0 1 0.05
shadow-inactive|0.25|number 0 1 0.05
keyboard-layouts|us,se|text
caps-lock|escape|choice escape caps ctrl super backspace none
super-launcher|on|choice off on
copies|on|choice off on
copies-last|session|choice 10min 1h 8h 1d session
copies-most|500|number 10 500 10
copies-except|Bitwarden|text
a-new-one|4|number 0 8 1";

pub(super) fn told() -> Vec<crate::services::compositor::Setting> {
    let one = |line: &str| {
        let [name, value, shape] = line.split('|').map(String::from).collect::<Vec<_>>().try_into().unwrap();
        crate::services::compositor::Setting { name, value, shape, takes: "a number".into(), default: Some("1".into()), kept: true }
    };
    TOLD.lines().map(one).collect()
}

pub(super) fn view(n: usize) -> View {
    View {
        mons: (0..n)
            .map(|k| Mon {
                name: format!("OUT-{k}"),
                called: ["Laptop screen", "ASUS VG278HV", "DELL U2720Q", "OUT-3"][k].into(),
                look: 0,
                size: (1920, 1080),
                scale: 1.0,
                bar: super::super::scale::BarMon { clock: k == 0, style: crate::app::STYLE_NOTCH, ..Default::default() },
                dock_on: k == 0,
                dock_look: <DockLook as crate::config::Look>::ALL[std::env::var("XIQ_LOOK").ok().and_then(|l| l.parse().ok()).unwrap_or(0)],
                dock_edge: Edge::ALL[std::env::var("XIQ_EDGE").ok().and_then(|e| e.parse().ok()).unwrap_or(0)],
                dock_mode: Mode::Dodge,
                dock_reserve: false,
                dock_launcher: false,
                dock_size: Default::default(),
            })
            .collect(),
        sel: 0,
        room: 1080,
        find: find::Find { on: std::env::var_os("XIQ_FIND").is_some(), text: std::env::var("XIQ_FIND").unwrap_or_default(), ..Default::default() },
        page: std::env::var("XIQ_PAGE").ok().and_then(|p| p.parse().ok()).unwrap_or(PAGE_BAR),
        carry: None,
        missing: Vec::new(),
        panels: Default::default(),
        walls: std::env::var("XIQ_FOLDER").map(|typed| walls::tests::looking_at(&typed)).unwrap_or_default(),
        keyboard: keyboard::tests::state(std::env::var("XIQ_LANGUAGE").ok()),
        defaults: defaults::tests::state(std::env::var("XIQ_DEFAULT").ok().and_then(|k| k.parse().ok())),
        recording: None,
        sounds: Vec::new(),
        commands: Vec::new(),
        shortcuts: shortcuts::tests::state(std::env::var("XIQ_SHORTCUT").ok()),
        copies: copies::tests::state(),
        xic: std::env::var_os("XIQ_XIC").map(|_| told()),
        idle: Default::default(),
        night: crate::services::nightlight::Kept { timed: true, ..Default::default() },
        niri: std::env::var_os("XIQ_NIRI").is_some(),
        monitors: Default::default(),
        screens: screens::tests::sample(n),
        kb: Default::default(),
        effects: Default::default(),
        layout: Default::default(),
        autostart: Default::default(),
        input: Default::default(),
    }
}

/// An app with one named monitor on an inert output object (a socket
/// pair, no server) — enough for the panel's state machine.
pub(super) fn one_monitor() -> AppState {
    let mut app = AppState { runner: None, ..Default::default() };
    let (sock, peer) = std::os::unix::net::UnixStream::pair().unwrap();
    std::mem::forget(peer);
    let backend = wayland_client::backend::Backend::connect(sock).unwrap();
    let wl = <WlOutput as wayland_client::Proxy>::inert(backend.downgrade());
    let mut o = Out::new(wl);
    o.name = "A".into();
    o.screen_w = 1920;
    app.outs.push(o);
    app
}

#[test]
fn codes_round_trip() {
    for a in [Act::Keys, Act::Tab(1), Act::Scale(3), Act::BarNp, Act::BarClock, Act::ClockMode(2), Act::Reserve, Act::BarDate, Act::BarWidth(1), Act::BarHeight(2), Act::BarZoom(3), Act::PartShown(4), Act::PartText(5), Act::PartMove(6), Act::PartsUsual, Act::DockOn, Act::DockEdge(3), Act::BarEdge(2), Act::DockMode(2), Act::DockReserve, Act::DockLauncher, Act::DockHeight(4), Act::DockIcons(3), Act::DockWidth(2), Act::DockLook(4), Act::BarLook(1), Act::Colours, Act::Wallpapers, Act::BarStyle(2), Act::Nav(1, 3), Act::Page(2), Act::Border(3), Act::BorderWidth(6), Act::Frost(2), Act::Accents(3), Act::Night, Act::NightWarmth, Act::NightHours(2, 1), Act::NightHere(1), Act::Find, Act::Found(3), Act::Close, Act::Everywhere, Act::PanelPlace(1, 2), Act::PanelOff(2), Act::PanelTry(1), Act::AppsLook(1), Act::AppsRows(2), Act::WallsLook(3), Act::Arrives(4), Act::ClipsLook(5), Act::Mirrored, Act::XicSlide(6), Act::XicColour(7, 8), Act::XicWidth(9, 1), Act::XicKey(2), Act::NightFull, Act::ScreenDrag(1), Act::ScreenPrimary, Act::ScreenScale(3), Act::ScreenWs(9), Act::ScreensReset, Act::ScreenWsFree(1), Act::AppsPower, Act::KeyLine(9), Act::KeySlot(1), Act::KeyDo(3), Act::KeyPick(7), Act::DefaultOpen(3), Act::DefaultTake(2, 9), Act::ScreenSize(3), Act::ScreenRate(2), Act::ScreenKeep, Act::ScreenBack, Act::FolderChange, Act::FolderField, Act::FolderUp, Act::FolderUsual, Act::FolderInto(7), Act::FolderUse, Act::LanguageAdd, Act::LanguageField, Act::LanguageTake(7), Act::LanguageUp(1), Act::LanguageRemove(3), Act::CopiesFrom(4), Act::MonDrag(1), Act::MonMode(3), Act::MonScale(2), Act::MonTransform(5), Act::MonOn, Act::MonApply, Act::MonCancel, Act::MonRefresh, Act::AsSelect(2), Act::AsAdd, Act::AsEdit, Act::AsRemove, Act::AsToggle, Act::AsSave, Act::AsCancel, Act::AsRefresh, Act::Input(5, 2)] {
        assert_eq!(Act::from_code(a.code()), Some(a));
    }
    // Autostart stays in 50–59 and Input in 60–69.
    for a in [Act::AsSelect(2), Act::AsAdd, Act::AsEdit, Act::AsRemove, Act::AsToggle, Act::AsSave, Act::AsCancel, Act::AsRefresh] {
        assert!((50..=59).contains(&a.code().0));
    }
    assert!((60..=69).contains(&Act::Input(5, 2).code().0));
}

#[test]
fn the_niri_ranges_are_reserved_and_empty() {
    // Monitors took kinds 30–38, Keybinds 40–49, Autostart 50–57, Input
    // 60, Effects 70–79 and Layout 80–83; the rest stay empty (39, 58–59,
    // 61–69, 84–89 spare).
    for k in 30..=89u8 {
        if (30..=38).contains(&k) || (40..=49).contains(&k) || (50..=57).contains(&k) || k == 60 || (70..=83).contains(&k) {
            continue;
        }
        for a in 0..=3u8 {
            assert_eq!(Act::from_code((k, a, 0)), None, "kind {k} is reserved");
        }
    }
    // The Keybinds range decodes and round-trips.
    for act in [Act::KbAdd, Act::KbSelect(3), Act::KbDelete, Act::KbRecord, Act::KbSave, Act::KbCancel, Act::KbAction(5), Act::KbField(2), Act::KbRepeat, Act::KbLocked] {
        assert_eq!(Act::from_code(act.code()), Some(act));
        assert!((40..=49).contains(&act.code().0));
    }
    // The Effects and Layout ranges decode and round-trip.
    for act in [Act::EffBlur, Act::EffPasses(2), Act::EffOffset(1), Act::EffNoise(3), Act::EffSat(4), Act::EffOpActive(2), Act::EffOpInactive(1), Act::EffRadius(5), Act::EffExclAdd, Act::EffExclRemove(2), Act::LayGaps(3), Act::LayDefault(2), Act::LayPresetAdd, Act::LayPresetRemove(1)] {
        assert_eq!(Act::from_code(act.code()), Some(act));
        assert!((70..=83).contains(&act.code().0));
    }
    // The existing kinds keep their codes.
    assert_eq!(Act::Tab(2).code(), (0, 2, 0));
    assert_eq!(Act::Nav(1, 4).code(), (24, 1, 4));
    assert_eq!(Act::Frost(2).code(), (22, 2, 0));
    assert_eq!(Act::Snap.code(), (25, 0, 0));
    assert_eq!(Act::from_code(Act::FrostOnBlur.code()), Some(Act::FrostOnBlur));
    assert_eq!(Act::MonDrag(1).code(), (30, 1, 0));
    assert_eq!(Act::MonRefresh.code(), (38, 0, 0));
}

/// That panel on each of the compositors, with so many monitors.
fn everywhere(n: usize) -> [View; 3] {
    let plain = view(n);
    [plain.clone(), View { niri: true, ..plain.clone() }, View { xic: Some(told()), ..plain }]
}

/// All of a page at once, as if the panel were as high as that.
pub(super) fn whole(v: &View, p: u8, fonts: &FontSet) -> (Vec<Item>, Vec<Hit>, Vec<Name>) {
    let anim = SetAnim::default();
    let m = &v.mons[v.sel];
    let mut c = Ctx::new(v, p, None, (fonts, &anim), Rect::new(SIDE_W, 100, W - SIDE_W, 9000), 0);
    (PAGES[p as usize].mods.layout)(&mut c, v, m);
    c.end();
    (c.items, c.hits, c.names)
}

#[test]
fn everything_fits_and_the_height_is_fixed() {
    let f = fonts();
    for base in (1..=4).flat_map(everywhere) {
        let there: Vec<u8> = pages(base.compositor()).collect();
        for &page in &there {
            let v = View { page, ..base.clone() };
            assert_eq!(height(&v), H, "every page the same height");
            let d = layout(&v, None, &f, &SetAnim::default(), 0);
            for hit in &d.hits {
                let at = hit.area;
                let (l, r, top) = match hit.target {
                    Target::Setting(24 | 101, ..) => (SIDE_PAD, SIDE_W - SIDE_PAD, 0),
                    Target::Setting(103 | 144, ..) => (SIDE_W, W - PAD, 0),
                    Target::Setting(0, ..) if at.y < PAD + TITLE_H => (SIDE_W + PAD + 100, W - PAD - 40, 0),
                    _ => (X0 - CARD_X, X1 + CARD_X, PAD + TITLE_H),
                };
                assert!(at.x >= l && at.right() <= r && at.y >= top && at.bottom() <= H - PAD + 1, "page {page}: {:?} at {at:?}", hit.target);
            }
            let nav = d.hits.iter().filter(|h| matches!(h.target, Target::Setting(24, ..))).count();
            assert_eq!(nav, there.len());
        }
    }
}

/// No name is cut short, and none is under a control.
#[test]
fn every_name_has_the_room_it_needs() {
    let f = fonts();
    for v in [1, 3].into_iter().flat_map(everywhere) {
        for style in 0..BAR_STYLES.len() as u8 {
            let mut v = v.clone();
            v.mons[0].bar.style = style;
            for p in pages(v.compositor()).filter(|p| style == 0 || *p == PAGE_BAR) {
                let (items, hits, names) = whole(&v, p, &f);
                let text = |said: &str| items.iter().find_map(|it| if let Item::Text { text, rect, size, .. } = it { (text == said).then_some((*rect, *size)) } else { None });
                for n in names {
                    for said in [&n.name, &n.sub].into_iter().filter(|s| !s.is_empty()) {
                        let (r, size) = text(said).unwrap_or_else(|| panic!("{} is cut short: {said}", PAGES[p as usize].name));
                        let words = Rect::new(r.x, r.y, f.measure(Family::Sans, said, size, 0.0), r.h);
                        // (A row that is pressed itself has all of its name on it.)
                        let part = |h: &&Hit| {
                            let both = Rect::intersect(h.area, words);
                            both.w > 0 && both.h > 0 && both.w < words.w
                        };
                        let under = hits.iter().find(part);
                        assert!(under.is_none(), "{said} is under {:?}", under.unwrap().target);
                    }
                }
            }
        }
    }
}

#[test]
fn a_low_screen_has_all_of_the_panel() {
    let f = fonts();
    for base in everywhere(2) {
        let v = View { room: 600, ..base };
        assert_eq!(height(&v), 600 - 2 * SCREEN_GAP);
        let d = layout(&v, None, &f, &SetAnim::default(), 0);
        assert_eq!(d.hits.iter().filter(|h| matches!(h.target, Target::Setting(24, ..))).count(), pages(v.compositor()).count());
        assert!(d.hits.iter().all(|h| h.area.bottom() <= height(&v)));
    }
}

#[test]
fn each_of_xics_settings_can_be_changed_and_put_back() {
    let f = fonts();
    let v = View { xic: Some(told()), ..view(2) };
    let hits: Vec<Hit> = pages("xic").flat_map(|p| whole(&v, p, &f).1).collect();
    let has = |a: Act| hits.iter().filter(|h| h.target == a.target()).count();
    for (i, s) in told().iter().enumerate() {
        let i = i as u8;
        let number = s.shape.starts_with("number");
        let of_others = ["binds", "night", "scale", "keyboard-layouts", "workspace-windows", "free-workspaces", "copies-except"].iter().any(|n| s.name.starts_with(n)) || crate::services::compositor::xic::theme::owns(&s.name);
        let once = usize::from(!of_others);
        if number {
            assert_eq!([has(Act::XicStep(i, 0)), has(Act::XicStep(i, 1)), has(Act::XicSlide(i)), has(Act::XicReset(i))], [once; 4], "{}", s.name);
        } else {
            let any = hits.iter().any(|h| matches!(h.target, Target::Setting(91 | 115 | 116 | 117, a, _) if a == i));
            assert_eq!(any, !of_others, "{}", s.name);
        }
    }
}

#[test]
fn a_setting_is_found_by_any_of_its_words_wherever_it_is() {
    let f = fonts();
    let first = |v: &View, text: &str| {
        let v = View { find: find::Find { on: true, text: text.into(), ..Default::default() }, ..v.clone() };
        find::found(&v, &f).into_iter().next().map(|n| (n.page, n.name))
    };
    let [plain, niri, xic] = everywhere(2);
    let at = |page: u8, name: &str| Some((page, name.to_string()));
    assert_eq!(first(&xic, "gaps"), at(PAGE_WINDOWS, "Space between windows"));
    assert_eq!(first(&xic, "corner-radius"), at(PAGE_LOOKS, "Round corners of windows"));
    assert_eq!(first(&xic, "microphone"), at(PAGE_GAMES, "Your voice too"));
    assert_eq!(first(&xic, "a-new"), at(PAGE_XIC, "a-new-one"));
    assert_eq!(first(&xic, "hyprland"), at(PAGE_SCREENS, "An empty workspace opens"));
    assert_eq!([first(&xic, "language"), first(&xic, "keyboard layout"), first(&xic, "swedish")], [at(PAGE_KEYBOARD, "Add a language"), at(PAGE_KEYBOARD, "Keyboard"), at(PAGE_KEYBOARD, "Swedish")]);
    assert_eq!([first(&xic, "caps lock"), first(&xic, "escape")], [at(PAGE_KEYBOARD, "Caps Lock is"), at(PAGE_KEYBOARD, "Caps Lock is")]);
    assert_eq!(first(&xic, "SHADOW colour"), at(PAGE_LOOKS, "Colour of the shadow"));
    assert_eq!(first(&plain, "dock"), at(PAGE_DOCK, "Dock"));
    assert_eq!(first(&plain, "autohide dock"), at(PAGE_DOCK, "When windows are near"));
    assert_eq!(first(&niri, "gaps").map(|(p, _)| p), Some(PAGE_LAYOUT));
    assert_eq!(first(&plain, "gaps"), None, "only xic and niri have those");
    assert_eq!(first(&xic, "no such thing"), None);
}

#[test]
fn typing_looks_for_a_setting_and_enter_goes_there() {
    let mut app = one_monitor();
    (app.settings, app.fonts) = (Some(0), Some(fonts()));
    let type_in = |app: &mut AppState, t: &str| t.chars().for_each(|c| app.settings_key(Key::Text(c.into())));
    type_in(&mut app, "clock");
    assert!(app.settings_find.on);
    app.settings_key(Key::Backspace);
    assert_eq!(app.settings_find.text, "cloc");
    app.settings_key(Key::Enter);
    assert_eq!((app.settings_page, app.settings_find.on), (PAGE_BAR, false));
    assert_eq!(app.settings_find.flash.as_deref(), Some("Parts"), "it is among them");
    assert!(app.settings_scroll > 0, "it is in sight");
    let d = layout(&app.settings_view(0), None, &fonts(), &app.settings_anim, app.settings_scroll);
    assert!(d.hits.iter().any(|h| h.target == Act::PartShown(crate::bar::parts::Part::Clock as u8).target()));
    // The one chosen is one of those found, however far the arrow went.
    type_in(&mut app, "clock");
    let found = find::found(&app.settings_view(0), &fonts()).len();
    (0..found + 5).for_each(|_| app.settings_key(Key::Down));
    assert_eq!(app.settings_find.pick, found - 1);
    app.settings_key(Key::Escape);
    assert!(!app.settings_find.on && !app.settings_anim.closing, "first the search goes");
    app.settings_key(Key::Text("q".into()));
    assert!(app.settings_anim.closing);
}

#[test]
fn the_arrows_go_through_the_pages_and_stop_at_the_ends() {
    let mut app = one_monitor();
    app.settings = Some(0);
    app.settings_key(Key::Up);
    assert_eq!(app.settings_page, PAGE_THEME);
    let there: Vec<u8> = pages("").collect();
    for p in there.iter().skip(1).chain(there.last()) {
        app.settings_key(Key::Down);
        assert_eq!(app.settings_page, *p);
    }
}

/// There is one border: xic's pages have none of their own, and say where it
/// is.
#[test]
fn the_border_of_windows_is_on_the_page_of_the_bars() {
    let f = fonts();
    let v = View { xic: Some(told()), ..view(1) };
    let theirs = |p: u8| whole(&v, p, &f).2.into_iter().filter(|n| n.name.to_lowercase().contains("border")).map(|n| n.name).collect::<Vec<_>>();
    assert_eq!(theirs(PAGE_THEME)[0], "Border");
    assert_eq!(theirs(PAGE_LOOKS), ["Border of windows", "The border comes along in"]);
    let mut app = one_monitor();
    (app.settings, app.settings_page) = (Some(0), PAGE_LOOKS);
    app.settings_press(Act::Page(PAGE_THEME).target());
    assert_eq!(app.settings_page, PAGE_THEME);
}

#[test]
fn a_monitor_is_called_what_a_person_calls_it() {
    assert_eq!(called(&[("eDP-2", "0xC1A5"), ("HDMI-A-1", "ASUS VG278HV")]), ["Laptop screen", "ASUS VG278HV"]);
    assert_eq!(called(&[("DP-1", "U2720Q"), ("DP-2", "U2720Q"), ("DP-3", ""), ("DP-4", "Unknown")]), ["U2720Q (DP-1)", "U2720Q (DP-2)", "DP-3", "DP-4"]);
}

#[test]
fn the_other_monitors_are_made_like_this_one() {
    let mut app = one_monitor();
    let mut other = Out::new(app.outs[0].output.clone());
    other.name = "B".into();
    app.outs.push(other);
    (app.settings, app.settings_page) = (Some(0), PAGE_BAR);
    app.bar_prefs.edit("B", |b| b.look = Some(2));
    for act in [Act::BarStyle(3), Act::BarDate, Act::Everywhere] {
        app.settings_press(act.target());
    }
    let (a, b) = (app.bar_prefs.of("A"), app.bar_prefs.of("B"));
    assert_eq!((b.style, b.date), (a.style, a.date));
    assert_eq!(b.look, Some(2), "that is another page's");
    app.settings_page = PAGE_DOCK;
    for act in [Act::DockEdge(2), Act::DockMode(0), Act::DockLook(3), Act::Everywhere] {
        app.settings_press(act.target());
    }
    assert_eq!((app.dock_look(0), app.dock_look(1)), (DockLook::Tabs, DockLook::Tabs));
    assert_eq!((app.dock_edge(1), app.dock_mode(1)), (app.dock_edge(0), app.dock_mode(0)));
    assert_eq!(app.dock_edge(1), Edge::ALL[2]);
    // Its size: the same choice as the bar's.
    let press = |app: &mut AppState, all: [Act; 3]| {
        for act in all {
            app.settings_press(act.target());
        }
        app.dock.size_of("A")
    };
    let size = press(&mut app, [Act::DockHeight(1), Act::DockIcons(3), Act::DockWidth(1)]);
    assert_eq!((size.height, size.icons, size.width), (app.bar_prefs.of("A").size.height, 83, Some(40)), "as high as the bar");
    app.settings_press(Act::Everywhere.target());
    assert_eq!(app.dock.size_of("B"), size);
    assert_eq!(press(&mut app, [Act::DockHeight(1), Act::DockIcons(1), Act::DockWidth(0)]), Default::default());
}

#[test]
fn screens_off_is_not_offered_on_xic() {
    let f = fonts();
    let has = |v: &View| layout(v, None, &f, &SetAnim::default(), 0).items.iter().any(|it| matches!(it, Item::Text { text, .. } if text == "Screens off"));
    let v = View { page: PAGE_LOCK, ..view(1) };
    assert!(has(&v));
    assert!(!has(&View { xic: Some(Vec::new()), ..v }));
}

#[test]
fn rows_clip_to_the_viewport_as_they_scroll() {
    let (f, anim, v) = (fonts(), SetAnim::default(), view(1));
    let mut c = Ctx::new(&v, PAGE_BAR, None, (&f, &anim), Rect::new(SIDE_W, 100, W - SIDE_W, 200), 40);
    let row = |y| (y, y + ROW_I);
    c.label(50, "above", ""); // fully above the viewport
    c.switch(c.x1 - SWITCH_W, 90, true, Act::Shadow.target()); // cut at its top
    c.label(row(90).1, "in", "");
    c.label(280, "edge", ""); // cut at the viewport's bottom
    c.label(300, "below", ""); // fully below
    c.y = 400;
    c.end();
    let shown = |t: &str| c.items.iter().find_map(|it| if let Item::Text { text, rect, .. } = it { (text == t).then_some(*rect) } else { None });
    assert!(shown("above").is_none() && shown("below").is_none() && shown("in").is_some());
    // A partially visible row keeps its natural rect (the render clips
    // it); its pointer target is the visible part only.
    assert!(shown("edge").is_some_and(|r| (r.y, r.h) == (280, ROW_H)));
    assert!(!c.hits.is_empty() && c.hits.iter().all(|h| h.area.y >= 100 && h.area.bottom() <= 300));
}

#[test]
fn the_scroll_clamps_to_the_content() {
    let f = fonts();
    let v = view(1);
    let d = layout(&v, None, &f, &SetAnim::default(), 9999);
    let max = shell::page(&v, v.page, None, (&f, &SetAnim::default()), 0).h - shell::viewport(&v).h;
    assert_eq!(d.scroll, max, "never past the last row");
    // Wheel steps clamp the same way (against the last laid-out height).
    let mut app = one_monitor();
    app.settings = Some(0);
    app.settings_page_h = 2000;
    let vp_h = shell::viewport(&app.settings_view(0)).h;
    app.settings_scroll_by(3);
    assert_eq!(app.settings_scroll, 3 * ROW_H);
    app.settings_scroll_by(1000);
    assert_eq!(app.settings_scroll, 2000 - vp_h);
    app.settings_scroll_by(-10000);
    assert_eq!(app.settings_scroll, 0);
}

#[test]
fn drag_motion_accumulates_and_flags_the_threshold() {
    let mut d = SettingsDrag { target: Target::Setting(30, 0, 0), scale: 1.0, margin: 0.0, last: (100.0, 100.0), acc: (0.0, 0.0), dragged: false };
    assert_eq!(d.motion(102.0, 101.0), (2.0, 1.0));
    assert!(!d.dragged, "jitter under the threshold is not a drag yet");
    assert_eq!(d.motion(106.0, 101.0), (4.0, 0.0));
    assert!(d.dragged);
    assert_eq!(d.acc, (6.0, 1.0));
}

#[test]
fn a_drag_owns_the_pointer_until_release() {
    let mut app = one_monitor();
    app.settings = Some(0);
    app.settings_page = PAGE_BAR;
    app.settings_drag = Some(SettingsDrag { target: Target::Setting(30, 0, 0), scale: 1.0, margin: 0.0, last: (0.0, 0.0), acc: (0.0, 0.0), dragged: false });
    let r = Rect::new(0, 0, 10, 10);
    app.settings_pointer_press(Hit { area: r, track: r, target: Act::Nav(0, PAGE_LOCK).target() }, 5.0, 5.0, true);
    assert_eq!(app.settings_page, PAGE_BAR, "a press mid-drag changes nothing");
    assert!(app.settings_drag.is_some(), "the drag survives until release");
}

#[test]
fn capture_routes_keys_and_escape_cancels_it_not_the_panel() {
    let mut app = one_monitor();
    app.settings = Some(0);
    app.settings_capture = Some(PAGE_KEYBINDS);
    app.settings_key(Key::Text("q".into()));
    assert!(app.settings.is_some(), "q is the page's while capturing");
    assert!(app.settings_capture.is_some());
    app.settings_key(Key::Escape);
    assert!(app.settings.is_some() && app.settings_capture.is_none(), "Escape ends the capture");
    app.settings_key(Key::Escape);
    assert!(app.settings_anim.closing, "the next Escape closes the panel");
}

#[test]
fn changing_page_resets_the_scroll_and_capture() {
    let mut app = one_monitor();
    app.settings = Some(0);
    app.settings_page = PAGE_BAR;
    app.settings_scroll = 40;
    app.settings_capture = Some(PAGE_KEYBINDS);
    app.settings_press(Target::Setting(24, 0, PAGE_LOCK));
    assert_eq!(app.settings_page, PAGE_LOCK);
    assert_eq!(app.settings_scroll, 0);
    assert!(app.settings_capture.is_none());
    // Without the niri backend the niri pages are unreachable.
    app.settings_press(Target::Setting(24, 0, PAGE_MONITORS));
    assert_eq!(app.settings_page, PAGE_THEME);
}

/// `XIQ_PREVIEW=/tmp/s.ppm XIQ_SCALE=1.5 cargo test settings_preview -- --ignored`
/// (also checks scaled drawing: the same layout, drawn larger).
/// `XIQ_PAGE=n` picks a page, `XIQ_NIRI=1` shows the niri section,
/// `XIQ_XIC=1` xic's, `XIQ_FOLDER=~/` looks for wallpapers there,
/// `XIQ_LANGUAGE=ger` for a language called that,
/// `XIQ_DEFAULT=n` for the list of default `n`,
/// `XIQ_SHORTCUT=wait`, `ask`, `two`, `new` or `find` for a shortcut being changed,
/// `XIQ_SCROLL=n` scrolls the page's rows, `XIQ_STYLE=n` has the bar in a style,
/// `XIQ_FREE=1` workspaces that belong to no screen.
#[test]
#[ignore]
fn settings_preview() {
    let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
    crate::config::accents::of_preview();
    let sc = std::env::var("XIQ_SCALE").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0);
    let scroll = std::env::var("XIQ_SCROLL").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
    let f = fonts();
    let mut v = view(2);
    if let Some(style) = std::env::var("XIQ_STYLE").ok().and_then(|s| s.parse().ok()) {
        v.mons.iter_mut().for_each(|m| m.bar.style = style);
        v.missing = vec![crate::bar::parts::Part::Battery];
    }
    let d = layout(&v, None, &f, &SetAnim::default(), scroll);
    let (w, h) = (up(W, sc), up(height(&v), sc));
    let mut fb = crate::ui::render::fb::Framebuf::new(w, h);
    fb.view().fill(0xFF_44_50_60);
    let mut b = fb.view().with_scale(sc);
    let r = crate::ui::scene::CpuRenderer::new(&f);
    r.render(&d.items[..d.page_start], &mut b.clipped(Rect::new(0, 0, W, height(&v))));
    r.render(&d.items[d.page_start..], &mut b.clipped(Rect::new(0, 0, W, height(&v))).clipped(shell::viewport(&v)));
    let mut out = format!("P6 {w} {h} 255\n").into_bytes();
    for y in 0..h {
        for x in 0..w {
            let p = fb.pixel(x, y);
            out.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
    }
    std::fs::write(path, out).unwrap();
}

#[test]
fn the_panel_hangs_in_the_middle_and_a_little_lower_until_it_is_open() {
    assert_eq!(hang(1080, 720, 1.0, 1.0), 180);
    assert_eq!(hang(1080, 720, 0.0, 1.0), 180 + RISE as i32);
    assert_eq!(hang(1080, 720, 1.0, 1.5), 270);
    assert!(hang(1080, 720, 0.4, 1.0) > hang(1080, 720, 0.8, 1.0));
    // On a screen it is too high for, as much is missing above as below.
    assert_eq!(hang(600, 720, 1.0, 1.0), -60);
}
