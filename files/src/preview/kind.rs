//! How a file is shown: by its first bytes where they say it, and by the type its name gives
//! where they don't. A name alone never decides which reader a file's bytes are given to.

use std::ffi::OsStr;
use std::sync::Arc;

use qxtui::core::canvas::Sign;
use qxtui::text::syntax::{self, Language};

use super::front;

/// How many of a file's first bytes [`Kind::of`] wants to see: a tar's mark is the furthest in.
pub const HEAD: usize = 4096;

/// What a file is shown as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Empty,
    /// Text of any sort, code too.
    Text,
    Markdown,
    Html,
    Picture(Format),
    /// Has a moving picture; a GIF may turn out to have one frame.
    Video(Format),
    Sound(Format),
    Pdf,
    Epub,
    Archive,
    Font,
    /// Nothing better is known: shown as bytes.
    Binary,
}

/// The container a picture, a video or a sound is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Png,
    Jpeg,
    Webp,
    Bmp,
    Tiff,
    Ico,
    Psd,
    /// A picture with all its layers, as the editor beside this program keeps it.
    Shots,
    Avif,
    Heif,
    Jxl,
    Svg,
    Gif,
    Matroska,
    Mp4,
    Avi,
    MpegTs,
    Mp3,
    Flac,
    Wav,
    Ogg,
    Aac,
}

impl Kind {
    /// `mime` is the type the desktop has for the file, `head` its first [`HEAD`] bytes, fewer
    /// if it is shorter.
    pub fn of(mime: &str, head: &[u8]) -> Kind {
        if head.is_empty() {
            return Kind::Empty;
        }
        if let Some(kind) = by_bytes(head, mime) {
            return kind;
        }
        if !is_text(head) {
            return if is_archive(mime) { Kind::Archive } else { Kind::Binary };
        }
        match mime {
            "text/markdown" | "text/x-markdown" => Kind::Markdown,
            "text/html" | "application/xhtml+xml" => Kind::Html,
            "image/svg+xml" => Kind::Picture(Format::Svg),
            _ if starts_svg(head) => Kind::Picture(Format::Svg),
            _ => Kind::Text,
        }
    }

    /// Whether a grid shows a small picture of it rather than an icon.
    pub fn has_thumbnail(self) -> bool {
        matches!(
            self,
            Kind::Picture(_)
                | Kind::Video(_)
                | Kind::Sound(_)
                | Kind::Pdf
                | Kind::Epub
                | Kind::Font
        )
    }

    /// The sign it is told apart by, and the character where that is not drawn. Text in a
    /// language of its own `is_code`.
    pub fn mark(self, is_code: bool) -> (Sign, &'static str) {
        match self {
            Kind::Picture(_) => (Sign::Picture, "▨"),
            Kind::Video(_) => (Sign::Film, "▥"),
            Kind::Sound(_) => (Sign::Music, "♪"),
            Kind::Archive => (Sign::Archive, "▦"),
            Kind::Pdf => (Sign::Pdf, "¶"),
            Kind::Text if is_code => (Sign::Code, "λ"),
            Kind::Text | Kind::Markdown | Kind::Html | Kind::Epub => (Sign::Text, "≡"),
            Kind::Empty | Kind::Font | Kind::Binary => (Sign::File, "▯"),
        }
    }

    /// Whether opening such a file shows it in the viewer.
    pub fn has_view(self) -> bool {
        !matches!(self, Kind::Archive | Kind::Font | Kind::Binary)
    }

    /// Whether it is there to be gone on with: opening it is for the program that made it, and the
    /// viewer shows it where that isn't there.
    pub fn is_worked_on(self) -> bool {
        self == Kind::Picture(Format::Shots)
    }

    /// Whether it is looked at rather than read: a picture, a video or a sound.
    pub fn is_media(self) -> bool {
        matches!(self, Kind::Picture(_) | Kind::Video(_) | Kind::Sound(_))
    }

