//! The worker with services of its own (`fakes`), on a bus of its own.

use dbus::{Message, Path};

use super::bus::{Bus, News};
use super::fakes::{given, own, until, Fakes, Given, BLUEZ, NM, PROFILES};
use super::*;

const ROOT: &str = "/org/freedesktop/NetworkManager";
const WLAN: &str = "/org/freedesktop/NetworkManager/Devices/3";
const HOME: &str = "/org/freedesktop/NetworkManager/AccessPoint/1";
const CAFE: &str = "/org/freedesktop/NetworkManager/AccessPoint/2";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";
const HEADSET: &str = "/org/bluez/hci0/dev_33_33";
const POWER: &str = "/org/freedesktop/UPower/PowerProfiles";

/// All that the bus is asked for; what starts programs is left out.
fn shown() -> Topics {
    bus::topics()
}

fn widgets(topics: Topics) -> Wanted {
    Wanted::of(false, topics, false, Topics::NONE)
}

fn machine() -> Vec<Given> {
    let path = |p: &'static str| Path::from(p);
    let point = |at, ssid: &str, signal: u8, rsn: u32| given(at, POINT, vec![("Ssid", Box::new(ssid.as_bytes().to_vec())), ("Strength", Box::new(signal)), ("RsnFlags", Box::new(rsn))]);
    vec![
        given(ROOT, NM, vec![("WirelessEnabled", Box::new(true))]),
        given(WLAN, WIRELESS, vec![("AccessPoints", Box::new(vec![path(HOME), path(CAFE)])), ("ActiveAccessPoint", Box::new(path(HOME)))]),
        point(HOME, "Home", 80, 0x100),
        point(CAFE, "Cafe", 40, 0),
        given("/org/bluez/hci0", "org.bluez.Adapter1", vec![("Powered", Box::new(true))]),
        given(
            HEADSET,
            "org.bluez.Device1",
            vec![
                ("Address", own("33:33")),
                ("Alias", own("Headset")),
                ("Adapter", Box::new(path("/org/bluez/hci0"))),
                ("Paired", Box::new(true)),
                ("Connected", Box::new(false)),
            ],
        ),
        given(POWER, PROFILES, vec![("ActiveProfile", own("balanced"))]),
    ]
}

/// The machine, a worker that shows all of it, and its first snapshot.
fn started() -> (Fakes, SysWorker, Snapshot) {
    let fakes = Fakes::start(machine());
    fakes.save("/org/freedesktop/NetworkManager/Settings/1", "Home", "802-11-wireless", "Home");
    fakes.save("/org/freedesktop/NetworkManager/Settings/2", "Office", "wireguard", "");
    let worker = SysWorker::on(Some(fakes.address.clone())).unwrap();
    worker.want(widgets(shown()));
    let first = until("the first snapshot", || worker.take());
    (fakes, worker, first)
}

#[test]
fn the_first_snapshot_is_what_the_services_have() {
    let (_fakes, _worker, first) = started();
    let nets: Vec<_> = first.nets.iter().map(|n| (n.ssid.as_str(), n.signal, n.connected)).collect();
    assert!(first.wifi_on);
    assert_eq!(nets, [("Home", 80, true), ("Cafe", 40, false)]);
    assert_eq!(first.vpns, [Vpn { name: "Office".into(), active: false }]);
    assert_eq!(first.bt_on, Some(true));
    assert_eq!(first.bt, [BtDevice { mac: "33:33".into(), name: "Headset".into(), connected: false, battery: None }]);
    assert_eq!(first.profile, "balanced");
}

/// By the clock, each would take 15 seconds.
#[test]
fn what_changes_by_itself_is_shown_at_once() {
    let (fakes, worker, _) = started();
    fakes.change(HEADSET, "org.bluez.Device1", "Connected", Box::new(true));
    until("the headset", || worker.take().filter(|s| s.bt[0].connected));
    fakes.change(WLAN, WIRELESS, "ActiveAccessPoint", Box::new(Path::from(CAFE)));
    until("the other network", || worker.take().filter(|s| s.nets[0].ssid == "Cafe" && s.nets[0].connected));
    fakes.change(POWER, PROFILES, "ActiveProfile", own("performance"));
    until("the profile", || worker.take().filter(|s| s.profile == "performance"));
    fakes.change(ROOT, NM, "WirelessEnabled", Box::new(false));
    until("Wi-Fi to be off", || worker.take().filter(|s| !s.wifi_on));
}

