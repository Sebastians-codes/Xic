//! The system bus: asks the services on it, and hears from them when
//! something changes, so that nothing of theirs is looked at by the clock.

use std::collections::{BTreeMap, HashMap};
use std::os::fd::RawFd;
use std::time::Duration;

use dbus::arg::{Append, Arg, PropMap, ReadAll, Variant};
use dbus::channel::{BusType, Channel};
use dbus::message::MessageType;
use dbus::{Message, Path};

use super::joining::Joining;
use super::pairing::{self, Answer, Paired, Pairing, Step};
use super::{bluetooth, network, power, Attempt, Topics};

/// How long a service may take to answer: they do at once.
const PATIENCE: Duration = Duration::from_secs(2);

const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const OBJECTS: &str = "org.freedesktop.DBus.ObjectManager";
const DAEMON: &str = "org.freedesktop.DBus";

/// All objects of a service: of each its interfaces, with their properties.
pub type Objects = BTreeMap<Path<'static>, HashMap<String, PropMap>>;

/// A property of an object, if it is there and of that type.
pub fn prop<'a, T: 'static>(objects: &'a Objects, path: &Path<'static>, interface: &str, key: &str) -> Option<&'a T> {
    dbus::arg::prop_cast(objects.get(path)?.get(interface)?, key)
}

/// When a change is to be looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum When {
    /// With the next look by the clock: it drifts, as a signal's strength.
    Later,
    /// As soon as the burst it comes in is over.
    Soon,
}

/// An interface of a service's objects, and when what of it matters.
pub struct Watched {
    pub interface: &'static str,
    pub soon: &'static [&'static str],
    pub later: &'static [&'static str],
    /// An object with it came or went.
    pub comes: Option<When>,
}

/// A service on the bus that a topic is asked of.
pub struct Service {
    pub name: &'static str,
    pub topic: Topics,
    /// The object that knows all others.
    pub root: Option<&'static str>,
    pub watched: &'static [Watched],
    /// Signals of its own (interface, name) that also say of a change.
    pub signals: &'static [(&'static str, &'static str)],
}

const SERVICES: [&Service; 3] = [&network::SERVICE, &bluetooth::SERVICE, &power::SERVICE];

/// All that is asked of the bus.
pub fn topics() -> Topics {
    SERVICES.iter().fold(Topics::NONE, |all, s| all | s.topic)
}

impl Service {
    /// What the bus is to pass on to us: only that, as each wakes us.
    fn rules(&self) -> Vec<String> {
        let from = |sender: &str, interface: &str, member: &str| format!("type='signal',sender='{sender}',interface='{interface}',member='{member}'");
        let mut rules = vec![format!("{},arg0='{}'", from(DAEMON, DAEMON, "NameOwnerChanged"), self.name)];
        let told = self.watched.iter().filter(|w| !w.soon.is_empty() || !w.later.is_empty());
        rules.extend(told.map(|w| format!("{},arg0='{}'", from(self.name, PROPERTIES, "PropertiesChanged"), w.interface)));
        if self.root.is_some() {
            rules.extend(["InterfacesAdded", "InterfacesRemoved"].map(|m| from(self.name, OBJECTS, m)));
        }
        rules.extend(self.signals.iter().map(|(interface, member)| from(self.name, interface, member)));
        rules
    }

    /// Whether, and when, what `signal` says is to be looked at. (Which
    /// service one is of its interfaces say: it only has its sender's number.)
    fn heard(&self, signal: &Message) -> Option<When> {
        let (interface, member) = (signal.interface()?, signal.member()?);
        let watched = |name: &str| self.watched.iter().find(|w| w.interface == name);
        match (&*interface, &*member) {
            (DAEMON, "NameOwnerChanged") => (signal.read1::<&str>().ok()? == self.name).then_some(When::Soon),
            (PROPERTIES, "PropertiesChanged") => {
                let (of, changed, gone) = signal.read3::<&str, PropMap, Vec<&str>>().ok()?;
                let w = watched(of)?;
                let any = |keys: &[&str]| keys.iter().any(|k| changed.contains_key(*k) || gone.contains(k));
                any(w.soon).then_some(When::Soon).or(any(w.later).then_some(When::Later))
            }
            (OBJECTS, "InterfacesAdded") => {
                let (_, all) = signal.read2::<Path, HashMap<&str, PropMap>>().ok()?;
                all.keys().filter_map(|name| watched(name)?.comes).max()
            }
            (OBJECTS, "InterfacesRemoved") => {
                let (_, all) = signal.read2::<Path, Vec<&str>>().ok()?;
                all.iter().filter_map(|name| watched(name)?.comes).max()
            }
            own => self.signals.contains(&own).then_some(When::Soon),
        }
    }
}

