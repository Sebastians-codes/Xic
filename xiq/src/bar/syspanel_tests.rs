use super::*;
use crate::services::sys::{AudioDev, BtDevice, Found, Net, Vpn};

fn fonts() -> FontSet {
    let p = || crate::ui::render::font::Painter::new(N::MONO_FONTS[0]).unwrap();
    FontSet::new(p(), p())
}

/// Under its icon, as far as the bar's end and the clock leave room.
#[test]
fn a_popup_hangs_under_its_icon_within_its_room() {
    let room = (1035, 1455);
    assert_eq!(left_of(1240, room), 1240 - 190);
    assert_eq!((left_of(1040, room), left_of(1450, room)), (1035, 1455 - 380));
    let g = geom(left_of(1450, room), room, 300).unwrap();
    assert_eq!((g.margin_left, g.body_w, g.h), (1455 - 380 - F as i32, 380, 300));
    // Less room than it is wide: as wide as that.
    let narrow = (1035, 1335);
    assert_eq!((left_of(1040, narrow), left_of(1330, narrow)), (1035, 1035));
    assert_eq!(geom(1035, narrow, 300).unwrap().body_w, 300);
    assert!(geom(1035, (1035, 1200), 300).is_none(), "too little to be of use");
}

/// A popup of these, at rest.
fn view<'a>(popup: Popup, stats: &'a Stats, snap: &'a Snapshot, night: &'a NightLight) -> View<'a> {
    View { popup, vol: 0.4, muted: false, stats, battery: None, battery_apart: true, snap, night, hover: None, tray: &[], page: 0, asking: None, adding: None, sure: None }
}

/// A machine with one of everything.
fn full() -> (Stats, Snapshot, NightLight) {
    let stats = Stats { cpu: 0.5, ram: 0.25, disk: 0.75, battery: Some((0.84, false)), route: "wlan0".into() };
    let net = |ssid: &str, signal, connected| Net { ssid: ssid.into(), signal, connected, ..Default::default() };
    let device = |name: &str, label: &str| AudioDev { name: name.into(), label: label.into() };
    let phones = BtDevice { mac: "1:1".into(), name: "Headphones".into(), connected: true, battery: Some(70) };
    let snap = Snapshot {
        wifi_on: true,
        nets: vec![net("Home", 90, true), net("Cafe", 40, false)],
        vpns: vec![Vpn { name: "Proton".into(), active: true }],
        bt_on: Some(true),
        bt: vec![phones],
        sinks: vec![device("a", "Speakers"), device("b", "Headphones")],
        sink: "a".into(),
        sources: vec![device("c", "Microphone")],
        source: "c".into(),
        profile: "balanced".into(),
        ..Default::default()
    };
    (stats, snap, NightLight::fixed(true, 4500))
}

#[test]
fn each_popup_has_what_it_is_for_and_nothing_of_the_others() {
    use Target::*;
    let (stats, snap, night) = full();
    let targets = |popup| -> Vec<Target> { layout(380, &view(popup, &stats, &snap, &night), &fonts()).hits.iter().map(|h| h.target).collect() };
    assert_eq!(targets(Popup::Net), [SysWifi, SysNet(0), SysNet(1), SysVpn(0), SysSection(W::Net)]);
    assert_eq!(targets(Popup::Bluetooth), [SysBt, SysBtDev(0), SysBtSearch, SysSection(W::Bt)]);
    assert_eq!(targets(Popup::Sound), [SysMute, SysVolume, SysSink(0), SysSink(1), SysSource(0), SysSection(W::Audio)]);
    let profiles = [SysProfile(0), SysProfile(1), SysProfile(2)];
    assert_eq!(targets(Popup::Battery), [profiles.as_slice(), &[SysSection(W::Power)]].concat());
    let power = N::POWER_ICONS.map(SysPower);
    assert_eq!(targets(Popup::System), [&[SysNight, SysNightSlider], power.as_slice(), &[SysSection(W::Stats), SysSection(W::Night)]].concat());
}

