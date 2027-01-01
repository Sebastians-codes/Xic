//! The command line. It parses only; `main.rs` acts.

use std::path::PathBuf;

use crate::backend::clip::{Wanted, alone, record};
use crate::backend::shot::Cut;
use crate::control::Request;

/// The most demo windows asked for at once.
pub const MAX_DEMO: u32 = 100;

pub const USAGE: &str =
    "usage: xic [--demo N]                 run in a window inside the current Wayland session;
                                      on a terminal with none, as --backend tty
       xic --backend nested [--demo N]
       xic --backend tty              on this virtual terminal, showing on the
                                      machine's display (scripts/tty-run.sh)
       xic --backend tty --probe      list its graphics cards, monitors and
                                      input devices
       xic portal                     answer programs that want to share the
                                      screen (xic starts this itself)
       xic shot ...                   save a screenshot and put it on the
                                      clipboard (xic starts this itself)
       xic copies                     remember what is copied, for the program
                                      copies to show (xic starts this itself)
       xic clip ...                   keep a game's last seconds, to be saved
                                      (xic starts this itself)
       xic record ...                 record a screen, a window or an area until
                                      told to end (xic starts this itself)
       xic sound ...                  keep the last seconds of all sound, or
                                      record it (xic starts this itself)
       xic vt-restore                 give this terminal back to the console
       xic replay FILE [--dump] [--until N]
                                      run a recording again, headless
       xic --version                  the version of the sources it was built from
       xic dump                       print a running xic's state
       xic windows                    list its windows' app ids and titles, the
                                      monitor, process and number of each, and
                                      the rules that matched them
       xic frames                     list its games and when their newest
                                      frames were shown, in microseconds:
                                      each one's wait for it, and xN if the
                                      game drew N for it
       xic set [KEY VALUE]            change a setting of a running xic until
                                      it ends; alone, list the settings
       xic set scale [CONNECTOR] N    scale one monitor, or all without one
       xic trace SECONDS WHAT         have a running xic write frames or latency
                                      to its log for a while
       xic reopen [skip]              open the windows a start that failed did
                                      not, or open none at the next start
XIC_RECORD=FILE records every input of a run.";

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    /// Ask a running xic something over its control socket.
    Ask(Request),
    /// Run nested, with this many built-in coloured windows; `chosen` if the
    /// command line named that backend.
    Run { demo: u32, chosen: bool },
    /// Say the version.
    Version,
    /// Run on this virtual terminal; `probe` to only list what is there.
    Tty { probe: bool },
    /// Answer for screen sharing, beside a running xic.
    Portal,
    /// Save the screenshot on standard input, and offer it to paste.
    Shot(Cut),
    /// Remember what is copied, beside a running xic.
    Copies,
    /// Keep a game's last seconds.
    Clip(Wanted),
    /// Record until the input is closed.
    Record(record::Wanted),
    /// The same of sound alone, or keep its last seconds.
    Sound(alone::Wanted),
    /// Give the terminal back to the console, for an xic that could not.
    RestoreTerminal,
    Replay {
        file: PathBuf,
        /// Print the state at the end.
        dump: bool,
        /// Stop after this many records.
        until: Option<usize>,
    },
}

