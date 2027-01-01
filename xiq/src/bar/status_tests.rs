use super::*;
use crate::services::compositor::opens::Opens;
use crate::services::sys::{BtDevice, Net};

fn fonts() -> FontSet {
    let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
    FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS))
}

/// What a bar of a laptop shows, to be changed by a test.
struct Bar {
    model: BarModel,
    stats: Stats,
    snap: Snapshot,
    tray: Vec<TrayIcon>,
    heart: crate::bar::heart::Look,
    lit: [f32; Part::ALL.len()],
    pinned: Option<Part>,
    size: Size,
}

fn laptop() -> Bar {
    use crate::services::compositor::Workspace;
    let ws = |id: i64| Workspace { id, idx: id, name: String::new(), output: "A".into(), active: id == 2, urgent: false };
    let mut model = BarModel { has_backlight: true, has_pulse: true, vol: 0.4, clock: "21:30".into(), date: "FRI \u{b7} DEC 25".into(), ..Default::default() };
    model.comp.workspaces = (1..=4).map(ws).collect();
    let snap = Snapshot {
        nets: vec![Net { ssid: "Home".into(), connected: true, ..Default::default() }],
        bt_on: Some(true),
        bt: vec![BtDevice { mac: "1".into(), name: "Headphones".into(), connected: true, battery: None }],
        ..Default::default()
    };
    let stats = Stats { battery: Some((0.84, true)), route: "wlan0".into(), ..Default::default() };
    let icon = |title: &str| TrayIcon { px: None, title: title.into() };
    Bar { model, stats, snap, tray: vec![icon("a"), icon("b")], heart: Default::default(), lit: Default::default(), pinned: None, size: Size::default() }
}

impl Bar {
    fn show<T>(&self, style: u8, how: impl FnOnce(&Show) -> T) -> T {
        let ws = Default::default();
        let look = Look { alpha: 1.0, ws: &ws, vol: 0.4, bright: 0.7, mute: 0.0, night: 0.0, heart: self.heart, lit: self.lit };
        let title = (style != crate::app::STYLE_NOTCH).then_some("a window with a rather long title, as they are");
        how(&Show { model: &self.model, look: &look, output: "A", stats: &self.stats, snap: &self.snap, tray: &self.tray, title, style, size: self.size, at: ScreenEdge::Top, pinned: self.pinned, fonts: &fonts() })
    }

    fn items(&self, parts: &Parts, side: Side, room: u32) -> (Vec<Item>, u32) {
        let outer = if side == Side::Left { 0 } else { 2000 };
        self.show(crate::app::STYLE_FULL, |s| s.lay(parts, side, Place { y: 0, h: 44, outer, room }))
    }

    /// The usual right side in that much room, from left to right.
    fn right(&self, room: u32) -> Vec<String> {
        said(&self.items(&Parts::usual(crate::app::STYLE_FULL), Side::Right, room).0)
    }
}

/// What can be pointed at and what can be read, from left to right.
fn said(items: &[Item]) -> Vec<String> {
    let mut all: Vec<(u32, String)> = items
        .iter()
        .filter_map(|it| match it {
            Item::Panel { rect, tag: Some(t), .. } => Some((rect.x, format!("{t:?}").replace("Open(", "").replace(')', ""))),
            Item::Text { rect, text, .. } => Some((rect.x, text.clone())),
            _ => None,
        })
        .collect();
    all.sort_by_key(|(x, _)| *x);
    all.into_iter().map(|(_, s)| s).collect()
}

fn icons(items: &[Item]) -> Vec<Icon> {
    items.iter().filter_map(|it| if let Item::Icon { icon, .. } = it { Some(*icon) } else { None }).collect()
}

const ALL: [&str; 11] = ["Tray(0", "Tray(1", "Sound", "Volume", "Brightness", "Net", "Bluetooth", "Battery", "84%", "Pulse", "System"];

#[test]
fn a_side_shows_what_there_is_in_the_order_it_was_put_in() {
    let bar = laptop();
    assert_eq!(bar.right(2000), ALL);
    let mut parts = Parts::usual(crate::app::STYLE_FULL);
    parts.put(Part::Net, Side::Left, Some(Part::Workspaces));
    parts.put(Part::System, Side::Right, Some(Part::Tray));
    parts.change(Part::Net, |s| s.text = true);
    parts.change(Part::Volume, |s| s.shown = false);
    parts.change(Part::Tray, |s| s.shown = false);
    let left = said(&bar.items(&parts, Side::Left, 2000).0);
    assert_eq!(left[..4], ["Launcher", "Net", "Home", "Workspace(1"]);
    assert!(left.last().unwrap().starts_with("a window"));
    assert_eq!(said(&bar.items(&parts, Side::Right, 2000).0), ["System", "Sound", "Brightness", "Bluetooth", "Battery", "84%", "Pulse"]);
}

