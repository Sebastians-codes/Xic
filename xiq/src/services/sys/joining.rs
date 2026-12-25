//! A network being connected to with a password: what NetworkManager says of
//! it, until it is connected or given up.

use dbus::arg::PropMap;
use dbus::message::MessageType;
use dbus::{Message, Path};

use super::bus::message;
use super::network::{ACTIVE, DEVICE, NAME, SAVED};
use super::Attempt;

/// Of a device: it gave up (`NM_DEVICE_STATE_FAILED`).
const GAVE_UP: u32 = 120;
/// Why: the password was not the right one, and nobody had another
/// (`NM_DEVICE_STATE_REASON_NO_SECRETS`).
const NO_SECRETS: u32 = 7;
/// Of a connection: it is up, or it is down.
const UP: u32 = 2;
const DOWN: u32 = 4;

pub struct Joining {
    device: Path<'static>,
    /// The number of the message that asked for it.
    asked: u32,
    /// What was made for it: the connection that is kept, and the active one.
    made: Option<(Path<'static>, Path<'static>)>,
    /// The device gave up for want of the right password.
    wrong: bool,
}

impl Joining {
    pub fn new(device: Path<'static>, asked: u32) -> Self {
        Self { device, asked, made: None, wrong: false }
    }

    /// Takes in what came over the bus: how the attempt ended, if it did.
    pub fn hear(&mut self, said: &Message) -> Option<Attempt> {
        if said.get_reply_serial() == Some(self.asked) {
            self.made = said.read2::<Path, Path>().ok().map(|(saved, active)| (saved.into_static(), active.into_static()));
            // Refused, as a password that cannot be one is.
            return (said.msg_type() == MessageType::Error || self.made.is_none()).then_some(Attempt::Failed);
        }
        let ours = |path: &Path| self.made.as_ref().is_some_and(|(_, active)| active == path);
        let down = || if self.wrong { Attempt::WrongPassword } else { Attempt::Failed };
        match (&*said.interface()?, &*said.member()?) {
            // Said before the connection is said to be down.
            (DEVICE, "StateChanged") if said.path()? == self.device => {
                let (now, _, why) = said.read3::<u32, u32, u32>().ok()?;
                if now == GAVE_UP {
                    self.wrong = why == NO_SECRETS;
                }
                None
            }
            (_, "PropertiesChanged") if ours(&said.path()?) => {
                let (of, news) = said.read2::<&str, PropMap>().ok()?;
                let state = dbus::arg::prop_cast::<u32>(&news, "State").filter(|_| of == ACTIVE)?;
                match *state {
                    UP => Some(Attempt::Connected),
                    DOWN => Some(down()),
                    _ => None,
                }
            }
            (_, "InterfacesRemoved") if ours(&said.read1::<Path>().ok()?) => Some(down()),
            (_, "NameOwnerChanged") if said.read1::<&str>().ok()? == NAME => Some(Attempt::Failed),
            _ => None,
        }
    }

    /// Has NetworkManager forget what it keeps for it: with a password that
    /// may be wrong, the network would be one that is known and never asked
    /// about again.
    pub fn forget(&self) -> Option<Message> {
        self.made.as_ref().map(|(saved, _)| message(NAME, saved, SAVED, "Delete"))
    }
}

#[cfg(test)]
mod tests {
    use dbus::arg::{RefArg, Variant};

    use super::*;

    const WLAN: &str = "/device/3";

    fn signal(path: &str, interface: &str, member: &str) -> Message {
        Message::new_signal(path, interface, member).unwrap()
    }

    fn device(path: &str, state: u32, why: u32) -> Message {
        signal(path, DEVICE, "StateChanged").append3(state, 0u32, why)
    }

    fn state(path: &str, state: u32) -> Message {
        let news = PropMap::from([("State".to_string(), Variant(Box::new(state) as Box<dyn RefArg>))]);
        signal(path, "org.freedesktop.DBus.Properties", "PropertiesChanged").append3(ACTIVE, news, Vec::<String>::new())
    }

    /// One that NetworkManager has taken on.
    fn begun() -> Joining {
        let mut joining = Joining::new(WLAN.into(), 7);
        joining.made = Some(("/saved/5".into(), "/active/5".into()));
        joining
    }

    fn ends(said: &[Message]) -> Option<Attempt> {
        let mut joining = begun();
        said.iter().find_map(|m| joining.hear(m))
    }

    #[test]
    fn it_is_over_once_the_connection_is_up() {
        assert_eq!(ends(&[device(WLAN, 50, 0), state("/active/5", 1)]), None);
        assert_eq!(ends(&[state("/active/5", 1), state("/active/5", 2)]), Some(Attempt::Connected));
    }

    #[test]
    fn a_wrong_password_is_told_from_whatever_else_goes_wrong() {
        let down = || state("/active/5", 4);
        assert_eq!(ends(&[device(WLAN, 120, 7), down()]), Some(Attempt::WrongPassword));
        assert_eq!(ends(&[device(WLAN, 120, 53), down()]), Some(Attempt::Failed), "out of sight");
        assert_eq!(ends(&[device("/device/9", 120, 7), down()]), Some(Attempt::Failed), "another device's");
        assert_eq!(ends(&[device(WLAN, 60, 7), down()]), Some(Attempt::Failed), "it did not give up for it");
        assert_eq!(ends(&[down()]), Some(Attempt::Failed));
    }

    #[test]
    fn it_is_over_when_the_connection_or_networkmanager_goes() {
        let gone = |path: &str| signal("/org/freedesktop", "org.freedesktop.DBus.ObjectManager", "InterfacesRemoved").append2(Path::from(path.to_string()), vec![ACTIVE]);
        assert_eq!(ends(&[gone("/active/5")]), Some(Attempt::Failed));
        let left = |name: &str| signal("/org/freedesktop/DBus", "org.freedesktop.DBus", "NameOwnerChanged").append3(name, ":1.5", "");
        assert_eq!(ends(&[left(NAME)]), Some(Attempt::Failed));
        assert_eq!(ends(&[left("org.bluez"), gone("/active/4"), state("/active/4", 4)]), None, "none of them ours");
    }
}