/// Parses the arguments after the program name.
pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    let (mut demo, mut chosen) = (0, false);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--demo" => demo = demo_count(args.next())?,
            "--backend" => match args.next().as_deref() {
                Some("nested") => chosen = true,
                Some("tty") if demo == 0 && !chosen => return tty(args),
                _ => return Err("--backend takes nested or tty".to_owned()),
            },
            "--version" if demo == 0 && !chosen => return alone_as(args, Command::Version),
            "portal" if demo == 0 && !chosen => return alone_as(args, Command::Portal),
            "copies" if demo == 0 && !chosen => return alone_as(args, Command::Copies),
            "shot" if demo == 0 && !chosen => {
                let args: Vec<_> = args.collect();
                return Cut::parse(&args).map(Command::Shot);
            }
            "clip" if demo == 0 && !chosen => {
                let args: Vec<_> = args.collect();
                return Wanted::parse(&args).map(Command::Clip);
            }
            "record" if demo == 0 && !chosen => {
                let args: Vec<_> = args.collect();
                return record::Wanted::parse(&args).map(Command::Record);
            }
            "sound" if demo == 0 && !chosen => {
                let args: Vec<_> = args.collect();
                return alone::Wanted::parse(&args).map(Command::Sound);
            }
            "vt-restore" if demo == 0 && !chosen => {
                return alone_as(args, Command::RestoreTerminal);
            }
            "replay" if demo == 0 => return replay(args),
            "dump" if demo == 0 => return alone(args, Request::Dump),
            "windows" if demo == 0 => return alone(args, Request::Windows),
            "frames" if demo == 0 => return alone(args, Request::Frames),
            "reopen" if demo == 0 => return reopen(args),
            "set" if demo == 0 => return set(args),
            "trace" if demo == 0 => return trace(args),
            _ => return Err(format!("unknown argument {arg:?}")),
        }
    }
    Ok(Command::Run { demo, chosen })
}

fn tty(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    match (args.next().as_deref(), args.next()) {
        (None, _) => Ok(Command::Tty { probe: false }),
        (Some("--probe"), None) => Ok(Command::Tty { probe: true }),
        (more, _) => Err(format!("unknown argument {:?}", more.unwrap_or(""))),
    }
}

/// `request`, if nothing follows.
fn alone(args: impl Iterator<Item = String>, request: Request) -> Result<Command, String> {
    alone_as(args, Command::Ask(request))
}

fn trace(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    let mut word = || args.next().unwrap_or_default();
    let request = Request::trace(&word(), &word())?;
    alone(args, request)
}

/// `command`, if nothing follows.
fn alone_as(mut args: impl Iterator<Item = String>, command: Command) -> Result<Command, String> {
    match args.next() {
        Some(more) => Err(format!("unknown argument {more:?}")),
        None => Ok(command),
    }
}

fn reopen(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    match args.next().as_deref() {
        None => Ok(Command::Ask(Request::Reopen)),
        Some("skip") => alone(args, Request::ReopenSkip),
        Some(more) => Err(format!("reopen takes skip or nothing, not {more:?}")),
    }
}

fn set(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    let Some(key) = args.next() else {
        return Ok(Command::Ask(Request::List));
    };
    let value = args.next();
    let mut value = value.ok_or_else(|| format!("set {key} needs a value"))?;
    // A scale may name the connector it is of, ahead of it.
    if key == "scale"
        && let Some(of) = args.next()
    {
        value = format!("{value} {of}");
    }
    let request = Request::Set { key, value };
    if request.line().is_none() {
        return Err("a setting's name and value are a word and a line".to_owned());
    }
    alone(args, request)
}

fn demo_count(value: Option<String>) -> Result<u32, String> {
    let value = value.ok_or("--demo needs a number")?;
    match value.parse() {
        Ok(count) if count <= MAX_DEMO => Ok(count),
        _ => Err(format!("--demo takes 0 to {MAX_DEMO}, not {value:?}")),
    }
}