#[test]
fn a_machine_without_them_has_no_battery_backlight_bluetooth_or_pulse() {
    let mut bar = laptop();
    (bar.stats.battery, bar.model.has_backlight, bar.snap.bt_on) = (None, false, None);
    bar.model.has_pulse = false;
    bar.tray.clear();
    let (items, whole) = bar.items(&Parts::usual(crate::app::STYLE_FULL), Side::Right, 2000);
    assert_eq!(said(&items), ["Sound", "Volume", "Net", "System"]);
    // Nor a gap where they would be.
    assert_eq!(whole, 16 + 8 + 56 + 18 + 16 + 18 + 12);
}

#[test]
fn a_side_ends_where_it_is_to_and_says_how_far_it_reaches() {
    let bar = laptop();
    let parts = Parts::usual(crate::app::STYLE_FULL);
    let whole = bar.show(crate::app::STYLE_FULL, |s| s.whole(&parts, Side::Right));
    let (items, reach) = bar.items(&parts, Side::Right, whole);
    assert_eq!((reach, said(&items)), (whole, ALL.map(String::from).to_vec()), "in just as much room as that");
    let tagged = items.iter().filter_map(|it| if let Item::Panel { rect, tag: Some(_), .. } = it { Some(*rect) } else { None });
    let (from, to) = tagged.fold((u32::MAX, 0), |(a, b), r| (a.min(r.x), b.max(r.right())));
    assert_eq!((from, to), (2000 - whole, 2000));
}

#[test]
fn with_less_room_what_tells_least_goes_first() {
    let bar = laptop();
    let mut room = 2000;
    let mut steps: Vec<Vec<String>> = Vec::new();
    while room > 0 {
        let now = bar.right(room);
        if steps.last() != Some(&now) {
            steps.push(now);
        }
        room -= 1;
    }
    let gone: Vec<Vec<String>> = steps.windows(2).map(|w| w[0].iter().filter(|s| !w[1].contains(s)).cloned().collect()).collect();
    let expected: [&[&str]; 10] = [&["84%"], &["Tray(0", "Tray(1"], &["Pulse"], &["Brightness"], &["Volume"], &["Sound"], &["Net"], &["Bluetooth"], &["Battery"], &["System"]];
    assert_eq!(gone, expected);
}

#[test]
fn what_new_windows_are_shows_where_it_can_be_chosen() {
    let mut bar = laptop();
    let mut parts = Parts::usual(crate::app::STYLE_FULL);
    let right = |bar: &Bar, parts: &Parts| bar.items(parts, Side::Right, 2000).0;
    let told = |items: &[Item]| said(items).contains(&"NewWindows".to_string());
    assert!(!told(&right(&bar, &parts)), "the compositor does not say");
    for (floats, icon, says) in [(false, Icon::Columns, "tiling"), (true, Icon::Floating, "floating")] {
        // The workspace that shows here is not as the others are.
        bar.model.comp.workspaces[1].name = "2".into();
        bar.model.comp.opens = Some(Opens { float: !floats, own: Some(vec![("2".into(), floats)]) });
        let items = right(&bar, &parts);
        assert!(told(&items) && icons(&items).contains(&icon));
        let names = said(&items);
        let at = |name: &str| names.iter().position(|n| n == name);
        assert_eq!(at("NewWindows").map(|k| k + 1), at("Sound"), "{names:?}");
        assert!(!said(&items).contains(&says.to_string()));
        parts.change(Part::NewWindows, |s| s.text = true);
        assert!(said(&right(&bar, &parts)).contains(&says.to_string()));
        parts.change(Part::NewWindows, |s| s.text = false);
    }
}

