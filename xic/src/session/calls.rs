//! logind's calls as messages, and its replies and signals read.

use dbus::{Kind, Malformed, Message, message::NO_REPLY};

use super::{Device, Pause, Signal};

pub const LOGIND: &str = "org.freedesktop.login1";
const ROOT: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const SESSION: &str = "org.freedesktop.login1.Session";
const SEAT: &str = "org.freedesktop.login1.Seat";
const USER: &str = "org.freedesktop.login1.User";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";

fn bus(member: &str) -> Message {
    Message::call(BUS, BUS_PATH, BUS, member)
}

/// The first call on a connection.
pub fn hello() -> Message {
    bus("Hello")
}

/// Whose unique name logind's is: what its signals must come from.
pub fn owner() -> Message {
    bus("GetNameOwner").with("s", |w| w.string(LOGIND))
}

/// Has the bus pass on logind's signals about `session`.
pub fn watch(session: &str) -> [Message; 2] {
    let rule = |interface: &str| {
        let rule =
            format!("type='signal',sender='{LOGIND}',interface='{interface}',path='{session}'");
        bus("AddMatch").with("s", |w| w.string(&rule))
    };
    [rule(SESSION), rule(PROPERTIES)]
}

fn manager(member: &str) -> Message {
    Message::call(LOGIND, ROOT, MANAGER, member)
}

pub fn session_of_pid(pid: u32) -> Message {
    manager("GetSessionByPID").with("u", |w| w.uint(pid))
}

pub fn session_by_id(id: &str) -> Message {
    manager("GetSession").with("s", |w| w.string(id))
}

pub fn user(uid: u32) -> Message {
    manager("GetUser").with("u", |w| w.uint(uid))
}

fn property(path: &str, interface: &str, name: &str) -> Message {
    let call = Message::call(LOGIND, path, PROPERTIES, "Get");
    call.with("ss", |w| {
        w.string(interface);
        w.string(name);
    })
}

/// The user's graphical session, `(id, path)`.
pub fn display_of(user: &str) -> Message {
    property(user, USER, "Display")
}

pub fn active_of(session: &str) -> Message {
    property(session, SESSION, "Active")
}

pub fn seat_of(session: &str) -> Message {
    property(session, SESSION, "Seat")
}

pub fn vt_of(session: &str) -> Message {
    property(session, SESSION, "VTNr")
}

fn session(path: &str, member: &str) -> Message {
    Message::call(LOGIND, path, SESSION, member)
}

/// Makes us the session's controller; not by force.
pub fn take_control(path: &str) -> Message {
    session(path, "TakeControl").with("b", |w| w.boolean(false))
}

pub fn release_control(path: &str) -> Message {
    session(path, "ReleaseControl")
}

fn of_device(path: &str, member: &str, device: Device) -> Message {
    session(path, member).with("uu", |w| {
        w.uint(device.major);
        w.uint(device.minor);
    })
}

pub fn take_device(path: &str, device: Device) -> Message {
    of_device(path, "TakeDevice", device)
}

pub fn release_device(path: &str, device: Device) -> Message {
    of_device(path, "ReleaseDevice", device)
}

/// Says we stopped using a device asked back; nothing comes of it.
pub fn paused(path: &str, device: Device) -> Message {
    let mut done = of_device(path, "PauseDeviceComplete", device);
    done.flags = NO_REPLY;
    done
}

/// Brings another virtual terminal to the screen.
pub fn switch_to(seat: &str, vt: u32) -> Message {
    Message::call(LOGIND, seat, SEAT, "SwitchTo").with("u", |w| w.uint(vt))
}

/// Whether `reply` may answer a call of ours to logind, whose unique name is
/// `owner`: it comes from logind, or is the bus saying it cannot.
pub fn answers(reply: &Message, owner: &str) -> bool {
    match reply.kind {
        Kind::Return => reply.sender == owner,
        Kind::Error => reply.sender == owner || reply.sender == BUS,
        Kind::Call | Kind::Signal => false,
    }
}

