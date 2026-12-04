//! The command line. It parses only; `main.rs` acts.

/// The most demo windows asked for at once.
pub const MAX_DEMO: u32 = 100;

pub const USAGE: &str =
    "usage: xic [--demo N]   (runs in a window inside the current Wayland session)";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Built-in coloured windows to start with.
    pub demo: u32,
}

/// Parses the arguments after the program name.
pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        if arg != "--demo" {
            return Err(format!("unknown argument {arg:?}"));
        }
        let value = args.next().ok_or("--demo needs a number")?;
        options.demo = match value.parse() {
            Ok(count) if count <= MAX_DEMO => count,
            _ => return Err(format!("--demo takes 0 to {MAX_DEMO}, not {value:?}")),
        };
    }
    Ok(options)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Result<Options, String> {
        parse(args.iter().map(|a| (*a).to_owned()))
    }

    #[test]
    fn accepts_nothing_and_a_demo_count() {
        assert_eq!(parsed(&[]), Ok(Options { demo: 0 }));
        assert_eq!(parsed(&["--demo", "5"]), Ok(Options { demo: 5 }));
        assert_eq!(parsed(&["--demo", "100"]), Ok(Options { demo: 100 }));
    }

    #[test]
    fn rejects_unknown_arguments_and_bad_counts() {
        for args in [
            &["--dmo", "5"][..],
            &["5"],
            &["--demo"],
            &["--demo", "-1"],
            &["--demo", "101"],
            &["--demo", "many"],
        ] {
            assert!(parsed(args).is_err(), "{args:?}");
        }
    }
}