#[test]
fn the_launchers_mark_is_first_and_lit_as_it_opens() {
    let mut bar = laptop();
    let parts = Parts::usual(crate::app::STYLE_FULL);
    let (items, _) = bar.items(&parts, Side::Left, 2000);
    assert_eq!((said(&items)[0].as_str(), icons(&items)), ("Launcher", vec![Icon::MarkBehind, Icon::Mark]));
    bar.lit[Part::Launcher as usize] = 1.0;
    assert_eq!(bar.items(&parts, Side::Left, 2000).0.len(), items.len() + 1);
    // Of what has too little room it goes last.
    assert_eq!(said(&bar.items(&parts, Side::Left, 18).0), ["Launcher"]);
}

#[test]
fn the_heart_grows_out_of_an_icons_room_and_is_lit_under_the_pointer() {
    use crate::bar::heart::{self, Look};
    let mut bar = laptop();
    let heart = |bar: &Bar| {
        let items = bar.items(&Parts::usual(crate::app::STYLE_FULL), Side::Right, 2000).0;
        let heart = items.iter().find_map(|it| if let Item::Swelling { rect, size, color, .. } = it { Some((*rect, *size, *color)) } else { None });
        (heart.expect("the heart"), items.len())
    };
    let ((room, size, color), items) = heart(&bar);
    assert_eq!((size, color), (ICON as f32, heart::color(heart::REST)));
    (bar.heart, bar.lit[Part::Pulse as usize]) = (Look { rate: heart::MOST, swell: heart::SWELL }, 1.0);
    let ((same, large, hot), more) = heart(&bar);
    // What is drawn again is the same room, and the largest it gets fits into it.
    assert!(same == room && large > size && large <= room.w as f32, "{large} in {room:?}");
    assert_eq!((hot, more), (heart::color(heart::MOST), items + 1));
}

#[test]
fn a_title_is_cut_to_its_room_and_gone_where_little_is_left() {
    let bar = laptop();
    let parts = Parts::usual(crate::app::STYLE_FULL);
    let of = |room| {
        let (items, reach) = bar.items(&parts, Side::Left, room);
        assert!(reach <= room, "{reach} in {room}");
        said(&items).into_iter().find(|s| s.starts_with('a'))
    };
    assert!(of(2000).unwrap().ends_with("they are"));
    let cut = of(200).unwrap();
    assert!(cut.starts_with("a win") && !cut.ends_with("are"));
    assert_eq!(of(110), None);
}

#[test]
fn the_network_is_the_way_out_to_the_internet() {
    let of = |route: &str, connected: bool| {
        let mut bar = laptop();
        (bar.stats.route, bar.snap.nets[0].connected) = (route.into(), connected);
        let (icon, on, says) = bar.show(crate::app::STYLE_FULL, |s| s.net());
        (icon, on, says)
    };
    assert_eq!(of("wlan0", true), (Icon::Wifi, true, "Home".into()));
    assert_eq!(of("proton0", true), (Icon::Wifi, true, "Home".into()), "through a VPN over it");
    assert_eq!(of("enp2s0", true), (Icon::Ethernet, true, "wired".into()), "both, but this is used");
    assert_eq!(of("wlan0", false), (Icon::Wifi, true, "wifi".into()));
    assert_eq!(of("", false), (Icon::Wifi, false, "offline".into()));
}

#[test]
fn texts_tell_of_the_sound_and_the_device() {
    let mut bar = laptop();
    let mut parts = Parts::usual(crate::app::STYLE_FULL);
    for part in [Part::Sound, Part::Bluetooth] {
        parts.change(part, |s| s.text = true);
    }
    let texts = |bar: &Bar| -> Vec<String> { said(&bar.items(&parts, Side::Right, 2000).0) };
    let now = texts(&bar);
    assert!(["40%", "Headphones"].iter().all(|t| now.iter().any(|s| s == t)), "{now:?}");
    (bar.model.muted, bar.snap.bt[0].connected) = (true, false);
    let now = texts(&bar);
    assert!(now.contains(&"muted".into()) && !now.contains(&"Headphones".into()));
    assert!(icons(&bar.items(&parts, Side::Right, 2000).0).contains(&Icon::SpeakerMuted));
}

#[test]
fn a_popup_hangs_under_the_middle_of_its_icon() {
    let bar = laptop();
    let (items, _) = bar.items(&Parts::usual(crate::app::STYLE_FULL), Side::Right, 2000);
    assert_eq!(hangs_at(&items, Part::System, ScreenEdge::Top), Some(2000 - 6));
    assert!(hangs_at(&items, Part::Sound, ScreenEdge::Top) < hangs_at(&items, Part::Net, ScreenEdge::Top));
    assert_eq!(hangs_at(&[], Part::System, ScreenEdge::Top), None);
}