/// The machine's popup, with so many tray icons.
fn laid_power(tray: usize, hover: Option<Target>, sure: Option<u8>) -> Layout {
    let (stats, snap, night) = full();
    let tray: Vec<_> = (0..tray).map(|i| TrayIcon { px: None, title: format!("App {i}") }).collect();
    layout(380, &View { tray: &tray, hover, sure, ..view(Popup::System, &stats, &snap, &night) }, &fonts())
}

#[test]
fn the_power_icons_say_what_they_do_and_whether_they_ask() {
    let names = N::POWER_ICONS.map(|i| N::POWER[i as usize].name);
    assert_eq!(names, ["Lock", "Logout", "Reboot", "Shutdown"]);
    assert_eq!(N::POWER_ICONS.map(|i| N::POWER[i as usize].ends), [false, true, true, true]);
    let over = Some(Target::SysPower(4));
    assert!(!texts(&laid_power(2, None, None)).contains(&"Shutdown"));
    assert!(texts(&laid_power(2, over, None)).contains(&"Shutdown"));
    for tray in [0, TRAY_BESIDE, TRAY_BESIDE + 1] {
        let asks = laid_power(tray, over, Some(4));
        assert!(texts(&asks).contains(&"Shutdown? click again"), "whole beside {tray}: {:?}", texts(&asks));
    }
}

#[test]
fn many_tray_icons_have_a_row_of_their_own() {
    let row = |l: &Layout, t| l.hits.iter().find(|h| h.target == t).unwrap().area;
    for tray in [1, TRAY_BESIDE, TRAY_BESIDE + 1, 9] {
        let laid = laid_power(tray, None, None);
        let (power, icon) = (row(&laid, Target::SysPower(4)), row(&laid, Target::Tray(0)));
        assert_eq!(power.y == icon.y, tray <= TRAY_BESIDE, "{tray}");
        assert!(power.y < icon.y || power.x + power.w <= icon.x, "{tray}");
    }
}

#[test]
fn the_battery_is_the_machine_s_where_it_has_no_popup() {
    let (stats, snap, night) = full();
    let laid = |battery_apart| layout(380, &View { battery_apart, ..view(Popup::System, &stats, &snap, &night) }, &fonts());
    let (own, all) = (laid(true), laid(false));
    let profile = |l: &Layout| l.hits.iter().any(|h| h.target == Target::SysProfile(0));
    assert_eq!((profile(&own), texts(&own).contains(&"BAT")), (false, false));
    assert_eq!((profile(&all), texts(&all).contains(&"BAT")), (true, true));
}

#[test]
fn the_battery_tells_how_long_it_lasts_and_how_it_is() {
    let (stats, snap, night) = full();
    let cell = More { state: State::Discharging, watts: 12.44, minutes: Some(202), health: Some(0.96), cycles: Some(68) };
    let told = |more| {
        let laid = layout(380, &View { battery: Some(more), ..view(Popup::Battery, &stats, &snap, &night) }, &fonts());
        texts(&laid).iter().map(|t| t.to_string()).collect::<Vec<_>>()
    };
    let on_battery = told(cell);
    for part in ["84%", "TIME LEFT", "3 h 20 min", "USES", "12.4 W", "96%", "68"] {
        assert!(on_battery.iter().any(|t| t == part), "{part}: {on_battery:?}");
    }
    assert!(told(More { state: State::Charging, minutes: Some(48), ..cell }).iter().any(|t| t == "48 min"));
    let full = told(More { state: State::Full, watts: 0.0, minutes: None, health: None, cycles: None });
    assert!(full.iter().any(|t| t == "full, on power") && !full.iter().any(|t| t == "USES"));
    assert_eq!([lasting(0), lasting(59), lasting(60), lasting(118)], ["1 min", "59 min", "1 h", "2 h"]);
}

#[test]
fn a_machine_that_has_less_is_told_of_less() {
    let (stats, none, night) = (Stats::default(), Snapshot::default(), NightLight::fixed(false, 4500));
    let laid = |popup| layout(380, &view(popup, &stats, &none, &night), &fonts());
    assert!(texts(&laid(Popup::Bluetooth)).contains(&"no adapter"));
    assert!(!laid(Popup::System).hits.iter().any(|h| matches!(h.target, Target::SysProfile(_) | Target::Tray(_))));
    // (Without a battery nothing opens its popup.)
    for popup in Popup::ALL.into_iter().filter(|p| *p != Popup::Battery) {
        assert!(laid(popup).content_h >= ROW, "{popup:?}");
    }
}