/// As after Wi-Fi was switched on; that some come and go later can wait.
#[test]
fn the_first_networks_in_sight_are_shown_at_once() {
    let (fakes, worker, _) = started();
    fakes.change(WLAN, WIRELESS, "ActiveAccessPoint", Box::new(Path::from("/")));
    fakes.change(WLAN, WIRELESS, "AccessPoints", Box::new(Vec::<Path<'static>>::new()));
    until("no network", || worker.take().filter(|s| s.nets.is_empty()));
    fakes.change(WLAN, WIRELESS, "AccessPoints", Box::new(vec![Path::from(CAFE)]));
    until("the network", || worker.take().filter(|s| s.nets.len() == 1));
}

#[test]
fn what_is_asked_for_is_done_and_shown() {
    let (fakes, worker, _) = started();
    let ask = |action, done: &str, shown: &dyn Fn(&Snapshot) -> bool| {
        worker.act(action);
        until(done, || worker.take().filter(shown));
        assert_eq!(fakes.calls().last().map(String::as_str), Some(done));
    };
    ask(SysAction::Bt("33:33".into(), true), &format!("Connect {HEADSET}"), &|s| s.bt[0].connected);
    ask(SysAction::Bt("33:33".into(), false), &format!("Disconnect {HEADSET}"), &|s| !s.bt[0].connected);
    ask(SysAction::BtPower(false), "Powered = false", &|s| s.bt_on == Some(false));
    ask(SysAction::WifiPower(false), "WirelessEnabled = false", &|s| !s.wifi_on);
    ask(SysAction::Profile("power-saver".into()), "ActiveProfile = power-saver", &|s| s.profile == "power-saver");
    let vpn = |up| SysAction::Vpn("Office".into(), up);
    ask(vpn(true), "ActivateConnection /org/freedesktop/NetworkManager/Settings/2 / /", &|s| s.vpns[0].active);
    ask(vpn(false), "DeactivateConnection /org/freedesktop/NetworkManager/ActiveConnection/9", &|s| !s.vpns[0].active);
    let known = format!("ActivateConnection /org/freedesktop/NetworkManager/Settings/1 {WLAN} /");
    ask(SysAction::WifiConnect("Home".into()), &known, &|_| true);
    ask(SysAction::WifiConnect("Cafe".into()), &format!("AddAndActivateConnection {WLAN} {CAFE}"), &|_| true);
}

/// The panel shows at once what was hoped for, and is to show what is.
#[test]
fn what_was_refused_is_looked_at_again() {
    let (fakes, worker, _) = started();
    fakes.refuse();
    worker.act(SysAction::BtPower(false));
    let after = until("a snapshot", || worker.take());
    assert_eq!((fakes.calls(), after.bt_on), (vec!["Set".to_string()], Some(true)));
}

/// Nobody is told then, and nobody answers.
#[test]
fn what_cannot_be_asked_for_is_looked_at_again_too() {
    let (fakes, worker, _) = started();
    let there_is_none = [SysAction::Vpn("Gone".into(), true), SysAction::Bt("99:99".into(), true), SysAction::WifiConnect("Far".into())];
    for action in there_is_none.into_iter().chain([SysAction::Vpn("Office".into(), false)]) {
        let what = format!("{action:?}");
        worker.act(action);
        until(&what, || worker.take());
    }
    assert_eq!(fakes.calls(), Vec::<String>::new());
}

#[test]
fn a_service_that_goes_takes_what_it_had_along() {
    let (fakes, worker, _) = started();
    fakes.say(Message::new_signal("/", "org.test", "gone").unwrap().append1(BLUEZ));
    let after = until("Bluetooth to be gone", || worker.take().filter(|s| s.bt_on.is_none()));
    assert!(after.bt.is_empty() && after.wifi_on);
}

fn news(bus: &mut Bus) -> News {
    // Whatever was said before the answer to this has come with it.
    bus.objects(&network::SERVICE).unwrap();
    bus.news().unwrap()
}

#[test]
fn only_what_is_shown_and_matters_is_heard_of() {
    let fakes = Fakes::start(machine());
    let mut bus = Bus::open(Some(&fakes.address)).unwrap();
    // Said and served one after the other: `looks` tells that it was said.
    let mut after = |topics, path, interface, key: &str, value| {
        bus.hear(topics);
        assert_eq!(bus.heard(), topics);
        fakes.change(path, interface, key, value);
        let before = fakes.looks();
        until("it to be served", || {
            let news = news(&mut bus);
            (news != News::default() || fakes.looks() > before + 5).then_some(news)
        })
    };
    let (soon, later) = (News { soon: Topics::NET, ..News::default() }, News { later: Topics::NET, ..News::default() });
    assert_eq!(after(Topics::NET, ROOT, NM, "WirelessEnabled", Box::new(false)), soon);
    assert_eq!(after(Topics::NET, HOME, POINT, "Strength", Box::new(70u8)), later);
    assert_eq!(after(Topics::NET, HOME, POINT, "LastSeen", Box::new(7i32)), News::default(), "nothing shows it");
    assert_eq!(after(Topics::NET, POWER, PROFILES, "ActiveProfile", own("x")), News::default(), "another topic");
    assert_eq!(after(Topics::NONE, ROOT, NM, "WirelessEnabled", Box::new(true)), News::default(), "nothing is shown");
}

/// It is then looked at by the clock, which finds the bus again.
#[test]
fn without_the_bus_nothing_is_heard_of() {
    let mut fakes = Fakes::start(machine());
    let mut bus = Bus::open(Some(&fakes.address)).unwrap();
    bus.hear(Topics::NET);
    fakes.end();
    until("the end", || bus.news().is_none().then_some(()));
    let (_tx, asked) = channel();
    let wanted = Arc::new(Mutex::new(widgets(Topics::NET)));
    let bell = pipe().unwrap().0;
    let mut worker = Worker { asked, bell, wanted, address: Some(fakes.address.clone()), bus: Some(bus), agenda: Agenda::default(), snap: Snapshot::default(), fedup: None };
    let now = Instant::now();
    worker.agenda.ask(Topics::NET);
    worker.agenda.take(worker.wanted(), worker.heard(), now);
    assert!(worker.listen());
    assert_eq!(worker.heard(), Topics::NONE);
    assert!(worker.agenda.due(worker.wanted(), worker.heard(), now).is_some());
}
