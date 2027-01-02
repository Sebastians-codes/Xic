//! What tests of several parts need.

use std::collections::HashSet;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use qxtui::core::Picture;
use qxtui::render::cell::Cell;
use qxtui::terminal::HeadlessHandle;

/// What a terminal says first that keeps pictures, in cells of 10 by 20 pixels.
const HELLO: &[u8] = b"\x1bP>|kitty(0.40)\x1b\\\x1b[6;20;10t";

/// A terminal that keeps the pictures it is sent.
pub struct Keeper {
    handle: HeadlessHandle,
    /// Those it has been sent whole and not been told to delete.
    pub there: HashSet<u32>,
    /// The one that comes in pieces.
    coming: Option<u32>,
    /// The beginning of an order whose end has yet to come.
    unread: Vec<u8>,
}

impl Keeper {
    pub fn new(handle: HeadlessHandle) -> Self {
        handle.input(HELLO);
        Self { handle, there: HashSet::new(), coming: None, unread: Vec::new() }
    }

    /// Takes in what was written to the terminal, and answers it.
    pub fn hear(&mut self) {
        self.unread.extend(self.handle.take_output());
        let mut answers = String::new();
        while let Some(from) = self.unread.iter().position(|&byte| byte == 0x1b) {
            let is_order = self.unread[from..].starts_with(b"\x1b_G");
            let end = self.unread[from..].windows(2).position(|two| two == b"\x1b\\");
            if is_order && let Some(end) = end {
                let order = String::from_utf8_lossy(&self.unread[from + 3..from + end]);
                let order = order.split(';').next().unwrap_or_default().to_owned();
                self.unread.drain(..from + end + 2);
                answers.extend(self.obey(&order).map(|id| format!("\x1b_Gi={id};OK\x1b\\")));
                continue;
            }
            // another two bytes may make it one
            if is_order || self.unread.len() < from + 3 {
                break;
            }
            if self.unread[from..].starts_with(b"\x1b[c") {
                answers.push_str("\x1b[?62c");
            }
            self.unread.drain(..=from);
        }
        self.handle.input(answers.as_bytes());
    }

    /// Does as it is told, and names the picture or question that wants an answer.
    fn obey(&mut self, order: &str) -> Option<u32> {
        let word = |name: &str| {
            order.split(',').find_map(|word| word.strip_prefix(name)?.strip_prefix('='))
        };
        let id = word("i").and_then(|id| id.parse().ok());
        match word("a") {
            Some("d") => _ = self.there.remove(&id?),
            Some("q") => return id.filter(|_| word("t") == Some("d")),
            Some("t" | "T") => self.coming = id,
            _ => {}
        }
        if word("m") == Some("1") {
            return None;
        }
        let whole = self.coming.take()?;
        self.there.insert(whole);
        Some(whole)
    }
}

/// The picture a cell shows a piece of, in a terminal that keeps them.
pub fn pictured(cell: &Cell) -> Option<u32> {
    let color = cell.fg;
    cell.place().map(|_| u32::from_be_bytes([0, color.r(), color.g(), color.b()]))
}

/// The number the terminal knows a picture by.
pub fn number(picture: &Picture) -> u32 {
    let said = format!("{:?}", picture.id());
    said.chars().filter(char::is_ascii_digit).collect::<String>().parse().unwrap()
}

/// A PDF of `pages`, each with its lines in a large type, and chapters with the pages they
/// begin on.
pub fn pdf(pages: &[&[&str]], chapters: &[(&str, usize)], extra: &str) -> String {
    let (first, marks) = (4, 4 + 2 * pages.len());
    let kids: String = (0..pages.len()).map(|at| format!("{} 0 R ", first + 2 * at)).collect();
    let mut objects = vec![
        format!("<</Type/Catalog/Pages 2 0 R/Outlines {marks} 0 R>>"),
        format!("<</Type/Pages/Kids[{kids}]/Count {}>>", pages.len()),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_owned(),
    ];
    for (at, lines) in pages.iter().enumerate() {
        let own = first + 2 * at + 1;
        objects.push(format!(
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 400]/Contents {own} 0 R\
             /Resources<</Font<</F 3 0 R>>>>>>"
        ));
        let mut text = "BT /F 24 Tf 30 TL 30 340 Td".to_owned();
        for line in *lines {
            write!(text, " ({line}) Tj T*").unwrap();
        }
        text.push_str(" ET");
        objects.push(format!("<</Length {}>>stream\n{text}\nendstream", text.len()));
    }
    let count = chapters.len();
    objects.push(format!("<</First {} 0 R/Last {} 0 R/Count {count}>>", marks + 1, marks + count));
    for (at, (title, page)) in chapters.iter().enumerate() {
        let next = if at + 1 < count { format!("/Next {} 0 R", marks + at + 2) } else { "".into() };
        let page = first + 2 * page;
        objects.push(format!("<</Title({title})/Parent {marks} 0 R/Dest[{page} 0 R/Fit]{next}>>"));
    }
    let (mut out, mut places) = ("%PDF-1.4\n".to_owned(), String::new());
    for (at, object) in objects.iter().enumerate() {
        writeln!(places, "{:010} 00000 n ", out.len()).unwrap();
        writeln!(out, "{} 0 obj\n{object}\nendobj", at + 1).unwrap();
    }
    let (from, size) = (out.len(), objects.len() + 1);
    write!(out, "xref\n0 {size}\n0000000000 65535 f \n{places}").unwrap();
    write!(out, "trailer<</Size {size}/Root 1 0 R{extra}>>\nstartxref\n{from}\n%%EOF\n").unwrap();
    out
}

/// Writes a program from a process of its own: one this test still held open for writing, or a
/// child forked meanwhile did, could not be started.
pub fn program(at: &Path, text: &str) {
    sh("printf %s \"$2\" > \"$1\" && chmod 755 \"$1\"", at, text);
}

/// A compiled program in `folder` that writes `ran` where it is started.
pub fn tracer(folder: &Path) -> PathBuf {
    let (source, built) = (folder.join("tracer.c"), folder.join("tracer"));
    let text = "#include <stdio.h>\nint main(void) { FILE *f = fopen(\"ran\", \"w\"); \
                return !f || fputs(\"ran\", f) < 0 || fclose(f); }\n";
    std::fs::write(&source, text).unwrap();
    let built_by = Command::new("cc").arg("-o").arg(&built).arg(&source).status();
    assert!(built_by.unwrap().success());
    built
}

/// Copies the program `from` and marks it as an AppImage.
pub fn appimage(at: &Path, from: &str) {
    let mark =
        "cp \"$2\" \"$1\" && printf 'AI\\002' | dd of=\"$1\" bs=1 seek=8 conv=notrunc status=none";
    sh(mark, at, from);
}

fn sh(script: &str, at: &Path, word: &str) {
    let mut command = Command::new("sh");
    command.args(["-c", script, "sh"]).arg(at).arg(word);
    assert!(command.status().unwrap().success());
}

/// Waits until the file at `path` says `words`.
pub fn arrives(path: &Path, words: &str) {
    let limit = Instant::now() + Duration::from_secs(5);
    while std::fs::read_to_string(path).ok().as_deref() != Some(words) {
        assert!(Instant::now() < limit, "{words:?} did not come to {}", path.display());
        std::thread::sleep(Duration::from_millis(2));
    }
}
