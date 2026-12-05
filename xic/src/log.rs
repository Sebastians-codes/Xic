//! Logging to stderr, filtered by `XIC_LOG` (`off`, `error`, `warn`, `info`,
//! `debug`), the output of protocol tracing (`XIC_DEBUG=protocol`) and of the
//! frame trace (`XIC_DEBUG=frames`, `server/frame_trace.rs`). Owns the levels
//! and the line format; `wire::trace` formats the messages, and
//! `backend::log_writer` writes them off the loop once xic runs.

use std::fmt;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Off,
    Error,
    Warn,
    Info,
    Debug,
}

const NAMES: [(&str, Level); 5] = [
    ("off", Level::Off),
    ("error", Level::Error),
    ("warn", Level::Warn),
    ("info", Level::Info),
    ("debug", Level::Debug),
];

const DEFAULT: Level = Level::Info;

static MAX: AtomicU8 = AtomicU8::new(DEFAULT as u8);
static PROTOCOL: AtomicBool = AtomicBool::new(false);
static FRAMES: AtomicBool = AtomicBool::new(false);

impl Level {
    pub fn parse(text: &str) -> Option<Level> {
        let text = text.trim();
        NAMES
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(text))
            .map(|&(_, level)| level)
    }

    pub fn name(self) -> &'static str {
        NAMES[self as usize].0
    }

    /// Whether a message of this level passes the filter `max`.
    pub fn passes(self, max: Level) -> bool {
        self != Level::Off && self <= max
    }
}

/// The filter for a value of `XIC_LOG`; `Err` carries the default to use
/// when the value names no level.
pub fn level_from(value: Option<&str>) -> Result<Level, Level> {
    match value {
        None | Some("") => Ok(DEFAULT),
        Some(text) => Level::parse(text).ok_or(DEFAULT),
    }
}

/// Sets the filter from `XIC_LOG` and tracing from `XIC_DEBUG`. Call once at
/// startup.
pub fn init() {
    let debug = std::env::var_os("XIC_DEBUG").map(|v| v.to_string_lossy().into_owned());
    set_protocol_trace(wire::trace::requested(debug.as_deref()));
    set_frame_trace(asks(debug.as_deref(), "frames"));
    let value = std::env::var_os("XIC_LOG").map(|v| v.to_string_lossy().into_owned());
    match level_from(value.as_deref()) {
        Ok(level) => set_max(level),
        Err(level) => {
            set_max(level);
            crate::log!(
                Level::Warn,
                "XIC_LOG={:?} is not a level, using {}",
                value.unwrap_or_default(),
                level.name()
            );
        }
    }
}

pub fn set_max(level: Level) {
    MAX.store(level as u8, Ordering::Relaxed);
}

pub fn max() -> Level {
    NAMES[usize::from(MAX.load(Ordering::Relaxed))].1
}

pub fn enabled(level: Level) -> bool {
    level.passes(max())
}

pub fn set_protocol_trace(on: bool) {
    PROTOCOL.store(on, Ordering::Relaxed);
}

pub fn protocol_trace() -> bool {
    PROTOCOL.load(Ordering::Relaxed)
}

/// Whether the comma-separated words of `XIC_DEBUG` name `word`.
pub fn asks(value: Option<&str>, word: &str) -> bool {
    value.is_some_and(|v| v.split(',').any(|w| w.trim() == word))
}

pub fn set_frame_trace(on: bool) {
    FRAMES.store(on, Ordering::Relaxed);
}

/// Whether each picture and client commit is to be traced, for measuring
/// pacing from outside.
pub fn frame_trace() -> bool {
    FRAMES.load(Ordering::Relaxed)
}

/// Writes one line of the frame trace; callers check [`frame_trace`] first.
/// Like the protocol trace, `XIC_LOG` does not filter it.
pub fn frame(message: fmt::Arguments<'_>) {
    emit(Level::Debug, "frames", message);
}