    /// Whether it runs on by itself once shown.
    pub fn plays(self) -> bool {
        matches!(self, Kind::Video(_) | Kind::Sound(_))
    }
}

fn by_bytes(head: &[u8], mime: &str) -> Option<Kind> {
    let at = |from: usize, magic: &[u8]| head.get(from..from + magic.len()) == Some(magic);
    let kind = if at(0, b"\x89PNG\r\n\x1a\n") {
        Kind::Picture(Format::Png)
    } else if at(0, b"\xff\xd8\xff") {
        Kind::Picture(Format::Jpeg)
    } else if at(0, b"GIF87a") || at(0, b"GIF89a") {
        Kind::Video(Format::Gif)
    } else if at(0, b"RIFF") && at(8, b"WEBP") {
        Kind::Picture(Format::Webp)
    } else if at(0, b"RIFF") && at(8, b"AVI ") {
        Kind::Video(Format::Avi)
    } else if at(0, b"RIFF") && at(8, b"WAVE") {
        Kind::Sound(Format::Wav)
    } else if at(0, b"BM") && at(6, b"\0\0\0\0") {
        Kind::Picture(Format::Bmp)
    } else if at(0, b"II*\0") || at(0, b"MM\0*") {
        Kind::Picture(Format::Tiff)
    } else if at(0, b"\0\0\x01\0") && mime.contains("ico") {
        // four bytes this plain begin other files too
        Kind::Picture(Format::Ico)
    } else if at(0, b"8BPS") {
        Kind::Picture(Format::Psd)
    } else if at(0, front::MARK) {
        Kind::Picture(Format::Shots)
    } else if at(0, b"\xff\x0a") || at(0, b"\0\0\0\x0cJXL \r\n\x87\n") {
        Kind::Picture(Format::Jxl)
    } else if at(4, b"ftyp") {
        match head.get(8..12) {
            Some(b"avif" | b"avis") => Kind::Picture(Format::Avif),
            Some(b"heic" | b"heix" | b"heim" | b"heis" | b"mif1" | b"msf1") => {
                Kind::Picture(Format::Heif)
            }
            Some(b"M4A " | b"M4B ") => Kind::Sound(Format::Mp4),
            _ => Kind::Video(Format::Mp4),
        }
    } else if at(0, b"\x1a\x45\xdf\xa3") {
        let sound = mime.starts_with("audio/");
        if sound { Kind::Sound(Format::Matroska) } else { Kind::Video(Format::Matroska) }
    } else if at(0, b"G") && at(188, b"G") && at(376, b"G") {
        Kind::Video(Format::MpegTs)
    } else if at(0, b"OggS") {
        let theora = head.windows(7).any(|w| w == b"\x80theora");
        if theora { Kind::Video(Format::Ogg) } else { Kind::Sound(Format::Ogg) }
    } else if at(0, b"fLaC") {
        Kind::Sound(Format::Flac)
    } else if at(0, b"ID3") {
        match mime {
            "audio/flac" | "audio/x-flac" => Kind::Sound(Format::Flac),
            "audio/aac" => Kind::Sound(Format::Aac),
            _ => Kind::Sound(Format::Mp3),
        }
    } else if let [0xff, second, ..] = head
        && second & 0xe0 == 0xe0
        && matches!(mime, "audio/mpeg" | "audio/aac")
    {
        // a bare frame's mark is eleven bits: the name has to agree
        if mime == "audio/aac" { Kind::Sound(Format::Aac) } else { Kind::Sound(Format::Mp3) }
    } else if at(0, b"%PDF-") {
        Kind::Pdf
    } else if at(0, b"PK\x03\x04") {
        if at(30, b"mimetypeapplication/epub+zip") { Kind::Epub } else { Kind::Archive }
    } else if at(0, b"PK\x05\x06")
        || at(0, b"\x1f\x8b")
        || at(0, b"BZh")
        || at(0, b"\xfd7zXZ\0")
        || at(0, b"\x28\xb5\x2f\xfd")
        || at(0, b"7z\xbc\xaf\x27\x1c")
        || at(0, b"Rar!\x1a\x07")
        || at(0, b"!<arch>\n")
        || at(0, b"\xed\xab\xee\xdb")
        || at(257, b"ustar")
    {
        Kind::Archive
    } else if at(0, b"\0\x01\0\0\0")
        || at(0, b"OTTO")
        || at(0, b"ttcf")
        || at(0, b"wOFF")
        || at(0, b"wOF2")
    {
        Kind::Font
    } else {
        return None;
    };
    Some(kind)
}

