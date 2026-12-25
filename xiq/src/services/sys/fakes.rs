//! For the tests: a bus of its own with a NetworkManager, a BlueZ and a power
//! profiles' daemon on it that are none. Nothing here reaches the machine's.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dbus::arg::{PropMap, RefArg, Variant};
use dbus::channel::Channel;
use dbus::message::MessageType;
use dbus::{Message, Path};

use super::bus::Objects;

pub const NM: &str = "org.freedesktop.NetworkManager";
pub const BLUEZ: &str = "org.bluez";
pub const PROFILES: &str = "org.freedesktop.UPower.PowerProfiles";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// What the networks here take.
pub const PASSWORD: &str = "correct horse";

type Settings = HashMap<String, PropMap>;

pub type Value = Box<dyn RefArg + 'static>;

pub fn own(text: &str) -> Value {
    Box::new(text.to_string())
}

/// An interface of an object, with its properties.
pub struct Given {
    pub path: Path<'static>,
    interface: &'static str,
    properties: PropMap,
}

pub fn given(path: &'static str, interface: &'static str, properties: Vec<(&str, Value)>) -> Given {
    let properties = properties.into_iter().map(|(key, value)| (key.to_string(), Variant(value))).collect();
    Given { path: path.into(), interface, properties }
}

impl Given {
    pub fn put(self, objects: &mut Objects) {
        objects.entry(self.path).or_default().insert(self.interface.into(), self.properties);
    }
}

