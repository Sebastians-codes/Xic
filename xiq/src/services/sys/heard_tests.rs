//! The worker with services of its own (`fakes`), on a bus of its own.

use dbus::{Message, Path};

use super::bus::{Bus, News};
use super::fakes::{given, own, until, Fakes, Given, BLUEZ, NM, PASSWORD, PROFILES};
use super::*;

const ROOT: &str = "/org/freedesktop/NetworkManager";
const WLAN: &str = "/org/freedesktop/NetworkManager/Devices/3";
const HOME: &str = "/org/freedesktop/NetworkManager/AccessPoint/1";
const CAFE: &str = "/org/freedesktop/NetworkManager/AccessPoint/2";
const HOTEL: &str = "/org/freedesktop/NetworkManager/AccessPoint/3";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";
const HEADSET: &str = "/org/bluez/hci0/dev_33_33";
const POWER: &str = "/org/freedesktop/UPower/PowerProfiles";

/// All that the bus is asked for; what starts programs is left out.
fn shown() -> Topics {
    bus::topics()
}

fn widgets(topics: Topics) -> Wanted {
    Wanted::of(Topics::NONE, topics, false, Topics::NONE)
}

fn machine() -> Vec<Given> {
    let path = |p: &'static str| Path::from(p);
    let point = |at, ssid: &str, signal: u8, rsn: u32| given(at, POINT, vec![("Ssid", Box::new(ssid.as_bytes().to_vec())), ("Strength", Box::new(signal)), ("RsnFlags", Box::new(rsn))]);
    vec![
        given(ROOT, NM, vec![("WirelessEnabled", Box::new(true))]),
        given(WLAN, WIRELESS, vec![("AccessPoints", Box::new(vec![path(HOME), path(CAFE)])), ("ActiveAccessPoint", Box::new(path(HOME)))]),
        point(HOME, "Home", 80, 0x100),
        point(CAFE, "Cafe", 40, 0),
        point(HOTEL, "Hotel", 20, 0x100),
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

fn typed(password: &str) -> Secret {
    let mut secret = Secret::new().unwrap();
    secret.push(password.into());
    secret
}

/// The machine with a network in sight that wants a password.
fn at_the_hotel() -> (Fakes, SysWorker) {
    let (fakes, worker, _) = started();
    fakes.change(WLAN, WIRELESS, "AccessPoints", Box::new(vec![Path::from(HOTEL)]));
    fakes.change(WLAN, WIRELESS, "ActiveAccessPoint", Box::new(Path::from("/")));
    let shown = until("the hotel", || worker.take().filter(|s| s.nets.len() == 1));
    assert_eq!(shown.nets[0].needs, Needs::Password { least: 8 });
    (fakes, worker)
}

fn ended(worker: &SysWorker, attempt: u32) -> Attempt {
    until("the attempt to end", || worker.take()?.joined.filter(|(number, _)| *number == attempt)).1
}

fn asked_with(password: &str) -> String {
    format!("AddAndActivateConnection {WLAN} {HOTEL} wpa-psk {password}")
}

#[test]
fn a_new_network_is_connected_to_with_its_password() {
    let (fakes, worker) = at_the_hotel();
    let attempt = worker.join("Hotel".into(), typed(PASSWORD));
    let after = until("the attempt to end", || worker.take().filter(|s| s.joined.is_some()));
    assert_eq!(after.joined, Some((attempt, Attempt::Connected)));
    assert_eq!(after.nets[0].needs, Needs::Nothing, "it is known now");
    assert_eq!(fakes.calls(), [asked_with(PASSWORD)], "and it is kept");
}

/// Kept, it would be tried again and again, and never asked about.
#[test]
fn a_wrong_password_is_said_to_be_one_and_forgotten() {
    let (fakes, worker) = at_the_hotel();
    for (attempt, password) in [(1, "wrong horse"), (2, "wrong again")] {
        assert_eq!(worker.join("Hotel".into(), typed(password)), attempt);
        assert_eq!(ended(&worker, attempt), Attempt::WrongPassword);
        until("it to be forgotten", || fakes.calls().last().filter(|c| *c == "Delete /org/freedesktop/NetworkManager/Settings/9").cloned());
    }
    let attempt = worker.join("Hotel".into(), typed(PASSWORD));
    assert_eq!(ended(&worker, attempt), Attempt::Connected);
}

/// Connecting, with nothing shown any more, and the worker past all it had
/// to do for it.
fn connecting() -> (Fakes, SysWorker, u32) {
    let (fakes, worker) = at_the_hotel();
    fakes.take_time();
    worker.want(widgets(Topics::NONE));
    let attempt = worker.join("Hotel".into(), typed(PASSWORD));
    until("it to begin", || fakes.calls().last().filter(|c| **c == asked_with(PASSWORD)).cloned());
    worker.act(SysAction::WifiConnect("Far".into()));
    let meanwhile = until("the worker", || worker.take());
    assert_eq!(meanwhile.joined, None);
    (fakes, worker, attempt)
}

/// The panel may be closed long before it is known.
#[test]
fn how_connecting_ended_is_told_though_nothing_is_shown() {
    let (fakes, worker, attempt) = connecting();
    fakes.change("/org/freedesktop/NetworkManager/ActiveConnection/9", "org.freedesktop.NetworkManager.Connection.Active", "State", Box::new(2u32));
    assert_eq!(ended(&worker, attempt), Attempt::Connected);
}

#[test]
fn connecting_has_failed_when_the_bus_goes() {
    let (mut fakes, worker, attempt) = connecting();
    fakes.end();
    assert_eq!(ended(&worker, attempt), Attempt::Failed);
}

#[test]
fn connecting_that_cannot_be_asked_for_has_failed() {
    let (mut fakes, worker) = at_the_hotel();
    let attempt = worker.join("Far".into(), typed(PASSWORD));
    assert_eq!(ended(&worker, attempt), Attempt::Failed, "out of sight");
    fakes.refuse();
    let attempt = worker.join("Hotel".into(), typed(PASSWORD));
    assert_eq!(ended(&worker, attempt), Attempt::Failed, "refused");
    fakes.end();
    let attempt = worker.join("Hotel".into(), typed(PASSWORD));
    assert_eq!(ended(&worker, attempt), Attempt::Failed, "no bus");
}

const PHONE: &str = "/org/bluez/hci0/dev_44_44";
const RADIO: &str = "/org/bluez/hci0/dev_66_66";

fn near(path: &'static str, mac: &str, name: &str) -> Given {
    let adapter = Path::from("/org/bluez/hci0");
    given(
        path,
        "org.bluez.Device1",
        vec![
            ("Address", own(mac)),
            ("Alias", own(name)),
            ("Name", own(name)),
            ("Adapter", Box::new(adapter)),
            ("RSSI", Box::new(-50i16)),
            ("Paired", Box::new(false)),
            ("Connected", Box::new(false)),
        ],
    )
}

/// The machine, whose adapter by itself keeps no pairing, searching for
/// devices, with a phone found.
fn searching() -> (Fakes, SysWorker) {
    let (fakes, worker, first) = started();
    assert!(!first.searching && first.found.is_empty());
    fakes.change("/org/bluez/hci0", "org.bluez.Adapter1", "Pairable", Box::new(false));
    worker.search(true);
    until("the search", || worker.take().filter(|s| s.searching));
    fakes.add(near(PHONE, "44:44", "Phone"));
    let found = until("the phone", || worker.take().filter(|s| !s.found.is_empty())).found;
    assert_eq!(found, [Found { mac: "44:44".into(), name: "Phone".into() }]);
    // By the clock, it would take 15 seconds.
    fakes.add(near(RADIO, "66:66", "Radio"));
    until("the radio", || worker.take().filter(|s| s.found.len() == 2));
    (fakes, worker)
}

fn next_question(worker: &SysWorker, attempt: u32) -> (u32, Code) {
    let asked = until("a question", || worker.take()?.asked);
    assert_eq!(asked.attempt, attempt);
    (asked.turn, asked.code)
}

fn pairing_ends(worker: &SysWorker, attempt: u32) -> Paired {
    until("the pairing to end", || worker.take()?.paired.filter(|(number, _)| *number == attempt)).1
}

/// What is asked of BlueZ to pair the phone, and what after it.
fn pairs_it(after: &[&str]) -> Vec<String> {
    let before = ["StartDiscovery", "RegisterAgent KeyboardDisplay", "Pairable = true", "Pair /org/bluez/hci0/dev_44_44"];
    before.iter().chain(after).map(|c| c.to_string()).collect()
}

#[test]
fn devices_are_searched_for_until_told_to_stop() {
    let (fakes, worker) = searching();
    worker.search(true);
    worker.search(false);
    let after = until("the end of it", || worker.take().filter(|s| !s.searching));
    assert_eq!((after.found, fakes.calls()), (Vec::new(), vec!["StartDiscovery".to_string(), "StopDiscovery".to_string()]));
}

#[test]
fn a_device_is_paired_once_the_user_says_its_code_is_the_same() {
    let (fakes, worker) = searching();
    let attempt = worker.pair("44:44".into());
    fakes.ask("RequestConfirmation", PHONE, &[Box::new(4_213u32)]);
    let (turn, code) = next_question(&worker, attempt);
    assert_eq!(code, Code::Compare("004213".into()));
    worker.answer(turn + 1, Answer::No); // (to another question)
    worker.answer(turn, Answer::Same);
    assert_eq!(fakes.answer(), "yes");
    fakes.end_pairing(PHONE, None);
    assert_eq!(pairing_ends(&worker, attempt), Paired::Yes);
    let calls = pairs_it(&["Trusted = true", &format!("Connect {PHONE}"), "UnregisterAgent", "Pairable = false"]);
    until("all to be put back", || (fakes.calls() == calls).then_some(()));
    let after = until("it to be connected", || worker.take().filter(|s| s.bt[0].connected));
    assert_eq!((after.bt[0].name.as_str(), after.asked), ("Phone", None));
    assert_eq!(after.found, [Found { mac: "66:66".into(), name: "Radio".into() }], "it is no new one any more");
}

#[test]
fn a_code_to_type_on_the_device_is_shown_as_far_as_it_is_typed() {
    let (fakes, worker) = searching();
    let attempt = worker.pair("44:44".into());
    for typed in [0u16, 1, 6] {
        fakes.ask("DisplayPasskey", PHONE, &[Box::new(4_213u32), Box::new(typed)]);
        assert_eq!(next_question(&worker, attempt).1, Code::Type { code: "004213".into(), typed: typed.into() });
    }
    fakes.ask("Cancel", PHONE, &[]);
    until("no question", || worker.take().filter(|s| s.asked.is_none()));
}

#[test]
fn a_code_the_device_shows_is_given_to_it() {
    let (fakes, worker) = searching();
    let attempt = worker.pair("44:44".into());
    for (member, code) in [("RequestPasskey", "004213"), ("RequestPinCode", "0000")] {
        fakes.ask(member, PHONE, &[]);
        let (turn, asked) = next_question(&worker, attempt);
        assert!(asked.takes(code));
        worker.answer(turn, Answer::Entered(code.into()));
    }
    assert_eq!((fakes.answer(), fakes.answer()), ("4213".to_string(), "0000".to_string()));
}

#[test]
fn a_device_that_refuses_or_is_away_is_told_and_nothing_is_left_behind() {
    let (fakes, worker) = searching();
    for (error, end) in [("AuthenticationFailed", Paired::Refused), ("ConnectionAttemptFailed", Paired::NoAnswer)] {
        let attempt = worker.pair("44:44".into());
        fakes.end_pairing(PHONE, Some(error));
        assert_eq!(pairing_ends(&worker, attempt), end);
        until("all to be put back", || fakes.calls().ends_with(&["UnregisterAgent".into(), "Pairable = false".into()]).then_some(()));
    }
    assert!(!fakes.calls().iter().any(|c| c.starts_with("Trusted") || c.starts_with("Connect")));
}

#[test]
fn pairing_that_is_given_up_ends_at_once() {
    let (fakes, worker) = searching();
    let attempt = worker.pair("44:44".into());
    fakes.ask("RequestConfirmation", PHONE, &[Box::new(4_213u32)]);
    next_question(&worker, attempt);
    worker.stop_pairing();
    assert_eq!((pairing_ends(&worker, attempt), fakes.answer()), (Paired::Failed, "refused".to_string()));
    let calls = pairs_it(&[&format!("CancelPairing {PHONE}"), "UnregisterAgent", "Pairable = false"]);
    until("all to be put back", || (fakes.calls() == calls).then_some(()));
    worker.stop_pairing();
    worker.search(false);
    until("the end of the search", || worker.take().filter(|s| !s.searching));
    assert_eq!(fakes.calls().last().unwrap(), "StopDiscovery", "nothing was left to give up");
}

/// While the adapter takes pairings, anyone near may ask for one.
#[test]
fn rejects_another_device_that_wants_to_pair_meanwhile() {
    let (fakes, worker) = searching();
    worker.pair("44:44".into());
    fakes.ask("RequestConfirmation", RADIO, &[Box::new(1u32)]);
    fakes.ask("RequestAuthorization", RADIO, &[]);
    assert_eq!((fakes.answer(), fakes.answer()), ("refused".to_string(), "refused".to_string()));
}

/// Without an answer, BlueZ would wait for one for a minute.
#[test]
fn a_question_that_comes_too_late_is_refused() {
    let (fakes, worker) = searching();
    let attempt = worker.pair("44:44".into());
    let agent = fakes.agent();
    worker.stop_pairing();
    assert_eq!(pairing_ends(&worker, attempt), Paired::Failed);
    fakes.ask_of(agent, "RequestConfirmation", PHONE, &[Box::new(4_213u32)]);
    assert_eq!(fakes.answer(), "refused");
}

#[test]
fn nothing_is_paired_without_its_code_being_asked_about() {
    let (fakes, worker) = searching();
    fakes.refuse_to("RegisterAgent");
    let attempt = worker.pair("44:44".into());
    assert_eq!(pairing_ends(&worker, attempt), Paired::Failed);
    assert_eq!(fakes.calls(), ["StartDiscovery", "RegisterAgent"]);
}

#[test]
fn pairing_that_cannot_be_asked_for_has_failed() {
    let (mut fakes, worker) = searching();
    let fails = |mac: &str| pairing_ends(&worker, worker.pair(mac.into()));
    assert_eq!(fails("99:99"), Paired::Failed, "out of reach");
    fakes.refuse();
    assert_eq!(fails("44:44"), Paired::Failed, "refused");
    fakes.end();
    assert_eq!(fails("44:44"), Paired::Failed, "no bus");
}

#[test]
fn pairing_has_failed_when_the_bus_goes() {
    let (mut fakes, worker) = searching();
    let attempt = worker.pair("44:44".into());
    fakes.ask("RequestPasskey", PHONE, &[]);
    next_question(&worker, attempt);
    fakes.end();
    let after = until("the pairing to end", || worker.take().filter(|s| s.paired.is_some()));
    assert_eq!((after.paired, after.asked), (Some((attempt, Paired::Failed)), None));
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
    let mut worker = Worker { asked, bell, wanted, address: Some(fakes.address.clone()), bus: Some(bus), agenda: Agenda::default(), snap: Snapshot::default(), fedup: None, joining: None, pairing: None, turns: 0 };
    let now = Instant::now();
    worker.agenda.ask(Topics::NET);
    worker.agenda.take(worker.wanted(), worker.heard(), now);
    assert!(worker.listen());
    assert_eq!(worker.heard(), Topics::NONE);
    assert!(worker.agenda.due(worker.wanted(), worker.heard(), now).is_some());
}