/// Those without a mark near their start.
fn is_archive(mime: &str) -> bool {
    matches!(
        mime,
        "application/x-cd-image"
            | "application/vnd.efi.iso"
            | "application/x-iso9660-image"
            | "application/x-tar"
            | "application/x-lzma"
            | "application/x-lzma-compressed-tar"
            | "application/vnd.ms-cab-compressed"
    )
}

fn starts_svg(head: &[u8]) -> bool {
    let start = String::from_utf8_lossy(&head[..head.len().min(1024)]);
    let start = start.trim_start_matches('\u{feff}').trim_start();
    start.starts_with("<svg") || (start.starts_with("<?xml") && start.contains("<svg"))
}

/// Text has no zero byte, and what is not UTF-8 in it is little: an old file in Latin-1 is
/// still read as text. A sixteen-bit text says so with its first two bytes.
pub(super) fn is_text(head: &[u8]) -> bool {
    if head.starts_with(b"\xff\xfe") || head.starts_with(b"\xfe\xff") {
        return true;
    }
    if head.contains(&0) {
        return false;
    }
    let odd = head.iter().filter(|&&b| b < 0x20 && !matches!(b, b'\t'..=b'\r' | 0x1b)).count();
    if odd * 50 > head.len() {
        return false;
    }
    match std::str::from_utf8(head) {
        Ok(_) => true,
        // cut in the middle of a character
        Err(error) if error.error_len().is_none() => true,
        Err(_) => head.iter().filter(|&&b| b >= 0x80).count() * 4 < head.len(),
    }
}