/// Waits for what is to come soon.
pub fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(start.elapsed() < Duration::from_secs(2), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[derive(Default)]
struct State {
    objects: Objects,
    settings: HashMap<Path<'static>, HashMap<String, PropMap>>,
    /// What was asked for, but not what was only looked at.
    calls: Vec<String>,
    /// How often all objects of a service were looked at.
    looks: usize,
    /// Refuses whatever is to be done.
    refuses: bool,
    /// Says nothing of how connecting with a password ended.
    slow: bool,
}

pub struct Fakes {
    daemon: Child,
    dir: PathBuf,
    pub address: String,
    state: Arc<Mutex<State>>,
    says: Option<Sender<Message>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

const CONFIG: &str = r#"<busconfig><type>session</type><listen>unix:path=DIR/bus</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>"#;

impl Fakes {
    pub fn start(objects: Vec<Given>) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!("xiq-bus-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        // (A socket's path must be short.)
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("bus.conf"), CONFIG.replace("DIR", dir.to_str().unwrap())).unwrap();
        let mut daemon = Command::new("dbus-daemon");
        daemon.arg("--nofork").arg(format!("--config-file={}/bus.conf", dir.display())).stdout(Stdio::null());
        let daemon = crate::services::dies_with_us(&mut daemon).spawn().expect("these tests need dbus-daemon");
        let address = format!("unix:path={}/bus", dir.display());
        let mut state = State::default();
        objects.into_iter().for_each(|g| g.put(&mut state.objects));
        let (says, said) = channel();
        let mut me = Self { daemon, dir, address, state: Arc::new(Mutex::new(state)), says: Some(says), thread: None };
        let channel = until("the bus", || {
            let mut channel = Channel::open_private(&me.address).ok()?;
            channel.register().ok()?;
            Some(channel)
        });
        for name in [NM, BLUEZ, PROFILES] {
            own_name(&channel, name, true);
        }
        let state = me.state.clone();
        me.thread = Some(std::thread::spawn(move || serve(&channel, &state, &said)));
        me
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// Keeps a connection of that name and kind.
    pub fn save(&self, path: &'static str, name: &str, kind: &str, ssid: &str) {
        let part = |all: Vec<(&str, Value)>| all.into_iter().map(|(k, v)| (k.to_string(), Variant(v))).collect::<PropMap>();
        let mut settings = HashMap::from([("connection".to_string(), part(vec![("id", own(name)), ("type", own(kind))]))]);
        if !ssid.is_empty() {
            settings.insert("802-11-wireless".into(), part(vec![("ssid", Box::new(ssid.as_bytes().to_vec()))]));
        }
        let mut state = self.state();
        state.settings.insert(path.into(), settings);
        given(path, "org.freedesktop.NetworkManager.Settings.Connection", Vec::new()).put(&mut state.objects);
    }

    pub fn refuse(&self) {
        self.state().refuses = true;
    }

    /// Connecting with a password goes on until the test ends it.
    pub fn take_time(&self) {
        self.state().slow = true;
    }

    pub fn calls(&self) -> Vec<String> {
        self.state().calls.clone()
    }

    pub fn looks(&self) -> usize {
        self.state().looks
    }

    /// Something changes by itself, and is said.
    pub fn change(&self, path: &'static str, interface: &'static str, key: &str, value: Value) {
        let said = change(&mut self.state(), &path.into(), interface, key, value);
        self.says.as_ref().unwrap().send(said).unwrap();
    }

    /// Something says it changed.
    pub fn say(&self, message: Message) {
        self.says.as_ref().unwrap().send(message).unwrap();
    }

    /// The bus itself ends.
    pub fn end(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

impl std::ops::Drop for Fakes {
    fn drop(&mut self) {
        drop(self.says.take());
        self.end();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn own_name(channel: &Channel, name: &str, keep: bool) {
    let member = if keep { "RequestName" } else { "ReleaseName" };
    let call = Message::new_method_call("org.freedesktop.DBus", "/", "org.freedesktop.DBus", member).unwrap().append1(name);
    let call = if keep { call.append1(4u32) } else { call };
    channel.send_with_reply_and_block(call, Duration::from_secs(2)).unwrap();
}

fn change(state: &mut State, path: &Path<'static>, interface: &str, key: &str, value: Value) -> Message {
    let news = PropMap::from([(key.to_string(), Variant(value.box_clone()))]);
    state.objects.entry(path.clone()).or_default().entry(interface.into()).or_default().insert(key.into(), Variant(value));
    Message::new_signal(&**path, PROPERTIES, "PropertiesChanged").unwrap().append3(interface, news, Vec::<String>::new())
}

/// Answers until nobody can say anything any more. A signal that names a
/// service as its path's last part and "gone" as its member has it leave.
fn serve(channel: &Channel, state: &Mutex<State>, said: &Receiver<Message>) {
    loop {
        match said.try_recv() {
            Ok(message) if message.member().is_some_and(|m| &*m == "gone") => own_name(channel, message.read1().unwrap(), false),
            Ok(message) => drop(channel.send(message)),
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
        }
        if channel.read_write(Some(Duration::from_millis(1))).is_err() {
            return;
        }
        while let Some(message) = channel.pop_message() {
            if message.msg_type() == MessageType::MethodCall {
                answer(channel, &mut state.lock().unwrap(), &message);
            }
        }
    }
}

fn gone(path: &Path<'static>, interface: &str) -> Message {
    Message::new_signal("/org/freedesktop", "org.freedesktop.DBus.ObjectManager", "InterfacesRemoved").unwrap().append2(path, vec![interface])
}

/// Keeps a connection for a network and tries it, as NetworkManager does:
/// with a password it does not take, the device gives up and the connection
/// stays.
fn join(channel: &Channel, state: &mut State, call: &Message, device: Path<'static>, password: &str) {
    let active = "org.freedesktop.NetworkManager.Connection.Active";
    let (saved, up) = (Path::from("/org/freedesktop/NetworkManager/Settings/9"), Path::from("/org/freedesktop/NetworkManager/ActiveConnection/9"));
    let part = |all: Vec<(&str, Value)>| all.into_iter().map(|(k, v)| (k.to_string(), Variant(v))).collect::<PropMap>();
    let point: Path = call.read3::<Settings, Path, Path>().unwrap().2;
    let ssid = state.objects[&point.into_static()]["org.freedesktop.NetworkManager.AccessPoint"]["Ssid"].0.box_clone();
    let settings = [
        ("connection".to_string(), part(vec![("id", own("new")), ("type", own("802-11-wireless"))])),
        ("802-11-wireless".to_string(), part(vec![("ssid", ssid)])),
    ];
    state.settings.insert(saved.clone(), settings.into());
    given("/org/freedesktop/NetworkManager/Settings/9", "org.freedesktop.NetworkManager.Settings.Connection", Vec::new()).put(&mut state.objects);
    let mut say = vec![call.method_return().append2(&saved, &up), change(state, &up, active, "State", Box::new(1u32))];
    if state.slow {
    } else if password == PASSWORD {
        say.push(change(state, &up, active, "State", Box::new(2u32)));
    } else {
        let gave_up = Message::new_signal(&*device, "org.freedesktop.NetworkManager.Device", "StateChanged").unwrap();
        say.push(gave_up.append3(120u32, 60u32, 7u32));
        say.push(change(state, &up, active, "State", Box::new(4u32)));
        state.objects.remove(&up);
        say.push(gone(&up, active));
    }
    for message in say {
        let _ = channel.send(message);
    }
}

fn answer(channel: &Channel, state: &mut State, call: &Message) {
    let path = call.path().unwrap().into_static();
    let (interface, member) = (call.interface().unwrap().to_string(), call.member().unwrap().to_string());
    let done = |signals: Vec<Message>| {
        for message in signals.into_iter().chain([call.method_return()]) {
            let _ = channel.send(message);
        }
    };
    match member.as_str() {
        "GetManagedObjects" => {
            state.looks += 1;
            // Each service shows its own.
            let ours = |p: &Path<'static>| p.starts_with("/org/bluez") == (&*path == "/");
            let all: Vec<_> = state.objects.iter().filter(|(p, _)| ours(p)).collect();
            let all: HashMap<_, _> = all.into_iter().collect();
            let _ = channel.send(call.method_return().append1(all));
        }
        "GetSettings" => drop(channel.send(call.method_return().append1(&state.settings[&path]))),
        "Get" => {
            let (of, key): (String, String) = call.read2().unwrap();
            let _ = channel.send(call.method_return().append1(&state.objects[&path][&of][&key]));
        }
        _ if state.refuses => {
            state.calls.push(member);
            let _ = channel.send(call.error(&"org.test.Refused".into(), c"not today"));
        }
        "Set" => {
            let (of, key, value): (String, String, Variant<Value>) = call.read3().unwrap();
            state.calls.push(format!("{key} = {}", value.0.as_str().map_or_else(|| (value.0.as_i64() == Some(1)).to_string(), str::to_string)));
            done(vec![change(state, &path, &of, &key, value.0)]);
        }
        "Connect" | "Disconnect" => {
            state.calls.push(format!("{member} {path}"));
            done(vec![change(state, &path, &interface, "Connected", Box::new(member == "Connect"))]);
        }
        "AddAndActivateConnection" if call.read1::<Settings>().is_ok_and(|s| !s.is_empty()) => {
            let (settings, device, point): (Settings, Path, Path) = call.read3().unwrap();
            let security = &settings["802-11-wireless-security"];
            let text = |key: &str| security[key].0.as_str().unwrap().to_string();
            state.calls.push(format!("{member} {device} {point} {} {}", text("key-mgmt"), text("psk")));
            join(channel, state, call, device.into_static(), &text("psk"));
        }
        "Delete" => {
            state.calls.push(format!("{member} {path}"));
            state.settings.remove(&path);
            state.objects.remove(&path);
            done(vec![gone(&path, "org.freedesktop.NetworkManager.Settings.Connection")]);
        }
        "ActivateConnection" | "AddAndActivateConnection" => {
            let args: Vec<String> = call.iter_init().filter_map(|a| a.as_str().map(str::to_string)).collect();
            state.calls.push(format!("{member} {}", args.join(" ")));
            let active = "org.freedesktop.NetworkManager.Connection.Active";
            let up = Path::from("/org/freedesktop/NetworkManager/ActiveConnection/9");
            if member == "ActivateConnection" {
                change(state, &up, active, "Connection", Box::new(Path::from(args[0].clone())));
            }
            change(state, &up, active, "State", Box::new(2u32));
            let root = Path::from("/org/freedesktop/NetworkManager");
            done(vec![change(state, &root, NM, "ActiveConnections", Box::new(vec![up]))]);
        }
        "DeactivateConnection" => {
            let down: Path = call.read1().unwrap();
            state.calls.push(format!("{member} {down}"));
            state.objects.remove(&down.into_static());
            let root = Path::from("/org/freedesktop/NetworkManager");
            done(vec![change(state, &root, NM, "ActiveConnections", Box::new(Vec::<Path<'static>>::new()))]);
        }
        other => panic!("nobody asks for {interface}.{other}"),
    }
}