/// A reply holding an object path.
pub fn path_in(reply: &Message) -> Result<String, Malformed> {
    expect(reply, "o")?;
    reply.arguments().string().map(str::to_owned)
}

pub fn name_in(reply: &Message) -> Result<String, Malformed> {
    expect(reply, "s")?;
    reply.arguments().string().map(str::to_owned)
}

/// `TakeDevice`'s reply: which descriptor is the device's, and whether it is
/// paused.
pub fn device_in(reply: &Message) -> Result<(u32, bool), Malformed> {
    expect(reply, "hb")?;
    let mut a = reply.arguments();
    Ok((a.uint()?, a.boolean()?))
}

fn expect(message: &Message, signature: &str) -> Result<(), Malformed> {
    match message.signature == signature {
        true => Ok(()),
        false => Err(Malformed("a reply of other types than asked")),
    }
}

/// A property that is a boolean.
pub fn flag_in(reply: &Message) -> Result<bool, Malformed> {
    expect(reply, "v")?;
    let mut a = reply.arguments();
    match a.variant()? {
        "b" => a.boolean(),
        _ => Err(Malformed("property is no boolean")),
    }
}

pub fn number_in(reply: &Message) -> Result<u32, Malformed> {
    expect(reply, "v")?;
    let mut a = reply.arguments();
    match a.variant()? {
        "u" => a.uint(),
        _ => Err(Malformed("property is no number")),
    }
}

/// A property that names an object by `(id, path)`; `None` for no object,
/// which logind writes as an empty id.
pub fn object_in(reply: &Message) -> Result<Option<String>, Malformed> {
    expect(reply, "v")?;
    let mut a = reply.arguments();
    let kind = a.variant()?;
    if kind != "(so)" && kind != "(uo)" {
        return Err(Malformed("property names no object"));
    }
    a.pad(8)?;
    let named = match kind {
        "(so)" => !a.string()?.is_empty(),
        _ => a.uint().map(|_| true)?,
    };
    let path = a.string()?;
    Ok((named && path != "/").then(|| path.to_owned()))
}

/// What a signal from `owner` says of the session at `path`; `None` for
/// anything else.
pub fn signal(message: &Message, owner: &str, path: &str) -> Option<Signal> {
    if message.kind != Kind::Signal || message.sender != owner || message.path != path {
        return None;
    }
    let mut a = message.arguments();
    let found = match (message.interface.as_str(), message.member.as_str()) {
        (SESSION, "PauseDevice") if message.signature == "uus" => {
            let device = device(&mut a)?;
            let how = match a.string().ok()? {
                "pause" => Pause::Ask,
                "force" => Pause::Force,
                "gone" => Pause::Gone,
                _ => return None,
            };
            Signal::Paused(device, how)
        }
        (SESSION, "ResumeDevice") if message.signature == "uuh" => {
            let device = device(&mut a)?;
            Signal::Resumed(device, a.uint().ok()?)
        }
        (PROPERTIES, "PropertiesChanged") if message.signature == "sa{sv}as" => {
            Signal::Active(active_changed(message)?)
        }
        _ => return None,
    };
    Some(found)
}

fn device(a: &mut dbus::Reader<'_>) -> Option<Device> {
    Some(Device {
        major: a.uint().ok()?,
        minor: a.uint().ok()?,
    })
}

/// `Active` among the session's changed properties.
fn active_changed(message: &Message) -> Option<bool> {
    let mut a = message.arguments();
    if a.string().ok()? != SESSION {
        return None;
    }
    let mut changed = a.array(b'{').ok()?;
    while !changed.is_empty() {
        changed.pad(8).ok()?;
        let name = changed.string().ok()?;
        let kind = changed.variant().ok()?;
        if name == "Active" && kind == "b" {
            return changed.boolean().ok();
        }
        changed.skip(kind).ok()?;
    }
    None
}

#[cfg(test)]
mod tests;