#[test]
fn a_mute_sound_says_so_and_keeps_its_level() {
    let (stats, snap, night) = full();
    let of = |muted| layout(380, &View { muted, ..view(Popup::Sound, &stats, &snap, &night) }, &fonts());
    assert!(texts(&of(false)).contains(&"40%") && !texts(&of(false)).contains(&"muted"));
    assert!(texts(&of(true)).contains(&"muted") && !texts(&of(true)).contains(&"40%"));
    let fill = |l: &Layout| l.items.iter().filter_map(|i| if let Item::Panel { rect, .. } = i { Some(rect.w) } else { None }).collect::<Vec<_>>();
    assert_eq!(fill(&of(false)), fill(&of(true)));
}

fn nets(count: usize) -> Snapshot {
    let net = |i| Net { ssid: format!("Net {i}"), signal: 90 - i as u8, ..Default::default() };
    Snapshot { wifi_on: true, nets: (0..count).map(net).collect(), ..Default::default() }
}

fn laid(snap: &Snapshot, page: usize, asking: Option<Asking>) -> Layout {
    let (stats, night) = (Stats::default(), NightLight::fixed(false, 4500));
    layout(420, &View { page, asking, ..view(Popup::Net, &stats, snap, &night) }, &fonts())
}

fn wifi(l: &Layout) -> Vec<Target> {
    let ours = |t: &Target| matches!(t, Target::SysNet(_) | Target::SysMoreNets | Target::SysNetBack | Target::SysNetJoin);
    l.hits.iter().map(|h| h.target).filter(ours).collect()
}

#[test]
fn a_few_networks_are_shown_at_a_time_and_all_can_be_reached() {
    use Target::{SysMoreNets as More, SysNet as Row};
    assert_eq!(wifi(&laid(&nets(4), 0, None)), [Row(0), Row(1), Row(2), Row(3)]);
    let ten = nets(10);
    assert_eq!(wifi(&laid(&ten, 0, None)), [Row(0), Row(1), Row(2), Row(3), More]);
    assert_eq!(wifi(&laid(&ten, 1, None)), [Row(4), Row(5), Row(6), Row(7), More]);
    // As high as the others, so that the pointer stays on what turns them.
    assert_eq!(wifi(&laid(&ten, 2, None)), [Row(6), Row(7), Row(8), Row(9), More]);
    assert_eq!(wifi(&laid(&nets(5), 2, None)), [Row(1), Row(2), Row(3), Row(4), More], "some went out of sight");
    assert_eq!(wifi(&laid(&nets(0), 0, None)), []);
}

fn asking(ssid: &str, row: usize) -> Asking<'_> {
    Asking { ssid, row, typed: 0, says: "password", wrong: Some("too short"), open: true }
}

fn texts(l: &Layout) -> Vec<&str> {
    l.items.iter().filter_map(|i| if let Item::Text { text, .. } = i { Some(text.as_str()) } else { None }).collect()
}

/// Where the row of `target` is.
fn at(l: &Layout, target: Target) -> u32 {
    l.hits.iter().find(|h| h.target == target).unwrap().area.y
}

#[test]
fn a_password_is_asked_for_under_its_network_which_stays_where_it_was_clicked() {
    use Target::{SysNet as Row, SysNetBack as Back};
    let ten = nets(10);
    for row in 0..4 {
        let (list, field) = (laid(&ten, 1, None), laid(&ten, 1, Some(asking(&format!("Net {}", 4 + row), row))));
        assert_eq!(at(&field, Back), at(&list, Row(4 + row as u8)), "{row}");
        assert_eq!(field.content_h, list.content_h, "the panel stays as high, or the pointer could be out of it");
    }
    assert_eq!(wifi(&laid(&ten, 0, Some(asking("Net 1", 1)))), [Row(0), Back, Row(2), Row(3)], "the others can be clicked still");
    assert_eq!(wifi(&laid(&nets(2), 0, Some(asking("Net 1", 1)))), [Row(0), Back]);
}

