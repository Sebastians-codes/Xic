//! A Bluetooth device being paired: BlueZ asks us, as its agent, for or about
//! the code that shows it is the device meant and nobody in between.

use dbus::message::MessageType;
use dbus::{Message, Path};

use super::bluetooth::{ADAPTER, DEVICE, NAME};
use super::bus::{message, set};

/// What BlueZ calls. (The system bus lets nobody but root do so.)
const AGENT: &str = "org.bluez.Agent1";
const AT: &str = "/xiq/agent";
const MANAGER: &str = "org.bluez.AgentManager1";
const REFUSED: &str = "org.bluez.Error.Rejected";

/// The code of a device that is being paired, and what is to be done with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Code {
    /// The device shows one too: it is the right one if they are the same.
    Compare(String),
    /// To be typed on the device, and how much of it is.
    Type { code: String, typed: usize },
    /// The device shows it, or its manual does: to be typed here. Newer ones
    /// have six digits, old ones up to 16 characters.
    Enter { digits: bool },
}

impl Code {
    /// Whether `typed` can be what is to be entered.
    pub fn takes(&self, typed: &str) -> bool {
        match self {
            Code::Enter { digits: true } => typed.len() == 6 && typed.bytes().all(|b| b.is_ascii_digit()),
            Code::Enter { digits: false } => (1..=16).contains(&typed.len()),
            Code::Compare(_) | Code::Type { .. } => false,
        }
    }
}

/// What the user says to a code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// It is the same.
    Same,
    /// This is it.
    Entered(String),
    /// It is another, or they want no more of it.
    No,
}

/// How pairing ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paired {
    Yes,
    /// The code was wrong, or the device wants nothing of us.
    Refused,
    /// It is out of reach, or not waiting to be paired.
    NoAnswer,
    Failed,
}

/// What came of a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Asks(Code),
    /// What was asked is settled.
    AsksNothing,
    Ended(Paired),
}

pub struct Pairing {
    adapter: Path<'static>,
    device: Path<'static>,
    /// The number of the message that asked for it.
    asked: u32,
    /// The adapter was made to keep what it pairs, and is not to for good.
    lent: bool,
    /// BlueZ's question that waits for the user.
    open: Option<Message>,
}

/// Has BlueZ ask us about whatever we pair.
pub fn register() -> Message {
    message(NAME, &"/org/bluez".into(), MANAGER, "RegisterAgent").append2(Path::from(AT), "KeyboardDisplay")
}

/// Whether BlueZ calls us with it. Then it is to have an answer: until one
/// comes it asks nothing else.
pub fn is_call(said: &Message) -> bool {
    said.msg_type() == MessageType::MethodCall && said.interface().is_some_and(|i| &*i == AGENT)
}

pub fn refuse(call: &Message) -> Message {
    call.error(&REFUSED.into(), c"not wanted")
}

fn six(code: u32) -> String {
    format!("{code:06}")
}

impl Pairing {
    pub fn new(adapter: Path<'static>, device: Path<'static>, asked: u32, lent: bool) -> Self {
        Self { adapter, device, asked, lent, open: None }
    }

    /// How it ended, if this is the answer to what asked for it.
    pub fn ends(&self, said: &mut Message) -> Option<Paired> {
        (said.get_reply_serial() == Some(self.asked)).then(|| ended(said))
    }

    /// Takes in a call of BlueZ's: what it means, and the answer to it if that
    /// is not the user's to give.
    pub fn called(&mut self, said: Message) -> (Option<Step>, Option<Message>) {
        let member = said.member().map(|m| m.to_string()).unwrap_or_default();
        if member == "Cancel" || member == "Release" {
            self.open = None;
            return (Some(Step::AsksNothing), Some(said.method_return()));
        }
        // Others may try to pair with us meanwhile: nobody asked for that.
        if said.read1::<Path>().ok().as_ref() != Some(&self.device) {
            return (None, Some(refuse(&said)));
        }
        let shown = |code| (Some(Step::Asks(code)), Some(said.method_return()));
        let asks = match member.as_str() {
            "DisplayPinCode" => match said.read2::<Path, String>() {
                Ok((_, code)) => return shown(Code::Type { code, typed: 0 }),
                Err(_) => None,
            },
            "DisplayPasskey" => match said.read3::<Path, u32, u16>() {
                Ok((_, code, typed)) => return shown(Code::Type { code: six(code), typed: typed.into() }),
                Err(_) => None,
            },
            "RequestConfirmation" => said.read2::<Path, u32>().ok().map(|(_, code)| Code::Compare(six(code))),
            "RequestPasskey" => Some(Code::Enter { digits: true }),
            "RequestPinCode" => Some(Code::Enter { digits: false }),
            // It has no code, and is the one the user chose.
            "RequestAuthorization" | "AuthorizeService" => return (None, Some(said.method_return())),
            _ => None,
        };
        let Some(code) = asks else { return (None, Some(refuse(&said))) };
        // (The call itself: a copy of it has no number to answer to.)
        self.open = Some(said);
        (Some(Step::Asks(code)), None)
    }