/// What the bus had to say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct News {
    pub soon: Topics,
    pub later: Topics,
    /// How connecting with a password ended ([`network::join`]).
    pub joined: Option<Attempt>,
    /// How far pairing a device is ([`bluetooth::pair`]).
    pub pairing: Option<Step>,
}

pub struct Bus {
    channel: Channel,
    /// The topics whose changes we are told of.
    heard: Topics,
    /// What we told a service to do and have no answer to yet, by the number
    /// of the message: what it is about and what to call it.
    told: HashMap<u32, (Topics, String)>,
    /// The network that is being connected to with a password.
    joining: Option<Joining>,
    /// The device that is being paired.
    pairing: Option<Pairing>,
    /// The Bluetooth adapter searches for us.
    searches: bool,
}

impl Bus {
    /// Connects to the system bus, or the one at `address`.
    pub fn open(address: Option<&str>) -> Option<Self> {
        let mut channel = match address {
            None => Channel::get_private(BusType::System).ok()?,
            Some(address) => {
                let mut channel = Channel::open_private(address).ok()?;
                channel.register().ok()?;
                channel
            }
        };
        channel.set_watch_enabled(true);
        Some(Self { channel, heard: Topics::NONE, told: HashMap::new(), joining: None, pairing: None, searches: false })
    }

    pub fn fd(&self) -> RawFd {
        self.channel.watch().fd
    }

    /// The topics whose changes we are told of.
    pub fn heard(&self) -> Topics {
        self.heard
    }

    /// Has the bus tell of changes to `topics`, and of nothing else but how
    /// connecting goes.
    pub fn hear(&mut self, topics: Topics) {
        let topics = if self.joining.is_some() { topics | Topics::NET } else { topics };
        for service in SERVICES {
            match (topics.has(service.topic), self.heard.has(service.topic)) {
                // One rule refused, and it has to be looked at by the clock.
                (true, false) if service.rules().into_iter().all(|r| self.rule("AddMatch", r)) => self.heard = self.heard | service.topic,
                (false, true) => {
                    for rule in service.rules() {
                        self.rule("RemoveMatch", rule);
                    }
                    self.heard = self.heard.without(service.topic);
                }
                _ => {}
            }
        }
    }

    fn rule(&self, member: &str, rule: String) -> bool {
        self.ask::<()>(message(DAEMON, &"/org/freedesktop/DBus".into(), DAEMON, member).append1(rule)).is_ok()
    }

    /// What came since the last time; `None` once the bus is gone.
    pub fn news(&mut self) -> Option<News> {
        self.channel.read_write(Some(Duration::ZERO)).ok()?;
        let mut news = News::default();
        while let Some(mut message) = self.channel.pop_message() {
            if let Some(end) = self.joining.as_mut().and_then(|j| j.hear(&message)) {
                news.joined = Some(end);
                self.joined(end);
            }
            if pairing::is_call(&message) {
                news.pairing = self.called(message).or(news.pairing);
                continue;
            }
            if let Some(end) = self.pairing.as_ref().and_then(|p| p.ends(&mut message)) {
                news.pairing = Some(Step::Ended(end));
                self.paired(end);
            }
            match message.msg_type() {
                MessageType::Signal => {
                    // A device that comes is what a search is for.
                    let found = self.searches && message.member().is_some_and(|m| &*m == "InterfacesAdded");
                    for service in SERVICES {
                        match service.heard(&message) {
                            Some(When::Later) if found && service.topic == Topics::BLUETOOTH => news.soon = news.soon | service.topic,
                            Some(When::Soon) => news.soon = news.soon | service.topic,
                            Some(When::Later) => news.later = news.later | service.topic,
                            None => {}
                        }
                    }
                }
                MessageType::MethodReturn | MessageType::Error => news.soon = news.soon | self.answered(message),
                MessageType::MethodCall => {}
            }
        }
        self.channel.is_connected().then_some(news)
    }

    /// From now on it is heard how that connection goes.
    pub fn follow(&mut self, joining: Joining) {
        self.joined(Attempt::Failed); // (an earlier one is given up)
        self.joining = Some(joining);
    }