/// Networks come, go and change places as their signals do.
#[test]
fn the_field_stays_wherever_its_network_goes() {
    use Target::{SysNet as Row, SysNetBack as Back};
    let elsewhere = laid(&nets(10), 0, Some(asking("Net 8", 1)));
    assert_eq!(wifi(&elsewhere), [Row(0), Back, Row(1), Row(2)]);
    assert!(texts(&elsewhere).contains(&"82%"));
    assert_eq!(wifi(&laid(&nets(0), 0, Some(asking("Net 8", 3)))), [Back], "out of sight");
}

#[test]
fn what_is_typed_is_never_shown_and_fits_however_long_it_is() {
    let snap = nets(10);
    let of = |typed, wrong| laid(&snap, 0, Some(Asking { typed, wrong, ..asking("Net 1", 1) }));
    let (empty, short, full) = (of(0, Some("too short")), of(3, Some("too short")), of(300, None));
    let has = |l: &Layout, text| texts(l).contains(&text);
    assert_eq!([has(&empty, "password"), has(&empty, "too short"), has(&empty, "connect")], [true, false, false]);
    assert_eq!([has(&short, "password"), has(&short, "too short"), has(&short, "connect")], [false, true, false]);
    assert_eq!([has(&full, "password"), has(&full, "too short"), has(&full, "connect")], [false, false, true]);
    assert!(wifi(&full).contains(&Target::SysNetJoin) && !wifi(&short).contains(&Target::SysNetJoin));
    let right = F + 420 - PAD_X;
    assert!(full.items.iter().all(|i| if let Item::Panel { rect, .. } = i { rect.right() <= right } else { true }));
}

fn found(count: usize) -> Snapshot {
    let device = |i| Found { mac: format!("{i}:{i}"), name: format!("Device {i}") };
    Snapshot { bt_on: Some(true), searching: true, found: (0..count).map(device).collect(), ..Default::default() }
}

fn laid_bt(snap: &Snapshot, adding: Option<Adding>) -> Layout {
    let (stats, night) = (Stats::default(), NightLight::fixed(false, 4500));
    layout(420, &View { adding, ..view(Popup::Bluetooth, &stats, snap, &night) }, &fonts())
}

fn bt(l: &Layout) -> Vec<Target> {
    use Target::*;
    let ours = |t: &Target| matches!(t, SysBtSearch | SysBtFound(_) | SysBtMore | SysBtBack | SysBtYes | SysBtNo);
    l.hits.iter().map(|h| h.target).filter(ours).collect()
}