#[test]
fn an_icon_is_lit_while_its_popup_is_open_and_marked_while_that_stays() {
    let mut bar = laptop();
    let panels = |bar: &Bar| bar.items(&Parts::usual(crate::app::STYLE_FULL), Side::Right, 2000).0.iter().filter(|i| matches!(i, Item::Panel { style, .. } if style.bg.is_some())).count();
    let rest = panels(&bar);
    bar.lit[Part::Net as usize] = 1.0;
    assert_eq!(panels(&bar), rest + 1);
    bar.pinned = Some(Part::Net);
    assert_eq!(panels(&bar), rest + 2);
}

/// Draws the bars at each size, for eyeballing:
/// `XIQ_PREVIEW=/path.ppm cargo test bars_preview -- --ignored`.
#[test]
#[ignore]
fn bars_preview() {
    use crate::app::{BAR_STYLES, STYLE_FULL, STYLE_NOTCH};
    use crate::bar::{full, notch};
    let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
    crate::config::accents::of_preview();
    let (w, row) = (1600, 110);
    let mut bar = laptop();
    bar.lit[Part::Net as usize] = 1.0;
    bar.lit[Part::System as usize] = 1.0;
    let hearts = [(50.0, 0.0), (95.0, 0.12), (180.0, 0.25)].map(|(rate, swell)| crate::bar::heart::Look { rate, swell });
    bar.model.comp.opens = Some(Opens::default());
    bar.pinned = Some(Part::Net);
    let mut texts = Parts::usual(STYLE_FULL);
    for part in [Part::Net, Part::Bluetooth, Part::Sound] {
        texts.change(part, |s| s.text = true);
    }
    texts.put(Part::Battery, Side::Left, Some(Part::Workspaces));
    texts.put(Part::Clock, Side::Right, None);
    texts.put(Part::Net, Side::Middle, None);
    let sizes = [Size::default(), Size { width: 80, height: 36, zoom: 85 }, Size { width: 140, height: 60, zoom: 140 }];
    let rows: Vec<(u8, Size, Parts)> = (0..BAR_STYLES.len() as u8).flat_map(|style| sizes.map(|s| (style, s, if s.zoom == 100 { Parts::usual(style) } else { texts }))).collect();
    let mut fb = crate::ui::render::fb::Framebuf::new(w, row * rows.len() as u32);
    fb.view().fill(0xFF_50_60_70);
    let fonts = fonts();
    for (i, (style, size, parts)) in rows.into_iter().enumerate() {
        bar.size = size;
        bar.heart = hearts[i % 3];
        bar.stats.route = ["wlan0", "enp2s0"][i % 2].into();
        bar.model.comp.opens = Some(Opens { float: i % 3 == 2, own: None });
        let mut items = bar.show(style, |s| {
            if style != STYLE_NOTCH {
                return full::layout(s, &parts, Some(("Artist \u{2014} Song", 1.0)), w).items;
            }
            let g = notch::Geom::sized(w, size);
            let bump = notch::bump_width(&bar.model, g.bar_w, &fonts);
            let root = notch::notch_scene(&bar.model, 1.0, size, true, g.bar_w, bump, g.side_f, 0, false);
            let mut items = crate::ui::scene::layout(&root, w, size.h() + N::BUMP_H, &fonts);
            let middle = notch::middle_half(&bar.model, size, true, &fonts);
            let ([left, right], song) = notch::sides(g.bar_w, bump, middle, Some(220.0), s.whole(&parts, Side::Left));
            let x = (w - g.bar_w) / 2;
            items.extend(s.lay(&parts, Side::Left, Place { y: 0, h: size.h(), outer: x + N::PAD_H, room: left }).0);
            items.extend(s.lay(&parts, Side::Right, Place { y: 0, h: size.h(), outer: x + g.bar_w - N::PAD_H, room: right }).0);
            notch::droplet_items(&mut items, "Artist \u{2014} Song", size.h(), w, bump, 1.0, 0, 1.0, song);
            items
        });
        crate::ui::scene::translate_items(&mut items, 0, i as u32 * row);
        crate::ui::scene::CpuRenderer::new(&fonts).render(&items, &mut fb.view());
    }
    fb.save_ppm(&path);
}