    fn joined(&mut self, end: Attempt) {
        let undo = self.joining.take().filter(|_| end != Attempt::Connected).and_then(|j| j.forget());
        if let Some(undo) = undo {
            self.tell(Topics::NET, "forgetting the network", undo);
        }
    }

    /// Searches for Bluetooth devices, or stops.
    pub fn search(&mut self, on: bool) -> Option<u32> {
        if self.searches == on {
            return None;
        }
        let told = bluetooth::search(self, on);
        self.searches = on && told.is_some();
        told
    }

    pub fn searches(&self) -> bool {
        self.searches
    }

    /// From now on what BlueZ asks about that pairing is heard and answered.
    pub fn follow_pairing(&mut self, pairing: Pairing) {
        self.pairing = Some(pairing);
    }

    fn called(&mut self, call: Message) -> Option<Step> {
        let (step, answer) = match self.pairing.as_mut() {
            Some(pairing) => pairing.called(call),
            // (Asked just before it heard that we take no more questions.)
            None => (None, Some(pairing::refuse(&call))),
        };
        self.reply(answer);
        step
    }

    fn reply(&self, answer: Option<Message>) {
        if let Some(answer) = answer {
            let _ = self.channel.send(answer);
            self.channel.flush();
        }
    }

    fn paired(&mut self, end: Paired) {
        for (what, message) in self.pairing.take().iter().flat_map(|p| p.after(end)) {
            self.tell(Topics::BLUETOOTH, what, message);
        }
    }

    /// Tells BlueZ what the user says to its question.
    pub fn answer(&mut self, answer: &Answer) {
        let reply = self.pairing.as_mut().and_then(|p| p.answer(answer));
        self.reply(reply);
    }

    /// Gives up pairing, if a device is being paired.
    pub fn stop_pairing(&mut self) {
        for message in self.pairing.as_mut().map(Pairing::stop).into_iter().flatten() {
            self.reply(Some(message));
        }
        self.paired(Paired::Failed);
    }

    /// The topic an answer is about: done or not, what is shown of it may be
    /// what was hoped for.
    fn answered(&mut self, mut answer: Message) -> Topics {
        let told = answer.get_reply_serial().and_then(|serial| self.told.remove(&serial));
        let Some((topic, what)) = told else { return Topics::NONE };
        if let Err(e) = answer.as_result() {
            eprintln!("xiq: {what}: {}", e.message().unwrap_or("refused"));
        }
        topic
    }

    /// Asks, and waits for the answer.
    pub fn ask<T: ReadAll>(&self, message: Message) -> Result<T, dbus::Error> {
        self.channel.send_with_reply_and_block(message, PATIENCE)?.read_all()
    }

    /// Has something done without waiting for it, as connecting may take long.
    /// Its answer is news of `topic`. The number of what was sent, or `None`
    /// if it cannot even be asked for.
    pub fn tell(&mut self, topic: Topics, what: impl Into<String>, message: Message) -> Option<u32> {
        let what = what.into();
        let sent = self.channel.send(message);
        self.channel.flush();
        match sent {
            Ok(serial) => drop(self.told.insert(serial, (topic, what))),
            Err(()) => eprintln!("xiq: {what}: the system bus is gone"),
        }
        sent.ok()
    }

    /// Everything `service` has.
    pub fn objects(&self, service: &Service) -> Option<Objects> {
        let (all,) = self.ask(message(service.name, &service.root?.into(), OBJECTS, "GetManagedObjects")).ok()?;
        Some(all)
    }

    pub fn get<T: for<'a> dbus::arg::Get<'a> + Arg>(&self, name: &str, path: &Path<'static>, interface: &str, key: &str) -> Option<T> {
        let (value,): (Variant<T>,) = self.ask(message(name, path, PROPERTIES, "Get").append2(interface, key)).ok()?;
        Some(value.0)
    }
}

/// A call to a service, which is not started for it.
pub fn message(name: &str, path: &Path<'static>, interface: &str, member: &str) -> Message {
    let mut message = Message::method_call(&name.into(), path, &interface.into(), &member.into());
    message.set_auto_start(false);
    message
}

/// One that sets a property.
pub fn set<T: Append + Arg>(name: &str, path: &Path<'static>, interface: &str, key: &str, value: T) -> Message {
    message(name, path, PROPERTIES, "Set").append3(interface, key, Variant(value))
}
