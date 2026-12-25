//! Wi-Fi networks and VPNs, of NetworkManager.

use dbus::arg::PropMap;
use dbus::Path;

use super::bus::{message, prop, set, Bus, Objects, Service, Watched, When};
use super::{Net, Topics, Vpn, MAX_NETS};

const NAME: &str = "org.freedesktop.NetworkManager";
const PATH: &str = "/org/freedesktop/NetworkManager";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";
const SAVED: &str = "org.freedesktop.NetworkManager.Settings.Connection";

pub const SERVICE: Service = Service {
    name: NAME,
    topic: Topics::NET,
    root: Some("/org/freedesktop"),
    watched: &[
        Watched { interface: NAME, soon: &["WirelessEnabled", "ActiveConnections"], later: &[], comes: None },
        Watched { interface: ACTIVE, soon: &["State"], later: &[], comes: Some(When::Soon) },
        Watched { interface: WIRELESS, soon: &["ActiveAccessPoint"], later: &["AccessPoints"], comes: Some(When::Soon) },
        Watched { interface: POINT, soon: &[], later: &["Ssid", "Strength"], comes: Some(When::Later) },
        Watched { interface: SAVED, soon: &[], later: &[], comes: Some(When::Soon) },
    ],
    signals: &[(SAVED, "Updated")],
};

/// What stands for no object.
const NOTHING: &str = "/";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Network {
    pub wifi_on: bool,
    pub nets: Vec<Net>,
    pub vpns: Vec<Vpn>,
}

/// A connection that NetworkManager keeps.
#[derive(Clone, Debug, PartialEq)]
struct Saved {
    path: Path<'static>,
    name: String,
    vpn: bool,
    /// Of a wireless one.
    ssid: Vec<u8>,
    /// When it was last used, in seconds since 1970.
    used: u64,
}

/// An access point as a device sees it.
#[derive(Clone, Copy, Debug)]
struct Point<'a> {
    device: &'a Path<'static>,
    path: &'a Path<'static>,
    ssid: &'a [u8],
    /// 0..=100
    signal: u8,
    in_use: bool,
}

/// As it is shown, and asked for again. (An SSID may be any bytes.)
fn shown(ssid: &[u8]) -> String {
    String::from_utf8_lossy(ssid).into_owned()
}

/// All access points in sight, but those that hide their name.
fn points(objects: &Objects) -> impl Iterator<Item = Point<'_>> {
    objects.keys().flat_map(move |device| {
        let seen = prop::<Vec<Path<'static>>>(objects, device, WIRELESS, "AccessPoints");
        let used = prop::<Path<'static>>(objects, device, WIRELESS, "ActiveAccessPoint");
        seen.into_iter().flatten().filter_map(move |path| {
            let ssid = prop::<Vec<u8>>(objects, path, POINT, "Ssid").filter(|s| s.iter().any(|b| *b != 0))?;
            let signal = prop::<u8>(objects, path, POINT, "Strength").copied().unwrap_or(0);
            Some(Point { device, path, ssid, signal, in_use: used == Some(path) })
        })
    })
}

/// Visible networks: one row per SSID (the strongest access point / band;
/// connected if any of them is), connected first then by signal, at most `max`.
fn nets(objects: &Objects, max: usize) -> Vec<Net> {
    let mut by: Vec<Net> = Vec::new();
    for p in points(objects) {
        let ssid = shown(p.ssid);
        match by.iter_mut().find(|n| n.ssid == ssid) {
            Some(n) => {
                n.signal = n.signal.max(p.signal);
                n.connected |= p.in_use;
            }
            None => by.push(Net { ssid, signal: p.signal, connected: p.in_use }),
        }
    }
    by.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.signal.cmp(&a.signal)).then(a.ssid.cmp(&b.ssid)));
    by.truncate(max);
    by
}

/// The active connection of a saved one, if it is up or coming up.
fn active<'a>(objects: &'a Objects, saved: &Path<'static>) -> Option<&'a Path<'static>> {
    let up = |path: &Path<'static>| {
        let state = prop::<u32>(objects, path, ACTIVE, "State").copied();
        prop::<Path<'static>>(objects, path, ACTIVE, "Connection") == Some(saved) && matches!(state, Some(1 | 2))
    };
    objects.keys().find(|path| up(path))
}

/// VPN and WireGuard connections, active first, then by name.
fn vpns(objects: &Objects, saved: &[Saved]) -> Vec<Vpn> {
    let all = saved.iter().filter(|s| s.vpn);
    let mut v: Vec<Vpn> = all.map(|s| Vpn { name: s.name.clone(), active: active(objects, &s.path).is_some() }).collect();
    v.sort_by(|a, b| b.active.cmp(&a.active).then(a.name.cmp(&b.name)));
    v
}

type Settings = std::collections::HashMap<String, PropMap>;