/// The language a text is highlighted as, by its name or its first line.
pub fn language(name: &OsStr, head: &str) -> Option<Arc<Language>> {
    if let Some(found) = syntax::for_path(&name.to_string_lossy()) {
        return Some(found);
    }
    let program = head.lines().next()?.strip_prefix("#!")?;
    let mut words = program.split_whitespace();
    let mut program = words.next()?.rsplit('/').next()?;
    if program == "env" {
        program = words.find(|word| !word.starts_with('-') && !word.contains('='))?;
    }
    let bare = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    syntax::for_name(match bare {
        "sh" | "zsh" | "dash" | "ksh" | "ash" => "bash",
        "node" | "deno" | "bun" => "javascript",
        other => other,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BYTES: &str = "application/octet-stream";

    #[test]
    fn the_bytes_win_over_the_name() {
        let png = b"\x89PNG\r\n\x1a\n....";
        assert_eq!(Kind::of("text/plain", png), Kind::Picture(Format::Png));
        assert_eq!(Kind::of("image/png", b"just words"), Kind::Text);
        assert_eq!(Kind::of(BYTES, b"fLaC\0\0\0\x22"), Kind::Sound(Format::Flac));
        assert_eq!(Kind::of("video/mp4", b"%PDF-1.7\n"), Kind::Pdf);
        assert_eq!(Kind::of(BYTES, b"shots\0\r\n\x01\0\0\0"), Kind::Picture(Format::Shots));
        // a playlist would send its reader to other files
        assert_eq!(Kind::of("video/mp4", b"#EXTM3U\n/etc/passwd\n"), Kind::Text);
    }

    #[test]
    fn one_container_holds_different_things() {
        let of = |head: &[u8]| Kind::of(BYTES, head);
        assert_eq!(of(b"\0\0\0\x1cftypavif\0\0"), Kind::Picture(Format::Avif));
        assert_eq!(of(b"\0\0\0\x1cftypheic\0\0"), Kind::Picture(Format::Heif));
        assert_eq!(of(b"\0\0\0\x1cftypM4A \0\0"), Kind::Sound(Format::Mp4));
        assert_eq!(of(b"\0\0\0\x1cftypisom\0\0"), Kind::Video(Format::Mp4));
        assert_eq!(of(b"RIFF\0\0\0\0WAVEfmt "), Kind::Sound(Format::Wav));
        assert_eq!(of(b"RIFF\0\0\0\0AVI LIST"), Kind::Video(Format::Avi));
        let matroska = b"\x1a\x45\xdf\xa3....";
        assert_eq!(Kind::of("audio/x-matroska", matroska), Kind::Sound(Format::Matroska));
        assert_eq!(of(matroska), Kind::Video(Format::Matroska));

        let mut book = b"PK\x03\x04".to_vec();
        book.resize(30, 0);
        assert_eq!(Kind::of("application/epub+zip", &book), Kind::Archive);
        book.extend_from_slice(b"mimetypeapplication/epub+zip");
        assert_eq!(Kind::of("application/zip", &book), Kind::Epub);
    }

    #[test]
    fn a_weak_mark_needs_the_name_too() {
        let (frame, icon) = (b"\xff\xfb\x90\x64\0\0", b"\0\0\x01\0\x01\0");
        assert_eq!(Kind::of("audio/mpeg", frame), Kind::Sound(Format::Mp3));
        assert_eq!(Kind::of(BYTES, frame), Kind::Binary);
        assert_eq!(Kind::of("image/vnd.microsoft.icon", icon), Kind::Picture(Format::Ico));
        assert_eq!(Kind::of(BYTES, icon), Kind::Binary);
        assert_eq!(Kind::of("application/x-cd-image", &[0; 64]), Kind::Archive);
    }

    #[test]
    fn text_is_told_from_bytes() {
        let of = |head: &[u8]| Kind::of(BYTES, head);
        assert_eq!(of(b""), Kind::Empty);
        assert_eq!(of(b"plain\n"), Kind::Text);
        assert_eq!(of(b"with a \0 in it"), Kind::Binary);
        assert_eq!(of("gr\u{fc}n".as_bytes()), Kind::Text);
        assert_eq!(of(b"an old file, gr\xfcn und bl\xe4u, in Latin-1"), Kind::Text);
        // cut in the middle of a character
        assert_eq!(of(&"ab\u{20ac}".as_bytes()[..4]), Kind::Text);
        assert_eq!(of(b"\xff\xfeh\0i\0"), Kind::Text);
        assert_eq!(of(&[1, 2, 3, 4, 5, 6, 7, 8]), Kind::Binary);
    }

    #[test]
    fn text_is_shown_by_what_it_is_written_in() {
        assert_eq!(Kind::of("text/markdown", b"# Hi"), Kind::Markdown);
        assert_eq!(Kind::of("text/html", b"<p>Hi"), Kind::Html);
        let svg = Kind::Picture(Format::Svg);
        assert_eq!(Kind::of("image/svg+xml", b"<!-- a --> <svg>"), svg);
        assert_eq!(Kind::of("text/plain", b"<?xml version='1.0'?>\n<svg x='1'>"), svg);
        assert_eq!(Kind::of("application/xml", b"<?xml version='1.0'?>\n<note>"), Kind::Text);
    }

    #[test]
    fn a_script_without_an_ending_has_its_language() {
        let same = |head, name| {
            let (found, wanted) = (language(OsStr::new("run"), head), syntax::for_name(name));
            Arc::ptr_eq(&found.expect("a language"), &wanted.expect("a known name"))
        };
        assert!(same("#!/bin/sh\n", "bash"));
        assert!(same("#!/usr/bin/env -S A=1 python3.12\n", "python"));
        assert!(language(OsStr::new("run"), "no mark").is_none());
    }
}