fn replay(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    let file = args.next().filter(|f| !f.starts_with("--"));
    let file = PathBuf::from(file.ok_or("replay needs a file")?);
    let (mut dump, mut until) = (false, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dump" => dump = true,
            "--until" => {
                let value = args.next().ok_or("--until needs a number")?;
                let steps = value.parse();
                until = Some(steps.map_err(|_| format!("--until takes a number, not {value:?}"))?);
            }
            _ => return Err(format!("unknown argument {arg:?}")),
        }
    }
    Ok(Command::Replay { file, dump, until })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Result<Command, String> {
        parse(args.iter().map(|a| (*a).to_owned()))
    }

    #[test]
    fn accepts_nothing_and_a_demo_count() {
        let run = |demo| {
            Ok(Command::Run {
                demo,
                chosen: false,
            })
        };
        assert_eq!(parsed(&[]), run(0));
        assert_eq!(parsed(&["--demo", "5"]), run(5));
        assert_eq!(parsed(&["--demo", "100"]), run(100));
    }

    #[test]
    fn accepts_reopen_and_skip_and_nothing_more() {
        let ask = |request| Ok(Command::Ask(request));
        assert_eq!(parsed(&["reopen"]), ask(Request::Reopen));
        assert_eq!(parsed(&["reopen", "skip"]), ask(Request::ReopenSkip));
        assert!(parsed(&["reopen", "all"]).is_err());
        assert!(parsed(&["reopen", "skip", "it"]).is_err());
    }

    #[test]
    fn accepts_a_backend_by_name_and_the_terminals_probe() {
        let nested = Ok(Command::Run {
            demo: 2,
            chosen: true,
        });
        assert_eq!(parsed(&["--backend", "nested", "--demo", "2"]), nested);
        let tty = |probe| Ok(Command::Tty { probe });
        assert_eq!(parsed(&["--backend", "tty"]), tty(false));
        assert_eq!(parsed(&["--backend", "tty", "--probe"]), tty(true));
        assert_eq!(parsed(&["portal"]), Ok(Command::Portal));
        assert!(parsed(&["portal", "now"]).is_err());
    }

    #[test]
    fn accepts_a_screenshot_with_its_size_and_rejects_one_without() {
        let args = ["shot", "40", "30", "10", "0", "30", "30", "clear"];
        assert!(matches!(parsed(&args), Ok(Command::Shot(_))));
        assert!(parsed(&["shot"]).is_err());
    }

    #[test]
    fn accepts_a_replay_with_its_options() {
        let replay = |dump, until| {
            Ok(Command::Replay {
                file: "a.xicrec".into(),
                dump,
                until,
            })
        };
        assert_eq!(parsed(&["replay", "a.xicrec"]), replay(false, None));
        let all = ["replay", "a.xicrec", "--until", "7", "--dump"];
        assert_eq!(parsed(&all), replay(true, Some(7)));
    }

    #[test]
    fn accepts_what_a_running_xic_can_be_asked() {
        let ask = |request| Ok(Command::Ask(request));
        assert_eq!(parsed(&["dump"]), ask(Request::Dump));
        assert_eq!(parsed(&["set"]), ask(Request::List));
        let set = Request::Set {
            key: "gaps".into(),
            value: "-1".into(),
        };
        assert_eq!(parsed(&["set", "gaps", "-1"]), ask(set));
        let of = Request::Set {
            key: "scale".into(),
            value: "eDP-2 1.5".into(),
        };
        assert_eq!(parsed(&["set", "scale", "eDP-2", "1.5"]), ask(of));
        let trace = Request::trace("20", "frames").unwrap();
        assert_eq!(parsed(&["trace", "20", "frames"]), ask(trace));
    }

    #[test]
    fn accepts_a_question_for_the_version() {
        assert_eq!(parsed(&["--version"]), Ok(Command::Version));
    }

    #[test]
    fn rejects_unknown_arguments_and_bad_values() {
        for args in [
            &["dump", "all"][..],
            &["set", "gaps"],
            &["set", "gaps", "1", "2"],
            &["set", "scale", "eDP-2", "1.5", "2"],
            &["set", "gaps", ""],
            &["trace"],
            &["trace", "20"],
            &["trace", "20", "keys"],
            &["trace", "20", "frames", "x"],
            &["--demo", "2", "dump"],
            &["--dmo", "5"],
            &["5"],
            &["--demo"],
            &["--demo", "-1"],
            &["--demo", "101"],
            &["--demo", "many"],
            &["replay"],
            &["replay", "--dump"],
            &["replay", "f", "--until"],
            &["replay", "f", "--until", "x"],
            &["replay", "f", "g"],
            &["--demo", "2", "replay", "f"],
            &["--backend"],
            &["--backend", "drm"],
            &["--backend", "tty", "--demo", "2"],
            &["--backend", "tty", "--probe", "x"],
            &["--demo", "2", "--backend", "tty"],
            &["--probe"],
            &["--version", "x"],
            &["--demo", "2", "--version"],
        ] {
            assert!(parsed(args).is_err(), "{args:?}");
        }
    }
}