fn pairing(row: usize, field: Field<'_>) -> Option<Adding<'_>> {
    Some(Adding { page: 0, pairing: Some(Pairing { mac: "1:1", name: "Device 1", row, field }) })
}

#[test]
fn found_devices_are_shown_a_few_at_a_time() {
    use Target::{SysBtFound as Row, SysBtMore as More, SysBtSearch as Search};
    let on = |page| Some(Adding { page, pairing: None });
    assert_eq!(bt(&laid_bt(&found(9), None)), [Search], "until they are searched for");
    assert_eq!(bt(&laid_bt(&found(2), on(0))), [Search, Row(0), Row(1)]);
    assert_eq!(bt(&laid_bt(&found(9), on(0))), [Search, Row(0), Row(1), Row(2), Row(3), More]);
    assert_eq!(bt(&laid_bt(&found(9), on(2))), [Search, Row(5), Row(6), Row(7), Row(8), More]);
    let none = laid_bt(&found(0), on(0));
    assert_eq!(bt(&none), [Search]);
    assert!(texts(&none).contains(&"put it in pairing mode"));
    let off = Snapshot { bt_on: Some(false), ..Default::default() };
    assert_eq!(bt(&laid_bt(&off, None)), []);
}

/// Devices come and go all the time while they are searched for.
#[test]
fn the_panel_stays_as_high_whatever_is_found_or_paired() {
    let high = |count, adding| laid_bt(&found(count), adding).content_h;
    let all = high(0, Some(Adding { page: 0, pairing: None }));
    for count in [1, 4, 5, 9] {
        assert_eq!(high(count, Some(Adding { page: 1, pairing: None })), all, "{count}");
        assert_eq!(high(count, pairing(0, Field::Says("x"))), all, "{count}");
    }
    assert_eq!(high(0, pairing(3, Field::Compare("004213"))), all);
}

#[test]
fn a_device_is_paired_where_it_was_clicked() {
    use Target::{SysBtBack as Back, SysBtFound as Row, SysBtNo as No, SysBtSearch as Search, SysBtYes as Yes};
    let list = laid_bt(&found(4), Some(Adding { page: 0, pairing: None }));
    let of = |field| laid_bt(&found(4), pairing(1, field));
    let asked = of(Field::Compare("004213"));
    assert_eq!(at(&asked, Back), at(&list, Row(1)));
    assert_eq!(bt(&asked), [Search, Row(0), Back, No, Yes, Row(2), Row(3)]);
    assert!(texts(&asked).contains(&"004213"));
    assert_eq!(bt(&laid_bt(&found(0), pairing(1, Field::Says("x")))), [Search, Back], "out of reach meanwhile");
}

#[test]
fn a_code_is_shown_as_far_as_it_is_typed_and_sent_once_it_is_whole() {
    let of = |field| laid_bt(&found(2), pairing(1, field));
    let has = |l: &Layout, all: &[&str]| all.iter().all(|t| texts(l).contains(t));
    assert!(has(&of(Field::Type { code: "004213", typed: 2 }), &["00", "4213"]));
    assert!(has(&of(Field::Type { code: "004213", typed: 9 }), &["004213"]), "Enter counts as one");
    let enter = |typed, ready| of(Field::Enter { typed, says: "the code it shows", ready });
    assert!(has(&enter("", false), &["the code it shows"]));
    let (part, whole) = (enter("12", false), enter("123456", true));
    assert!(has(&part, &["12"]) && !bt(&part).contains(&Target::SysBtYes));
    assert!(has(&whole, &["123456", "pair"]) && bt(&whole).contains(&Target::SysBtYes));
}

#[test]
fn slider_maps_to_temperature() {
    let t = Rect::new(100, 0, 200, 6);
    assert_eq!(slider_temp(t, 100.0), N::NIGHT_MIN);
    assert_eq!(slider_temp(t, 300.0), N::NIGHT_MAX);
    assert_eq!(slider_temp(t, 200.0), (N::NIGHT_MIN + N::NIGHT_MAX) / 2);
}

/// Draws the popups beside each other, for eyeballing:
/// `XIQ_PREVIEW=/path.ppm cargo test popups_preview -- --ignored`.
#[test]
#[ignore]
fn popups_preview() {
    let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
    let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
    let f = FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS));
    let (stats, snap, night) = full();
    let cell = More { state: State::Discharging, watts: 12.4, minutes: Some(202), health: Some(0.96), cycles: Some(68) };
    let tray = [TrayIcon { px: None, title: "Chat".into() }, TrayIcon { px: None, title: "Files".into() }];
    let w = BODY_W as u32 + 2 * F;
    let mut fb = crate::ui::render::fb::Framebuf::new(Popup::ALL.len() as u32 * w, 420);
    fb.view().fill(0xFF_30_30_30);
    for (i, popup) in Popup::ALL.into_iter().enumerate() {
        let hover = match popup {
            Popup::Sound => Some(Target::SysMute),
            Popup::System => Some(Target::SysPower(4)),
            _ => None,
        };
        let lay = layout(BODY_W as u32, &View { hover, sure: Some(4), tray: &tray, battery: Some(cell), ..view(popup, &stats, &snap, &night) }, &f);
        let h = panel_h(lay.content_h);
        let mut all = items(&Geom { margin_left: 0, w, h, body_w: BODY_W as u32 }, &lay, h);
        crate::ui::scene::translate_items(&mut all, i as u32 * w, 0);
        crate::ui::scene::CpuRenderer::new(&f).render(&all, &mut fb.view());
    }
    fb.save_ppm(&path);
}
