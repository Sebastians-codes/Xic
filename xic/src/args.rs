//! The command line. It parses only; `main.rs` acts.

use std::path::PathBuf;

/// The most demo windows asked for at once.
pub const MAX_DEMO: u32 = 100;

pub const USAGE: &str =
    "usage: xic [--demo N]                 run in a window inside the current Wayland session
       xic replay FILE [--dump] [--until N]
                                      run a recording again, headless
XIC_RECORD=FILE records every input of a run.";

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    /// Run nested, with this many built-in coloured windows.
    Run { demo: u32 },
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
    let mut demo = 0;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--demo" => demo = demo_count(args.next())?,
            "replay" if demo == 0 => return replay(args),
            _ => return Err(format!("unknown argument {arg:?}")),
        }
    }
    Ok(Command::Run { demo })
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
        assert_eq!(parsed(&[]), Ok(Command::Run { demo: 0 }));
        assert_eq!(parsed(&["--demo", "5"]), Ok(Command::Run { demo: 5 }));
        assert_eq!(parsed(&["--demo", "100"]), Ok(Command::Run { demo: 100 }));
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
    fn rejects_unknown_arguments_and_bad_values() {
        for args in [
            &["--dmo", "5"][..],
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
        ] {
            assert!(parsed(args).is_err(), "{args:?}");
        }
    }
}