    /// The user's answer to what BlueZ asked, if it still does.
    pub fn answer(&mut self, answer: &Answer) -> Option<Message> {
        let call = self.open.take()?;
        let entered = |code: &str| match &*call.member()? {
            "RequestPasskey" => Some(call.method_return().append1(code.parse::<u32>().ok()?)),
            "RequestPinCode" => Some(call.method_return().append1(code)),
            _ => None,
        };
        let good = match answer {
            Answer::Same if call.member().is_some_and(|m| &*m == "RequestConfirmation") => Some(call.method_return()),
            Answer::Entered(code) => entered(code),
            Answer::Same | Answer::No => None,
        };
        Some(good.unwrap_or_else(|| refuse(&call)))
    }

    /// Has BlueZ stop: a question is refused, whatever else goes on ends.
    pub fn stop(&mut self) -> Vec<Message> {
        self.answer(&Answer::No).into_iter().chain([message(NAME, &self.device, DEVICE, "CancelPairing")]).collect()
    }

    /// What is left to be done after it ended, and what to call it. A paired
    /// device may connect by itself from now on, as it does when switched on.
    pub fn after(&self, end: Paired) -> Vec<(&'static str, Message)> {
        let mut todo = Vec::new();
        if end == Paired::Yes {
            todo.push(("trusting the new device", set(NAME, &self.device, DEVICE, "Trusted", true)));
            todo.push(("connecting the new device", message(NAME, &self.device, DEVICE, "Connect")));
        }
        todo.push(("no more pairing", message(NAME, &"/org/bluez".into(), MANAGER, "UnregisterAgent").append1(Path::from(AT))));
        if self.lent {
            todo.push(("no more pairing", set(NAME, &self.adapter, ADAPTER, "Pairable", false)));
        }
        todo
    }
}

