//! Bluetooth, of BlueZ.

use dbus::Path;

use super::bus::{message, prop, set, Bus, Objects, Service, Watched, When};
use super::pairing::{self, Pairing};
use super::{BtDevice, Found, Topics, MAX_BT};

pub const NAME: &str = "org.bluez";
pub const ADAPTER: &str = "org.bluez.Adapter1";
pub const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";

pub const SERVICE: Service = Service {
    name: NAME,
    topic: Topics::BLUETOOTH,
    root: Some("/"),
    watched: &[
        Watched { interface: ADAPTER, soon: &["Powered", "Discovering"], later: &[], comes: Some(When::Soon) },
        // (While something searches, devices nobody paired come and go.)
        Watched { interface: DEVICE, soon: &["Connected", "Paired", "Alias"], later: &["RSSI"], comes: Some(When::Later) },
        Watched { interface: BATTERY, soon: &["Percentage"], later: &[], comes: Some(When::Soon) },
    ],
    signals: &[],
};

/// Found devices that are listed.
const MAX_FOUND: usize = 24;

/// The adapter that is used: the first.
fn adapter(objects: &Objects) -> Option<&Path<'static>> {
    objects.iter().find(|(_, has)| has.contains_key(ADAPTER)).map(|(path, _)| path)
}

#[derive(Debug, Default, PartialEq)]
pub struct Bluetooth {
    /// `None` without an adapter.
    pub on: Option<bool>,
    /// The paired devices, connected ones first, then by name.
    pub paired: Vec<BtDevice>,
    pub searching: bool,
    /// Those that are found, the nearest first.
    pub found: Vec<Found>,
}

/// What there is, with at most `max` paired devices. Switched off, none is
/// connected and none is listed. What is `found` matters only to who searches.
fn read(objects: &Objects, max: usize, search: bool) -> Bluetooth {
    let Some(adapter) = adapter(objects) else { return Bluetooth::default() };
    if prop::<bool>(objects, adapter, ADAPTER, "Powered") != Some(&true) {
        return Bluetooth { on: Some(false), ..Default::default() };
    }
    let is = |path: &Path<'static>, key: &str| prop::<bool>(objects, path, DEVICE, key) == Some(&true);
    let text = |path: &Path<'static>, key: &str| prop::<String>(objects, path, DEVICE, key).cloned();
    let ours = || objects.keys().filter(|path| prop(objects, path, DEVICE, "Adapter") == Some(adapter));
    let mut all: Vec<BtDevice> = ours()
        .filter(|path| is(path, "Paired"))
        .filter_map(|path| {
            Some(BtDevice {
                mac: text(path, "Address")?,
                name: text(path, "Alias").unwrap_or_default(),
                connected: is(path, "Connected"),
                battery: prop::<u8>(objects, path, BATTERY, "Percentage").copied(),
            })
        })
        .collect();
    all.sort_by(|a, b| b.connected.cmp(&a.connected).then_with(|| a.name.cmp(&b.name)));
    all.truncate(max);
    let searching = search && prop::<bool>(objects, adapter, ADAPTER, "Discovering") == Some(&true);
    // (One with a signal is in reach now, and one without a name is nothing
    // that anybody could choose: beacons, and phones that pass by.)
    let mut found: Vec<(i16, Found)> = ours()
        .filter(|path| search && !is(path, "Paired"))
        .filter_map(|path| Some((*prop::<i16>(objects, path, DEVICE, "RSSI")?, Found { mac: text(path, "Address")?, name: text(path, "Name")? })))
        .filter(|(_, found)| !found.name.trim().is_empty())
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.mac.cmp(&b.1.mac)));
    let found = found.into_iter().map(|(_, found)| found).take(MAX_FOUND).collect();
    Bluetooth { on: Some(true), paired: all, searching, found }
}

/// What there is; nothing if BlueZ does not run.
pub fn look(bus: &Bus) -> Bluetooth {
    bus.objects(&SERVICE).map(|objects| read(&objects, MAX_BT, bus.searches())).unwrap_or_default()
}

/// Has the adapter look for devices, or stop. BlueZ ends it by itself with
/// our connection to the bus.
pub fn search(bus: &mut Bus, on: bool) -> Option<u32> {
    let objects = bus.objects(&SERVICE)?;
    let member = if on { "StartDiscovery" } else { "StopDiscovery" };
    bus.tell(Topics::BLUETOOTH, "searching for devices", message(NAME, adapter(&objects)?, ADAPTER, member))
}

/// Pairs the device of that address; what BlueZ asks and how it went is heard
/// of later ([`super::bus::News::pairing`]).
pub fn pair(bus: &mut Bus, mac: &str) -> Option<u32> {
    let objects = bus.objects(&SERVICE)?;
    let device = device(&objects, mac)?;
    let adapter = prop::<Path<'static>>(&objects, device, DEVICE, "Adapter")?;
    // With nobody to ask, BlueZ would pair without any code.
    bus.ask::<()>(pairing::register()).ok()?;
    // Else the pairing is lost as soon as the device disconnects.
    let lent = prop::<bool>(&objects, adapter, ADAPTER, "Pairable") == Some(&false);
    if lent && bus.ask::<()>(set(NAME, adapter, ADAPTER, "Pairable", true)).is_err() {
        eprintln!("xiq: the adapter does not keep what it pairs");
    }
    let asked = bus.tell(Topics::BLUETOOTH, format!("pairing {}", name(&objects, device, mac)), message(NAME, device, DEVICE, "Pair"))?;
    bus.follow_pairing(Pairing::new(adapter.clone(), device.clone(), asked, lent));
    Some(asked)
}

