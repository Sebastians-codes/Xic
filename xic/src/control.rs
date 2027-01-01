//! What `xic dump`, `windows`, `frames`, `set`, `trace` and `reopen` say to a
//! running xic over its control socket, and hear back. One request, a line, per connection; one reply, then
//! the connection ends. Pure: text in, text out.

/// The longest request line read.
pub const MOST_REQUEST: usize = 4096;

/// The longest trace, in seconds: one asked for and forgotten must not fill
/// the disk.
pub const MOST_TRACE: u32 = 60;

/// What can be traced for a while.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trace {
    /// As `XIC_DEBUG=frames`.
    Frames,
    /// As `XIC_DEBUG=latency`.
    Latency,
}

impl Trace {
    pub fn name(self) -> &'static str {
        match self {
            Trace::Frames => "frames",
            Trace::Latency => "latency",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        let all = [Trace::Frames, Trace::Latency];
        all.into_iter().find(|what| what.name() == text)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// The state as text.
    Dump,
    /// The open windows, and the rules that matched each.
    Windows,
    /// The games, and when their newest frames were shown.
    Frames,
    /// The settings and what they are.
    List,
    Set {
        key: String,
        value: String,
    },
    /// To trace something into the log for so many seconds.
    Trace {
        seconds: u32,
        what: Trace,
    },
    /// To open the windows an earlier start did not.
    Reopen,
    /// To open none at the next start.
    ReopenSkip,
}

impl Request {
    /// The trace two words ask for.
    pub fn trace(seconds: &str, what: &str) -> Result<Self, String> {
        let some = seconds.parse().ok();
        let some = some.filter(|s| (1..=MOST_TRACE).contains(s));
        match (some, Trace::parse(what)) {
            (Some(seconds), Some(what)) => Ok(Request::Trace { seconds, what }),
            _ => Err(format!(
                "trace takes seconds, 1 to {MOST_TRACE}, and frames or latency"
            )),
        }
    }

    /// The line that asks for this, its newline included; `None` if the key or
    /// the value cannot be said on one line.
    pub fn line(&self) -> Option<String> {
        let line = match self {
            Request::Dump => "dump".to_owned(),
            Request::Windows => "windows".to_owned(),
            Request::Frames => "frames".to_owned(),
            Request::List => "set".to_owned(),
            Request::Reopen => "reopen".to_owned(),
            Request::ReopenSkip => "reopen skip".to_owned(),
            Request::Set { key, value } => {
                if key.is_empty() || key.contains(' ') || value.trim().is_empty() {
                    return None;
                }
                format!("set {key} {value}")
            }
            Request::Trace { seconds, what } => format!("trace {seconds} {}", what.name()),
        };
        let fits = line.len() < MOST_REQUEST && !line.contains('\n');
        fits.then(|| line + "\n")
    }

    /// What a line, without its newline, asks for.
    pub fn parse(line: &str) -> Result<Self, String> {
        let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
        match (verb, rest.split_once(' ')) {
            ("dump", None) if rest.is_empty() => Ok(Request::Dump),
            ("windows", None) if rest.is_empty() => Ok(Request::Windows),
            ("frames", None) if rest.is_empty() => Ok(Request::Frames),
            ("reopen", None) if rest.is_empty() => Ok(Request::Reopen),
            ("reopen", None) if rest == "skip" => Ok(Request::ReopenSkip),
            ("set", None) if rest.is_empty() => Ok(Request::List),
            ("set", Some((key, value))) => Ok(Request::Set {
                key: key.to_owned(),
                value: value.trim().to_owned(),
            }),
            ("set", None) => Err(format!("{rest} needs a value")),
            ("trace", Some((seconds, what))) => Request::trace(seconds, what),
            _ => {
                Err("only dump, windows, frames, set, trace and reopen are offered here".to_owned())
            }
        }
    }
}

/// The reply as bytes: `ok LENGTH` and the text, or `no` and why.
pub fn reply(answer: &Result<String, String>) -> Vec<u8> {
    match answer {
        Ok(text) => format!("ok {}\n{text}", text.len()),
        Err(why) => format!("no {}\n", why.replace('\n', " ")),
    }
    .into_bytes()
}

/// What a whole reply said.
pub fn answer(reply: &[u8]) -> Result<String, String> {
    let text = str::from_utf8(reply).ok();
    let split = text.and_then(|t| t.split_once('\n'));
    match split.and_then(|(first, rest)| Some((first.split_once(' ')?, rest))) {
        Some((("ok", length), rest)) if length.parse() == Ok(rest.len()) => Ok(rest.to_owned()),
        Some((("no", first), _)) => {
            let why = split.map_or(first, |(line, _)| &line[3..]);
            Err(why.to_owned())
        }
        _ => Err("xic ended the connection without a whole answer".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(key: &str, value: &str) -> Request {
        Request::Set {
            key: key.into(),
            value: value.into(),
        }
    }

    #[test]
    fn accepts_the_requests_it_makes() {
        let trace = Request::Trace {
            seconds: MOST_TRACE,
            what: Trace::Latency,
        };
        let set = set("presets", "0.5, 1");
        let reopen = [Request::Reopen, Request::ReopenSkip];
        let others = [Request::Dump, Request::Frames, Request::List, set, trace];
        for request in others.into_iter().chain(reopen) {
            let line = request.line().unwrap();
            assert_eq!(Request::parse(line.trim_end_matches('\n')), Ok(request));
        }
    }

    #[test]
    fn rejects_anything_else() {
        for line in [
            "",
            "quit",
            "dump all",
            "frames 5",
            "reopen now",
            "reopen skip it",
            "set gaps",
            "lock now please",
            "Dump",
            "trace",
            "trace 5",
            "trace 0 frames",
            "trace 61 frames",
            "trace -1 frames",
            "trace 5 protocol",
            "trace 5 frames now",
        ] {
            assert!(Request::parse(line).is_err(), "{line:?}");
        }
        assert_eq!(set("gaps", "1\nset gaps 2").line(), None);
        assert_eq!(set("a b", "1").line(), None);
        assert_eq!(set("gaps", " ").line(), None);
        assert_eq!(set("gaps", &"1".repeat(MOST_REQUEST)).line(), None);
    }

    #[test]
    fn an_answer_comes_through_whole_or_not_at_all() {
        for said in [
            Ok("a\nb\n".to_owned()),
            Ok(String::new()),
            Err("no such".to_owned()),
        ] {
            assert_eq!(answer(&reply(&said)), said);
        }
        let cut = reply(&Ok("abcdef".to_owned()));
        for length in 0..cut.len() {
            let heard = answer(&cut[..length]).unwrap_err();
            assert!(
                heard.contains("without a whole answer"),
                "{length}: {heard}"
            );
        }
    }
}
