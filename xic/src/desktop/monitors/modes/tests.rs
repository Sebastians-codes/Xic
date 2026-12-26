use layout::{MonitorId, Point};

use super::*;
use crate::desktop::{Options, Plug};
use crate::render::scale;

#[test]
fn accepts_a_size_and_rate_of_each_monitor_and_shows_them_alike() {
    let all = read_modes("DP-1@2560x1440:143.981;Make One 24 A@ 1920 x 1080").expect("both are");
    assert_eq!(
        (all[0].size, all[0].refresh),
        (Size { w: 2560, h: 1440 }, Some(143_981))
    );
    assert_eq!(
        (all[1].size, all[1].refresh),
        (Size { w: 1920, h: 1080 }, None)
    );
    let told = show_modes(&all);
    assert_eq!(told, "DP-1@2560x1440:143.981; Make One 24 A@1920x1080");
    assert_eq!(read_modes(&told), Some(all));
    assert_eq!(read_modes("auto"), Some(Vec::new()));
    assert_eq!(show_modes(&[]), "auto");
}

#[test]
fn rejects_what_is_no_size_or_rate() {
    for value in [
        "",
        "DP-1",
        "DP-1@",
        "DP-1@1920",
        "DP-1@1920x",
        "DP-1@0x1080",
        "DP-1@1920x99999",
        "DP-1@1920x1080:",
        "DP-1@1920x1080:0",
        "DP-1@1920x1080:NaN",
        "@1920x1080",
        "DP-1@1920x1080;DP-1@1280x720",
    ] {
        assert_eq!(read_modes(value), None, "{value:?}");
    }
}

fn mode(w: i32, h: i32, refresh: u32) -> Mode {
    Mode {
        size: Size { w, h },
        refresh,
        current: false,
        usual: false,
    }
}

/// Monitor `number` in its mode `now` of three: the first is its usual one.
fn show(desktop: &mut Desktop, number: u32, now: usize, x: i32) {
    let mut all = [
        mode(2000, 1000, 60_000),
        mode(1000, 500, 120_000),
        mode(3000, 1500, 30_000),
    ];
    (all[0].usual, all[now].current) = (true, true);
    desktop.offers(number, all.to_vec());
    assert!(desktop.plug(&Plug {
        number,
        connector: format!("DP-{number}"),
        id: MonitorId::new("Make", "One", &number.to_string()),
        window: all[now].size,
        origin: Point { x, y: 0 },
        scale: scale::ONE,
        refresh: all[now].refresh.cast_signed(),
    }));
}

/// Two side by side, each in its usual mode.
fn two() -> Desktop {
    let mut desktop = Desktop::new(Options::default());
    show(&mut desktop, 1, 0, 0);
    show(&mut desktop, 2, 0, 2000);
    desktop
}

fn set(desktop: &mut Desktop, key: &str, value: &str) {
    let change = desktop.read_setting(key, value).expect("it takes that");
    desktop.change(change);
}

fn x(desktop: &Desktop, number: u32) -> i32 {
    desktop.monitor(number).expect("it is there").origin().x
}

#[test]
fn a_wish_is_told_to_the_backend_once() {
    let mut desktop = two();
    assert_eq!(desktop.take_wishes(), None);
    set(&mut desktop, "modes", "DP-1@1000x500:120");
    let told = desktop.take_wishes().expect("it is new");
    assert_eq!((told.len(), told[0].refresh), (1, Some(120_000)));
    assert_eq!(desktop.take_wishes(), None);
    set(&mut desktop, "modes", "DP-1@1000x500:120");
    assert_eq!(desktop.take_wishes(), None, "the same again");
    set(&mut desktop, "modes", "auto");
    assert_eq!(desktop.take_wishes(), Some(Vec::new()));
}

#[test]
fn the_monitor_beside_one_follows_its_edge_to_another_size_and_back() {
    let mut desktop = two();
    show(&mut desktop, 1, 1, 0);
    assert_eq!((x(&desktop, 1), x(&desktop, 2)), (0, 1000), "no gap");
    show(&mut desktop, 1, 2, 0);
    assert_eq!(x(&desktop, 2), 3000, "nor one over the other");
    show(&mut desktop, 1, 0, 0);
    assert_eq!(x(&desktop, 2), 2000);
}

#[test]
fn a_place_the_user_gave_holds_for_the_size_the_monitor_had() {
    let mut desktop = two();
    set(&mut desktop, "screens", "DP-1@0,0*1; DP-2@2000,0*1");
    show(&mut desktop, 1, 1, 0);
    assert_eq!(x(&desktop, 2), 1000);
    // Kept as it stands now, and said again to an xic whose display is still
    // to have the size chosen, as at a start.
    let mut desktop = two();
    set(&mut desktop, "modes", "DP-1@1000x500");
    set(&mut desktop, "screens", "DP-1@0,0*1; DP-2@1000,0*1");
    show(&mut desktop, 1, 1, 0);
    assert_eq!(x(&desktop, 2), 1000);
}

#[test]
fn a_monitor_keeps_its_windows_in_another_mode() {
    let mut desktop = two();
    let before = desktop.layout().dump();
    show(&mut desktop, 2, 1, 2000);
    let hosts = |dump: &str| {
        let all = dump.lines().filter(|l| l.starts_with("workspace"));
        let all = all.map(|l| l.split(' ').take(4).collect::<Vec<_>>().join(" "));
        all.collect::<Vec<_>>()
    };
    assert_eq!(hosts(&desktop.layout().dump()), hosts(&before));
}