fn device<'a>(objects: &'a Objects, mac: &str) -> Option<&'a Path<'static>> {
    objects.keys().find(|path| prop::<String>(objects, path, DEVICE, "Address").is_some_and(|a| a == mac))
}

fn name<'a>(objects: &'a Objects, device: &Path<'static>, mac: &'a str) -> &'a str {
    prop::<String>(objects, device, DEVICE, "Alias").map_or(mac, String::as_str)
}

pub fn power(bus: &mut Bus, on: bool) -> Option<u32> {
    let objects = bus.objects(&SERVICE)?;
    bus.tell(Topics::BLUETOOTH, "switching Bluetooth", set(NAME, adapter(&objects)?, ADAPTER, "Powered", on))
}

/// Connects the device of that address, or disconnects it.
pub fn connect(bus: &mut Bus, mac: &str, on: bool) -> Option<u32> {
    let objects = bus.objects(&SERVICE)?;
    let device = device(&objects, mac)?;
    let name = name(&objects, device, mac);
    let (what, member) = if on { ("connecting", "Connect") } else { ("disconnecting", "Disconnect") };
    bus.tell(Topics::BLUETOOTH, format!("{what} {name}"), message(NAME, device, DEVICE, member))
}

#[cfg(test)]
mod tests {
    use super::super::fakes::{given, own, Given};
    use super::*;

    fn device(path: &'static str, mac: &str, name: &str, paired: bool, connected: bool) -> Given {
        let adapter = Path::from("/org/bluez/hci0");
        given(
            path,
            DEVICE,
            vec![("Address", own(mac)), ("Alias", own(name)), ("Adapter", Box::new(adapter)), ("Paired", Box::new(paired)), ("Connected", Box::new(connected))],
        )
    }

    fn objects(on: bool, devices: Vec<Given>) -> Objects {
        let mut all = Objects::new();
        let adapter = given("/org/bluez/hci0", ADAPTER, vec![("Powered", Box::new(on))]);
        std::iter::once(adapter).chain(devices).for_each(|g| g.put(&mut all));
        all
    }

    #[test]
    fn paired_devices_are_listed_connected_ones_first() {
        let all = objects(
            true,
            vec![
                device("/org/bluez/hci0/dev_1", "11:11", "Mouse", true, false),
                device("/org/bluez/hci0/dev_2", "22:22", "Stranger", false, true),
                device("/org/bluez/hci0/dev_3", "33:33", "WH-1000XM4", true, true),
                device("/org/bluez/hci0/dev_4", "44:44", "Keyboard", true, false),
                given("/org/bluez/hci0/dev_3", BATTERY, vec![("Percentage", Box::new(85u8))]),
            ],
        );
        let all = &all;
        let there = read(all, 3, false);
        assert_eq!(there.on, Some(true));
        let seen: Vec<_> = there.paired.iter().map(|d| (d.mac.as_str(), d.name.as_str(), d.connected, d.battery)).collect();
        assert_eq!(seen, [("33:33", "WH-1000XM4", true, Some(85)), ("44:44", "Keyboard", false, None), ("11:11", "Mouse", false, None)]);
        assert_eq!(read(all, 1, false).paired.len(), 1);
    }

    #[test]
    fn found_devices_are_those_in_reach_that_say_what_they_are() {
        let found = |path, mac: &str, name: Option<&str>, signal: Option<i16>, paired| {
            let mut one = device(path, mac, "11-22-33", paired, false);
            one.more(name.map(|n| ("Name", own(n))).into_iter().chain(signal.map(|s| ("RSSI", Box::new(s) as _))));
            one
        };
        let all = objects(
            true,
            vec![
                found("/org/bluez/hci0/dev_1", "11:11", Some("Radio"), Some(-80), false),
                found("/org/bluez/hci0/dev_2", "22:22", Some("Phone"), Some(-40), false),
                found("/org/bluez/hci0/dev_3", "33:33", None, Some(-30), false),
                found("/org/bluez/hci0/dev_4", "44:44", Some("Went away"), None, false),
                found("/org/bluez/hci0/dev_5", "55:55", Some("Mouse"), Some(-20), true),
                found("/org/bluez/hci0/dev_6", "66:66", Some("  "), Some(-20), false),
            ],
        );
        let names = |search| read(&all, 3, search).found.into_iter().map(|f| f.name).collect::<Vec<_>>();
        assert_eq!(names(true), ["Phone", "Radio"]);
        assert!(names(false).is_empty(), "another program searches");
    }

    #[test]
    fn switched_off_nothing_is_listed_and_without_an_adapter_there_is_no_bluetooth() {
        let mouse = device("/org/bluez/hci0/dev_1", "11:11", "Mouse", true, false);
        assert_eq!(read(&objects(false, vec![mouse]), 3, true), Bluetooth { on: Some(false), ..Default::default() });
        assert_eq!(read(&Objects::new(), 3, true), Bluetooth::default());
    }
}
