//! `org.freedesktop.FileManager1`: what browsers and other programs call for "show
//! in folder".

use super::dbus::{Connection, METHOD_CALL, Message, Value};
use super::uri;
use std::ffi::OsStr;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

pub const NAME: &str = "org.freedesktop.FileManager1";

const INTROSPECTION: &str = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node>
  <interface name="org.freedesktop.FileManager1">
    <method name="ShowFolders"><arg name="URIs" type="as" direction="in"/><arg name="StartupId" type="s" direction="in"/></method>
    <method name="ShowItems"><arg name="URIs" type="as" direction="in"/><arg name="StartupId" type="s" direction="in"/></method>
    <method name="ShowItemProperties"><arg name="URIs" type="as" direction="in"/><arg name="StartupId" type="s" direction="in"/></method>
  </interface>
  <interface name="org.freedesktop.DBus.Introspectable"><method name="Introspect"><arg type="s" direction="out"/></method></interface>
  <interface name="org.freedesktop.DBus.Peer"><method name="Ping"/></interface>
</node>
"#;

/// What was asked to be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    /// These folders, opened.
    Folders,
    /// These files, selected in their folders.
    Items,
    /// The properties of these.
    Properties,
}

/// Serves on the bus at `address` until no call has come for `idle`. `ready` is
/// called once the name is ours, `show` for each call with the local paths it named.
/// An error when the bus can't be reached or another program has the name.
pub fn serve(
    address: &OsStr,
    idle: Duration,
    ready: impl FnOnce(),
    mut show: impl FnMut(Show, Vec<PathBuf>),
) -> io::Result<()> {
    let mut bus = Connection::open(address)?;
    if !bus.own(NAME)? {
        return Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            "another file manager answers already",
        ));
    }
    bus.set_timeout(Some(idle))?;
    ready();
    loop {
        let call = match bus.receive() {
            Ok(m) => m,
            // nobody has called for long, or the bus is gone: both end the service
            Err(e)
                if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::UnexpectedEof) =>
            {
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        if call.kind == METHOD_CALL {
            answer(&mut bus, &call, &mut show)?;
        }
    }
}

fn answer(
    bus: &mut Connection,
    call: &Message,
    show: &mut impl FnMut(Show, Vec<PathBuf>),
) -> io::Result<()> {
    // a call may leave the interface out
    let is = |interface: &str| call.interface.is_empty() || call.interface == interface;
    let what = match call.member.as_str() {
        "ShowFolders" => Some(Show::Folders),
        "ShowItems" => Some(Show::Items),
        "ShowItemProperties" => Some(Show::Properties),
        _ => None,
    };
    match what {
        Some(what) if is(NAME) && matches!(call.signature().as_str(), "as" | "ass") => {
            // answered first: the caller need not wait while a window opens
            bus.reply(call, Vec::new())?;
            let Some(Value::Array(_, list)) = call.body.first() else { return Ok(()) };
            let paths: Vec<PathBuf> =
                list.iter().filter_map(|v| uri::to_path(v.as_str()?)).collect();
            if !paths.is_empty() {
                show(what, paths);
            }
            Ok(())
        }
        _ if call.member == "Introspect" && is("org.freedesktop.DBus.Introspectable") => {
            bus.reply(call, vec![Value::Str(INTROSPECTION.into())])
        }
        _ if call.member == "Ping" && is("org.freedesktop.DBus.Peer") => {
            bus.reply(call, Vec::new())
        }
        _ => bus.fail(
            call,
            "org.freedesktop.DBus.Error.UnknownMethod",
            &format!("no method {} with signature \"{}\"", call.member, call.signature()),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::test::Folder;
    use std::ffi::OsString;
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc;

    /// A bus of the test's own.
    struct Bus(Child, OsString);

    impl Bus {
        fn start(f: &Folder) -> Bus {
            let mut daemon = Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--print-address"])
                // short and in no one's way: a socket's path has little room
                .arg(format!("--address=unix:tmpdir={}", f.0.display()))
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut address = String::new();
            BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();
            Bus(daemon, address.trim().into())
        }
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn calls_show_what_they_name() {
        let f = Folder::new();
        let bus = Bus::start(&f);
        let address = bus.1.clone();
        let (ready, is_ready) = mpsc::channel();
        let (shown, told) = mpsc::channel();
        let server = std::thread::spawn(move || {
            serve(
                &address,
                Duration::from_millis(500),
                move || ready.send(()).unwrap(),
                move |what, paths| shown.send((what, paths)).unwrap(),
            )
        });
        is_ready.recv_timeout(Duration::from_secs(10)).unwrap();
        let mut client = Connection::open(&bus.1).unwrap();
        assert!(!client.own(NAME).unwrap());
        let call =
            |member: &str| Message::call(NAME, "/org/freedesktop/FileManager1", NAME, member);
        let mut items = call("ShowItems");
        items.body = vec![
            Value::strings(["file:///a%20b/c", "http://x/y", "file:///d"]),
            Value::Str(String::new()),
        ];
        client.request(items).unwrap();
        let (what, paths) = told.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(what, Show::Items);
        assert_eq!(paths, [PathBuf::from("/a b/c"), PathBuf::from("/d")]);
        assert!(client.request(call("Nothing")).unwrap_err().to_string().contains("UnknownMethod"));
        // idle: it goes away by itself
        server.join().unwrap().unwrap();
    }
}
