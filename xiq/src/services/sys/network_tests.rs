use super::super::fakes::{given, own, Given};
use super::*;

const WLAN: &str = "/org/freedesktop/NetworkManager/Devices/3";

fn path(p: &'static str) -> Path<'static> {
    Path::from(p)
}

fn point(at: &'static str, ssid: &[u8], signal: u8, wpa: u32, rsn: u32, flags: u32) -> Given {
    given(
        at,
        POINT,
        vec![("Ssid", Box::new(ssid.to_vec())), ("Strength", Box::new(signal)), ("WpaFlags", Box::new(wpa)), ("RsnFlags", Box::new(rsn)), ("Flags", Box::new(flags))],
    )
}

/// One device that sees `points` and uses the first if `connected`.
fn seen(points: Vec<Given>, connected: bool) -> Objects {
    let all: Vec<Path<'static>> = points.iter().map(|p| p.path.clone()).collect();
    let used = if connected { all[0].clone() } else { path(NOTHING) };
    let device = given(WLAN, WIRELESS, vec![("AccessPoints", Box::new(all)), ("ActiveAccessPoint", Box::new(used))]);
    let mut objects = Objects::new();
    std::iter::once(device).chain(points).for_each(|g| g.put(&mut objects));
    objects
}

fn known(at: &'static str, name: &str, vpn: bool, ssid: &[u8], used: u64) -> Saved {
    Saved { path: path(at), name: name.into(), vpn, ssid: ssid.to_vec(), used }
}

#[test]
fn a_network_is_one_row_however_many_access_points_it_has_and_hidden_ones_are_none() {
    let objects = seen(
        vec![
            point("/p/1", b"Home", 80, 0, 0x100, 1),
            point("/p/2", b"Home_IoT", 90, 0, 0x100, 1),
            point("/p/3", b"Home", 100, 0, 0x100, 1),
            point("/p/4", b"", 70, 0, 0, 0),
            point("/p/5", &[0, 0, 0], 70, 0, 0, 0),
            point("/p/6", b"Cafe:Guest", 40, 0, 0, 0),
        ],
        true,
    );
    let list = |max| nets(&objects, &[], max).into_iter().map(|n| (n.ssid, n.signal, n.connected)).collect::<Vec<_>>();
    assert_eq!(list(4), [("Home".to_string(), 100, true), ("Home_IoT".into(), 90, false), ("Cafe:Guest".into(), 40, false)]);
    assert_eq!(list(1).len(), 1);
}

#[test]
fn a_known_network_is_connected_to_as_it_was_last() {
    let objects = seen(vec![point("/p/1", b"Home", 80, 0, 0x100, 1)], false);
    let saved = [known("/s/1", "Home", false, b"Home", 5), known("/s/2", "Home 2", false, b"Home", 9), known("/s/3", "Other", false, b"Other", 99)];
    assert_eq!(way(&objects, &saved, "Home"), Some(Way::Again(path("/s/2"), path(WLAN))));
    assert_eq!(way(&objects, &saved, "Other"), None, "out of sight");
}

#[test]
fn accepts_an_unknown_network_that_needs_no_password() {
    for (what, rsn) in [("open", 0), ("OWE", 0x800)] {
        let objects = seen(vec![point("/p/1", b"Cafe", 40, 0, rsn, 0), point("/p/2", b"Cafe", 60, 0, rsn, 0)], false);
        assert_eq!(way(&objects, &[], "Cafe"), Some(Way::Open(path(WLAN), path("/p/2"))), "{what}, the stronger one");
    }
}

#[test]
fn rejects_an_unknown_network_that_wants_a_password() {
    // NetworkManager would keep a connection that can never work.
    let password = |least| Needs::Password { least };
    let all = [
        ("WPA", 0x100, 0, 1, password(8)),
        ("WPA2", 0, 0x100, 1, password(8)),
        ("WPA2 and WPA3", 0, 0x500, 1, password(8)),
        ("WPA3", 0, 0x400, 1, password(1)),
        ("a password or a name", 0, 0x300, 1, password(8)),
        ("enterprise", 0, 0x200, 1, Needs::More),
        ("192 bit enterprise", 0, 0x2000, 1, Needs::More),
        ("WEP", 0, 0, 1, Needs::More),
    ];
    for (what, wpa, rsn, flags, wants) in all {
        let objects = seen(vec![point("/p/1", b"Theirs", 40, wpa, rsn, flags)], false);
        assert_eq!(way(&objects, &[], "Theirs"), Some(Way::Locked), "{what}");
        assert_eq!(nets(&objects, &[], 1)[0].needs, wants, "{what}");
    }
}

#[test]
fn a_network_needs_nothing_once_it_is_known_and_else_what_its_strongest_access_point_wants() {
    let objects = seen(vec![point("/p/1", b"Home", 40, 0, 0x100, 1), point("/p/2", b"Home", 60, 0, 0x400, 1), point("/p/3", b"Home", 50, 0, 0, 0)], false);
    assert_eq!(nets(&objects, &[], 1)[0].needs, Needs::Password { least: 1 });
    assert_eq!(nets(&objects, &[known("/s/1", "Home", false, b"Home", 5)], 1)[0].needs, Needs::Nothing);
}

#[test]
fn vpns_are_told_from_other_connections_and_active_ones_come_first() {
    let up = |at: &'static str, of: &'static str, state: u32| given(at, ACTIVE, vec![("Connection", Box::new(path(of))), ("State", Box::new(state))]);
    let mut objects = Objects::new();
    // Up, going down, and coming up.
    [up("/a/1", "/s/1", 2), up("/a/2", "/s/2", 3), up("/a/3", "/s/3", 1)].into_iter().for_each(|g| g.put(&mut objects));
    let saved = [known("/s/0", "Wired", false, b"", 0), known("/s/2", "A", true, b"", 0), known("/s/3", "Z", true, b"", 0), known("/s/1", "Office", true, b"", 0)];
    let list: Vec<_> = vpns(&objects, &saved).into_iter().map(|v| (v.name, v.active)).collect();
    assert_eq!(list, [("Office".to_string(), true), ("Z".into(), true), ("A".into(), false)]);
}

#[test]
fn a_saved_connection_is_read_from_its_settings() {
    let part = |all: Vec<(&str, super::super::fakes::Value)>| all.into_iter().map(|(k, v)| (k.to_string(), dbus::arg::Variant(v))).collect::<PropMap>();
    let mut settings = Settings::new();
    assert_eq!(read(&path("/s/1"), &settings), None, "nothing to go by");
    settings.insert("connection".into(), part(vec![("id", own("Home")), ("type", own("802-11-wireless")), ("timestamp", Box::new(7u64))]));
    settings.insert("802-11-wireless".into(), part(vec![("ssid", Box::new(b"Home".to_vec()))]));
    assert_eq!(read(&path("/s/1"), &settings), Some(known("/s/1", "Home", false, b"Home", 7)));
    settings.insert("connection".into(), part(vec![("id", own("wg")), ("type", own("wireguard"))]));
    assert!(read(&path("/s/1"), &settings).is_some_and(|s| s.vpn));
}
