//! What the window of a program is called. The desktop knows by it which window the program is in,
//! where a terminal is one process with many.

use std::io::{self, Write};

/// The window is called so for as long as this is there; then it has its own name again, where the
/// terminal keeps one.
pub struct Title(&'static str);

impl Title {
    /// To be had before the terminal is taken, so that it goes after that.
    pub fn new(name: &'static str) -> io::Result<Self> {
        say(&format!("\x1b[22;2t\x1b]2;{name}\x1b\\"))?;
        Ok(Self(name))
    }

    pub fn name(&self) -> &'static str {
        self.0
    }
}

impl Drop for Title {
    fn drop(&mut self) {
        // a terminal that is gone needs no name
        let _ = say("\x1b[23;2t");
    }
}

fn say(words: &str) -> io::Result<()> {
    let mut out = io::stdout();
    out.write_all(words.as_bytes())?;
    out.flush()
}