/// Writes one protocol message when tracing is on. Asking for the trace is
/// enough: `XIC_LOG` does not filter it.
pub fn protocol(message: &wire::trace::Message<'_>) {
    if protocol_trace() {
        emit(Level::Debug, "protocol", format_args!("{message}"));
    }
}

pub fn write_line(
    out: &mut impl Write,
    level: Level,
    module: &str,
    message: fmt::Arguments<'_>,
) -> std::io::Result<()> {
    writeln!(out, "[{}] {module}: {message}", level.name())
}

/// Writes one record to stderr: queued for the log's writer thread once it
/// runs (`backend::log_writer`), at once before. Use the `log!` macro, which
/// checks the level before the arguments are evaluated.
pub fn emit(level: Level, module: &str, message: fmt::Arguments<'_>) {
    // A log line that cannot be written has nowhere else to be reported.
    let queued = crate::backend::log_writer::queue(|out| {
        let _ = write_line(out, level, module, message);
    });
    if !queued {
        let _ = write_line(&mut std::io::stderr().lock(), level, module, message);
    }
}

/// `log!(Level::Info, "format", args...)`
#[macro_export]
macro_rules! log {
    ($level:expr, $($arg:tt)+) => {{
        let level = $level;
        if $crate::log::enabled(level) {
            $crate::log::emit(level, module_path!(), format_args!($($arg)+));
        }
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_every_level_name_in_any_case() {
        for (name, level) in NAMES {
            assert_eq!(Level::parse(name), Some(level));
            assert_eq!(Level::parse(&name.to_uppercase()), Some(level));
            assert_eq!(level.name(), name);
        }
        assert_eq!(Level::parse(" debug\n"), Some(Level::Debug));
    }

    #[test]
    fn rejects_unknown_level_names() {
        for text in ["verbose", "3", "inf", "info,debug"] {
            assert_eq!(Level::parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn unset_and_empty_use_the_default() {
        assert_eq!(level_from(None), Ok(Level::Info));
        assert_eq!(level_from(Some("")), Ok(Level::Info));
        assert_eq!(level_from(Some("error")), Ok(Level::Error));
        assert_eq!(level_from(Some("nonsense")), Err(Level::Info));
    }

    #[test]
    fn filter_passes_levels_up_to_the_maximum() {
        assert!(Level::Error.passes(Level::Warn));
        assert!(Level::Warn.passes(Level::Warn));
        assert!(!Level::Info.passes(Level::Warn));
        assert!(!Level::Error.passes(Level::Off));
        assert!(!Level::Off.passes(Level::Debug));
    }

    // The only test that touches the global filter, so tests stay independent.
    #[test]
    fn disabled_records_do_not_evaluate_their_arguments() {
        set_max(Level::Warn);
        assert_eq!(max(), Level::Warn);
        let mut evaluated = 0;
        crate::log!(Level::Debug, "{}", {
            evaluated += 1;
            evaluated
        });
        assert_eq!(evaluated, 0);
        assert!(enabled(Level::Error));
        set_max(DEFAULT);
    }

    #[test]
    fn protocol_trace_is_off_until_asked_for() {
        assert!(!protocol_trace());
        set_protocol_trace(true);
        assert!(protocol_trace());
        set_protocol_trace(false);
    }

    #[test]
    fn accepts_a_debug_word_among_others() {
        assert!(asks(Some("protocol, frames"), "frames"));
        assert!(asks(Some("frames"), "frames"));
    }

    #[test]
    fn rejects_a_debug_word_not_named_whole() {
        assert!(!asks(None, "frames"));
        assert!(!asks(Some("protocol"), "frames"));
        assert!(!asks(Some("framesx,frame"), "frames"));
    }

    #[test]
    fn frame_trace_is_off_until_asked_for() {
        assert!(!frame_trace());
    }

    #[test]
    fn line_has_level_module_and_message() {
        let mut out = Vec::new();
        write_line(
            &mut out,
            Level::Warn,
            "xic::server",
            format_args!("x={}", 4),
        )
        .unwrap();
        assert_eq!(out, b"[warn] xic::server: x=4\n");
    }
}