fn read(path: &Path<'static>, settings: &Settings) -> Option<Saved> {
    let connection = settings.get("connection")?;
    let text = |key: &str| dbus::arg::prop_cast::<String>(connection, key);
    let ssid = settings.get("802-11-wireless").and_then(|w| dbus::arg::prop_cast::<Vec<u8>>(w, "ssid"));
    Some(Saved {
        path: path.clone(),
        name: text("id")?.clone(),
        vpn: matches!(text("type")?.as_str(), "vpn" | "wireguard"),
        ssid: ssid.cloned().unwrap_or_default(),
        used: dbus::arg::prop_cast(connection, "timestamp").copied().unwrap_or(0),
    })
}

/// The saved connections: what they are has to be asked of each.
fn saved(bus: &Bus, objects: &Objects) -> Vec<Saved> {
    let all = objects.iter().filter(|(_, has)| has.contains_key(SAVED));
    all.filter_map(|(path, _)| {
        let (settings,): (Settings,) = bus.ask(message(NAME, path, SAVED, "GetSettings")).ok()?;
        read(path, &settings)
    })
    .collect()
}

/// What there is; nothing if NetworkManager does not run.
pub fn look(bus: &Bus) -> Network {
    let Some(objects) = bus.objects(&SERVICE) else { return Network::default() };
    Network {
        wifi_on: prop(&objects, &PATH.into(), NAME, "WirelessEnabled").copied().unwrap_or(false),
        nets: nets(&objects, MAX_NETS),
        vpns: vpns(&objects, &saved(bus, &objects)),
    }
}

pub fn power(bus: &mut Bus, on: bool) -> Option<()> {
    bus.tell(Topics::NET, "switching Wi-Fi", set(NAME, &PATH.into(), NAME, "WirelessEnabled", on))
}

/// How to connect to a network.
#[derive(Clone, Debug, PartialEq)]
enum Way {
    /// As it was before: the connection and the device.
    Again(Path<'static>, Path<'static>),
    /// It is open: the device and the access point.
    Open(Path<'static>, Path<'static>),
    /// It wants a password we do not have.
    Locked,
}

/// Whether an access point wants a secret: by its WPA or RSN key management,
/// or, without either, for WEP. (OWE encrypts without one.)
fn locked(objects: &Objects, point: &Path<'static>) -> bool {
    const SECRET: u32 = 0x100 | 0x200 | 0x400 | 0x2000;
    let flags = |key: &str| prop::<u32>(objects, point, POINT, key).copied().unwrap_or(0);
    let keys = flags("WpaFlags") | flags("RsnFlags");
    keys & SECRET != 0 || (keys == 0 && flags("Flags") & 1 != 0)
}

/// The way to the network shown as `ssid`, over its strongest access point;
/// `None` if it is out of sight. Of several saved, the last used is taken.
fn way(objects: &Objects, saved: &[Saved], ssid: &str) -> Option<Way> {
    let point = points(objects).filter(|p| shown(p.ssid) == ssid).max_by_key(|p| p.signal)?;
    let known = saved.iter().filter(|s| s.ssid == point.ssid).max_by_key(|s| s.used);
    Some(match known {
        Some(known) => Way::Again(known.path.clone(), point.device.clone()),
        None if locked(objects, point.path) => Way::Locked,
        None => Way::Open(point.device.clone(), point.path.clone()),
    })
}

pub fn connect(bus: &mut Bus, ssid: &str) -> Option<()> {
    let objects = bus.objects(&SERVICE)?;
    let what = format!("connecting to {ssid}");
    let call = |member: &str| message(NAME, &PATH.into(), NAME, member);
    match way(&objects, &saved(bus, &objects), ssid) {
        Some(Way::Again(known, device)) => {
            let anywhere = Path::from(NOTHING);
            bus.tell(Topics::NET, what, call("ActivateConnection").append3(known, device, anywhere))
        }
        Some(Way::Open(device, point)) => {
            bus.tell(Topics::NET, what, call("AddAndActivateConnection").append3(Settings::new(), device, point))
        }
        out => {
            let why = if out.is_some() { "it wants a password, and none is saved" } else { "it is out of sight" };
            eprintln!("xiq: {what}: {why}");
            None
        }
    }
}

/// Brings the VPN of that name up, or down.
pub fn vpn(bus: &mut Bus, name: &str, up: bool) -> Option<()> {
    let objects = bus.objects(&SERVICE)?;
    let all = saved(bus, &objects);
    let vpn = all.iter().find(|s| s.vpn && s.name == name)?;
    let call = |member: &str| message(NAME, &PATH.into(), NAME, member);
    match (up, active(&objects, &vpn.path)) {
        (true, None) => {
            let any = Path::from(NOTHING);
            bus.tell(Topics::NET, format!("bringing {name} up"), call("ActivateConnection").append3(&vpn.path, &any, &any))
        }
        (false, Some(active)) => bus.tell(Topics::NET, format!("taking {name} down"), call("DeactivateConnection").append1(active)),
        // As it is already.
        _ => None,
    }
}

#[cfg(test)]
#[path = "network_tests.rs"]
mod tests;
