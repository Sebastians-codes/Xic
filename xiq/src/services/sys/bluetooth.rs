//! Bluetooth, of BlueZ.

use dbus::Path;

use super::bus::{message, prop, set, Bus, Objects, Service, Watched, When};
use super::{BtDevice, Topics, MAX_BT};

const NAME: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";

pub const SERVICE: Service = Service {
    name: NAME,
    topic: Topics::BLUETOOTH,
    root: Some("/"),
    watched: &[
        Watched { interface: ADAPTER, soon: &["Powered"], later: &[], comes: Some(When::Soon) },
        // (While something searches, devices nobody paired come and go.)
        Watched { interface: DEVICE, soon: &["Connected", "Paired", "Alias"], later: &[], comes: Some(When::Later) },
        Watched { interface: BATTERY, soon: &["Percentage"], later: &[], comes: Some(When::Soon) },
    ],
    signals: &[],
};

/// The adapter that is used: the first.
fn adapter(objects: &Objects) -> Option<&Path<'static>> {
    objects.iter().find(|(_, has)| has.contains_key(ADAPTER)).map(|(path, _)| path)
}

/// Whether Bluetooth is on (`None` without an adapter) and the paired devices,
/// connected ones first, then by name, at most `max`. Switched off, none is
/// connected and none is listed.
fn read(objects: &Objects, max: usize) -> (Option<bool>, Vec<BtDevice>) {
    let Some(adapter) = adapter(objects) else { return (None, Vec::new()) };
    if prop::<bool>(objects, adapter, ADAPTER, "Powered") != Some(&true) {
        return (Some(false), Vec::new());
    }
    let is = |path: &Path<'static>, key: &str| prop::<bool>(objects, path, DEVICE, key) == Some(&true);
    let text = |path: &Path<'static>, key: &str| prop::<String>(objects, path, DEVICE, key).cloned();
    let ours = objects.keys().filter(|path| is(path, "Paired") && prop(objects, path, DEVICE, "Adapter") == Some(adapter));
    let mut all: Vec<BtDevice> = ours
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
    (Some(true), all)
}

/// What there is; nothing if BlueZ does not run.
pub fn look(bus: &Bus) -> (Option<bool>, Vec<BtDevice>) {
    bus.objects(&SERVICE).map(|objects| read(&objects, MAX_BT)).unwrap_or_default()
}

pub fn power(bus: &mut Bus, on: bool) -> Option<u32> {
    let objects = bus.objects(&SERVICE)?;
    bus.tell(Topics::BLUETOOTH, "switching Bluetooth", set(NAME, adapter(&objects)?, ADAPTER, "Powered", on))
}

/// Connects the device of that address, or disconnects it.
pub fn connect(bus: &mut Bus, mac: &str, on: bool) -> Option<u32> {
    let objects = bus.objects(&SERVICE)?;
    let is = |path: &&Path<'static>| prop::<String>(&objects, path, DEVICE, "Address").is_some_and(|a| a == mac);
    let device = objects.keys().find(is)?;
    let name = prop::<String>(&objects, device, DEVICE, "Alias").map_or(mac, String::as_str);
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
        let (on, listed) = read(&all, 3);
        assert_eq!(on, Some(true));
        let seen: Vec<_> = listed.iter().map(|d| (d.mac.as_str(), d.name.as_str(), d.connected, d.battery)).collect();
        assert_eq!(seen, [("33:33", "WH-1000XM4", true, Some(85)), ("44:44", "Keyboard", false, None), ("11:11", "Mouse", false, None)]);
        assert_eq!(read(&all, 1).1.len(), 1);
    }

    #[test]
    fn switched_off_nothing_is_listed_and_without_an_adapter_there_is_no_bluetooth() {
        let mouse = device("/org/bluez/hci0/dev_1", "11:11", "Mouse", true, false);
        assert_eq!(read(&objects(false, vec![mouse]), 3), (Some(false), Vec::new()));
        assert_eq!(read(&Objects::new(), 3), (None, Vec::new()));
    }
}