fn ended(answer: &mut Message) -> Paired {
    let Err(why) = answer.as_result() else { return Paired::Yes };
    match why.name().and_then(|n| n.strip_prefix("org.bluez.Error.")) {
        Some("AlreadyExists") => Paired::Yes,
        Some("AuthenticationFailed" | "AuthenticationRejected") => Paired::Refused,
        Some("AuthenticationTimeout" | "ConnectionAttemptFailed") => Paired::NoAnswer,
        _ => Paired::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHONE: &str = "/org/bluez/hci0/dev_44_44";

    fn begun() -> Pairing {
        Pairing::new("/org/bluez/hci0".into(), PHONE.into(), 7, true)
    }

    fn call(member: &str) -> Message {
        let mut call = Message::new_method_call(":1.9", AT, AGENT, member).unwrap();
        call.set_serial(40);
        call
    }

    fn about(member: &str, device: &str) -> Message {
        call(member).append1(Path::from(device.to_string()))
    }

    fn refused(answer: Option<Message>) -> bool {
        answer.unwrap().msg_type() == MessageType::Error
    }

    #[test]
    fn what_bluez_asks_waits_for_the_user_and_what_it_shows_does_not() {
        let mut p = begun();
        let mut hears = |said: Message| {
            let (step, answer) = p.called(said);
            let Some(Step::Asks(code)) = step else { panic!("{step:?}") };
            (code, answer.is_none())
        };
        let compare = about("RequestConfirmation", PHONE).append1(4_213u32);
        assert_eq!(hears(compare), (Code::Compare("004213".into()), true));
        assert_eq!(hears(about("RequestPasskey", PHONE)), (Code::Enter { digits: true }, true));
        assert_eq!(hears(about("RequestPinCode", PHONE)), (Code::Enter { digits: false }, true));
        let shown = about("DisplayPasskey", PHONE).append2(4_213u32, 2u16);
        assert_eq!(hears(shown), (Code::Type { code: "004213".into(), typed: 2 }, false));
        assert_eq!(hears(about("DisplayPinCode", PHONE).append1("0042")), (Code::Type { code: "0042".into(), typed: 0 }, false));
    }

    #[test]
    fn accepts_what_the_user_says_to_the_code() {
        let mut p = begun();
        let mut says = |member: &str, answer: Answer| {
            p.called(about(member, PHONE).append1(4_213u32));
            let said = p.answer(&answer).unwrap();
            assert_eq!(said.get_reply_serial(), Some(40), "to that very call");
            said
        };
        assert_eq!(says("RequestConfirmation", Answer::Same).msg_type(), MessageType::MethodReturn);
        assert_eq!(says("RequestPasskey", Answer::Entered("004213".into())).read1::<u32>().unwrap(), 4213);
        assert_eq!(says("RequestPinCode", Answer::Entered("0000".into())).read1::<&str>().unwrap(), "0000");
        assert!(p.answer(&Answer::Same).is_none(), "it asks nothing any more");
    }

    #[test]
    fn rejects_a_code_that_is_another_and_an_answer_to_something_else() {
        let mut p = begun();
        for (member, answer) in [
            ("RequestConfirmation", Answer::No),
            ("RequestConfirmation", Answer::Entered("004213".into())),
            ("RequestPasskey", Answer::Same),
            ("RequestPasskey", Answer::Entered("no number".into())),
        ] {
            p.called(about(member, PHONE).append1(4_213u32));
            assert!(refused(p.answer(&answer)), "{member} {answer:?}");
        }
    }

    /// While the adapter takes pairings, anyone near can ask for one.
    #[test]
    fn rejects_every_device_but_the_one_that_was_chosen() {
        let mut p = begun();
        for member in ["RequestConfirmation", "RequestAuthorization", "AuthorizeService", "RequestPinCode", "DisplayPasskey"] {
            let (step, answer) = p.called(about(member, "/org/bluez/hci0/dev_66_66"));
            assert!(step.is_none() && refused(answer), "{member}");
        }
        assert!(refused(p.called(call("RequestConfirmation")).1), "or about none");
        assert!(refused(p.called(about("SomethingNew", PHONE)).1));
        assert_eq!(p.called(about("RequestAuthorization", PHONE)).1.unwrap().msg_type(), MessageType::MethodReturn);
        assert!(p.open.is_none());
    }

    #[test]
    fn a_question_that_is_settled_takes_no_answer() {
        let mut p = begun();
        p.called(about("RequestPasskey", PHONE));
        let (step, answer) = p.called(call("Cancel"));
        assert_eq!((step, answer.is_some()), (Some(Step::AsksNothing), true));
        assert!(p.answer(&Answer::Entered("123456".into())).is_none());
    }

    #[test]
    fn how_it_ended_is_told_from_the_answer() {
        let mut pair = Message::new_method_call("org.bluez", PHONE, DEVICE, "Pair").unwrap();
        pair.set_serial(7);
        let error = |name: &str| pair.error(&format!("org.bluez.Error.{name}").into(), c"");
        let ends = |mut said: Message| begun().ends(&mut said);
        assert_eq!(ends(pair.method_return()), Some(Paired::Yes));
        for (name, end) in [
            ("AlreadyExists", Paired::Yes),
            ("AuthenticationFailed", Paired::Refused),
            ("AuthenticationRejected", Paired::Refused),
            ("ConnectionAttemptFailed", Paired::NoAnswer),
            ("AuthenticationTimeout", Paired::NoAnswer),
            ("AuthenticationCanceled", Paired::Failed),
        ] {
            assert_eq!(ends(error(name)), Some(end), "{name}");
        }
        pair.set_serial(8);
        assert_eq!(ends(pair.method_return()), None, "the answer to something else");
    }

    #[test]
    fn a_code_is_entered_whole() {
        let (new, old) = (Code::Enter { digits: true }, Code::Enter { digits: false });
        assert!(new.takes("004213") && old.takes("0000") && old.takes("a"));
        assert!(!new.takes("4213") && !new.takes("00421x") && !old.takes("") && !old.takes("12345678901234567"));
        assert!(!Code::Compare("004213".into()).takes("004213"));
    }
}
