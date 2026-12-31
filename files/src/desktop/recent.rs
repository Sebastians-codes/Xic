//! Recently used files, in the desktop's own list (`recently-used.xbel`), shared
//! with file choosers and other programs. What we don't change stays byte for byte.

use super::{Dirs, lock, read_or_empty, replace, replace_with, uri};
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recent {
    pub uri: String,
    /// `None` for what is not on this machine.
    pub path: Option<PathBuf>,
    pub mime: Option<String>,
    /// The latest of added, modified and visited.
    pub when: SystemTime,
}

fn file(dirs: &Dirs) -> PathBuf {
    dirs.data_home.join("recently-used.xbel")
}

/// The list, the latest first. Files gone since are still in it.
pub fn load(dirs: &Dirs) -> io::Result<Vec<Recent>> {
    let text = read(dirs)?;
    let mut out: Vec<Recent> =
        entries(&text).into_iter().map(|range| parse(&text[range])).collect();
    out.sort_by_key(|r| std::cmp::Reverse(r.when));
    Ok(out)
}

/// Notes that `path` was used now, by `app` (its name and how it is started).
pub fn add(
    dirs: &Dirs,
    path: &Path,
    mime: &str,
    app: &str,
    exec: &str,
    now: SystemTime,
) -> io::Result<()> {
    let _held = lock(&file(dirs))?;
    let text = read(dirs)?;
    let address = uri::from_path(path);
    let stamp = format_time(now);
    let old =
        entries(&text).into_iter().find(|r| parse(&text[r.clone()]).path.as_deref() == Some(path));
    let new = match old {
        Some(range) => {
            let mut entry = text[range.clone()].to_string();
            let tag_end = entry.find('>').map_or(entry.len(), |i| i + 1);
            let mut tag = entry[..tag_end].to_string();
            set_attribute(&mut tag, "modified", &stamp);
            set_attribute(&mut tag, "visited", &stamp);
            entry.replace_range(..tag_end, &tag);
            used_by(&mut entry, app, exec, &stamp);
            format!("{}{entry}{}", &text[..range.start], &text[range.end..])
        }
        None => {
            let close = text
                .rfind("</xbel>")
                .ok_or_else(|| invalid("the list of recent files has no end"))?;
            let entry = format!(
                "  <bookmark href=\"{href}\" added=\"{stamp}\" modified=\"{stamp}\" visited=\"{stamp}\">\n\
                 \x20   <info>\n\
                 \x20     <metadata owner=\"http://freedesktop.org\">\n\
                 \x20       <mime:mime-type type=\"{mime}\"/>\n\
                 \x20       <bookmark:applications>\n\
                 \x20         {used}\n\
                 \x20       </bookmark:applications>\n\
                 \x20     </metadata>\n\
                 \x20   </info>\n\
                 \x20 </bookmark>\n",
                href = escape(&address),
                mime = escape(mime),
                used = application(app, exec, &stamp),
            );
            format!("{}{entry}{}", &text[..close], &text[close..])
        }
    };
    // it tells what the user has been at: made for their eyes only
    replace_with(&file(dirs), new.as_bytes(), 0o600)
}

fn application(app: &str, exec: &str, stamp: &str) -> String {
    format!(
        "<bookmark:application name=\"{}\" exec=\"{}\" modified=\"{stamp}\" count=\"1\"/>",
        escape(app),
        escape(exec)
    )
}

/// Notes in an entry that was there that `app` used it: once more, or for the first
/// time.
fn used_by(entry: &mut String, app: &str, exec: &str, stamp: &str) {
    const OPEN: &str = "<bookmark:application ";
    let mut at = 0;
    while let Some(found) = entry[at..].find(OPEN) {
        let start = at + found;
        let end = entry[start..].find('>').map_or(entry.len(), |i| start + i + 1);
        let mut tag = entry[start..end].to_string();
        if attribute(&tag, "name").as_deref() == Some(app) {
            let count = attribute(&tag, "count").and_then(|c| c.parse::<u32>().ok());
            set_attribute(&mut tag, "count", &count.unwrap_or(1).saturating_add(1).to_string());
            set_attribute(&mut tag, "modified", stamp);
            entry.replace_range(start..end, &tag);
            return;
        }
        at = end;
    }
    if let Some(close) = entry.find("</bookmark:applications>") {
        entry.insert_str(close, &(application(app, exec, stamp) + "\n        "));
    }
}

/// Takes `address` off the list; the file itself is left alone.
pub fn remove(dirs: &Dirs, address: &str) -> io::Result<()> {
    drop_entries(dirs, |r| r.uri == address)
}

/// Empties the list.
pub fn clear(dirs: &Dirs) -> io::Result<()> {
    drop_entries(dirs, |_| true)
}

fn drop_entries(dirs: &Dirs, gone: impl Fn(&Recent) -> bool) -> io::Result<()> {
    let _held = lock(&file(dirs))?;
    let text = read(dirs)?;
    let mut new = String::with_capacity(text.len());
    let mut kept_from = 0;
    for range in entries(&text) {
        if !gone(&parse(&text[range.clone()])) {
            continue;
        }
        // the entry's own indent and line end go with it
        let start = text[..range.start].trim_end_matches([' ', '\t']).len();
        new.push_str(&text[kept_from..start]);
        kept_from = range.end + usize::from(text[range.end..].starts_with('\n'));
    }
    new.push_str(&text[kept_from..]);
    if new == text {
        return Ok(());
    }
    replace(&file(dirs), new.as_bytes())
}

/// The list's text; an empty list's when there is none.
fn read(dirs: &Dirs) -> io::Result<String> {
    let bytes = read_or_empty(&file(dirs))?;
    if bytes.is_empty() {
        return Ok(concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<xbel version=\"1.0\"\n",
            "      xmlns:bookmark=\"http://www.freedesktop.org/standards/desktop-bookmarks\"\n",
            "      xmlns:mime=\"http://www.freedesktop.org/standards/shared-mime-info\"\n",
            ">\n</xbel>\n"
        )
        .into());
    }
    String::from_utf8(bytes).map_err(|_| invalid("the list of recent files is not text"))
}

fn invalid(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

/// Where each `<bookmark …>` of the list stands. A `>` inside an attribute is
/// escaped, so the tags can be found without reading all of XML.
fn entries(text: &str) -> Vec<Range<usize>> {
    const OPEN: &str = "<bookmark ";
    const CLOSE: &str = "</bookmark>";
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(found) = text[at..].find(OPEN) {
        let start = at + found;
        let Some(tag) = text[start..].find('>') else {
            break;
        };
        let end = if text[start..start + tag].ends_with('/') {
            start + tag + 1
        } else {
            match text[start..].find(CLOSE) {
                Some(c) => start + c + CLOSE.len(),
                None => break,
            }
        };
        out.push(start..end);
        at = end;
    }
    out
}

fn parse(entry: &str) -> Recent {
    let tag = &entry[..entry.find('>').unwrap_or(entry.len())];
    let address = attribute(tag, "href").unwrap_or_default();
    let mime = entry.find("<mime:mime-type ").and_then(|at| {
        let rest = &entry[at..];
        attribute(&rest[..rest.find('>')?], "type")
    });
    let when = ["added", "modified", "visited"]
        .iter()
        .filter_map(|n| parse_time(&attribute(tag, n)?))
        .max()
        .unwrap_or(UNIX_EPOCH);
    Recent { path: uri::to_path(&address), uri: address, mime, when }
}

/// Where a tag's attribute value stands, between its quotes.
fn value_at(tag: &str, name: &str) -> Option<Range<usize>> {
    let mut at = 0;
    while let Some(found) = tag[at..].find(name) {
        let start = at + found;
        let after = &tag[start + name.len()..];
        let spaced = tag[..start].ends_with(|c: char| c.is_ascii_whitespace());
        if spaced && let Some(rest) = after.strip_prefix('=') {
            let quote = rest.chars().next().filter(|&c| c == '"' || c == '\'')?;
            let from = start + name.len() + 2;
            return Some(from..from + tag[from..].find(quote)?);
        }
        at = start + name.len();
    }
    None
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    value_at(tag, name).map(|r| unescape(&tag[r]))
}

fn set_attribute(tag: &mut String, name: &str, value: &str) {
    if let Some(range) = value_at(tag, name) {
        tag.replace_range(range, value);
    }
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let named =
            [("&amp;", '&'), ("&lt;", '<'), ("&gt;", '>'), ("&quot;", '"'), ("&apos;", '\'')];
        match named.iter().find(|(n, _)| rest.starts_with(n)) {
            Some((n, c)) => {
                out.push(*c);
                rest = &rest[n.len()..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `2026-10-31T19:44:24.139478Z`, as the list writes it.
fn format_time(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = since.as_secs();
    let (day, left) = ((secs / 86400) as i64, secs % 86400);
    // days to a date of the calendar, years counted from March
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:06}Z",
        left / 3600,
        left / 60 % 60,
        left % 60,
        since.subsec_micros()
    )
}

/// A time with `Z` or an offset, to the second.
fn parse_time(text: &str) -> Option<SystemTime> {
    let number = |r: Range<usize>| text.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (h, min, s) = (number(11..13)?, number(14..16)?, number(17..19)?);
    let zone = text.get(19..)?.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let offset = match zone.as_bytes().first() {
        Some(&sign @ (b'+' | b'-')) => {
            let east = zone.get(1..3)?.parse::<i64>().ok()? * 3600
                + zone.get(4..6)?.parse::<i64>().ok()? * 60;
            if sign == b'+' { east } else { -east }
        }
        _ => 0,
    };
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = u64::try_from(days * 86400 + h * 3600 + min * 60 + s - offset).ok()?;
    Some(UNIX_EPOCH + std::time::Duration::from_secs(secs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::test::Folder;
    use std::time::Duration;

    fn at(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs)
    }

    #[test]
    fn files_noted_at_once_are_all_kept() {
        let f = Folder::new();
        let dirs = f.dirs();
        std::thread::scope(|s| {
            for i in 0..8 {
                let dirs = &dirs;
                s.spawn(move || {
                    let path = PathBuf::from(format!("/{i}"));
                    add(dirs, &path, "text/plain", "a", "a %u", SystemTime::now()).unwrap();
                });
            }
        });
        assert_eq!(load(&dirs).unwrap().len(), 8);
    }

    #[test]
    fn each_program_that_used_a_file_is_noted() {
        let f = Folder::new();
        let dirs = f.dirs();
        for app in ["one", "two", "one"] {
            add(&dirs, Path::new("/a"), "text/plain", app, "x %u", SystemTime::now()).unwrap();
        }
        let text = read(&dirs).unwrap();
        assert_eq!(text.matches("<bookmark:application ").count(), 2);
        let line = |name: &str| text.lines().find(|l| l.contains(name)).unwrap().to_string();
        assert!(line("name=\"one\"").contains("count=\"2\""));
        assert!(line("name=\"two\"").contains("count=\"1\""));
    }

    #[test]
    fn times_go_there_and_back() {
        for secs in [0, 951_782_400, 1_790_000_000, 4_102_444_799] {
            assert_eq!(parse_time(&format_time(at(secs))), Some(at(secs)));
        }
        assert_eq!(format_time(at(951_782_400)), "2000-02-29T00:00:00.000000Z");
        assert_eq!(parse_time("1970-01-01T02:00:00+02:00"), Some(at(0)));
    }

    #[test]
    fn what_is_added_is_listed_the_latest_first_and_again_only_moves() {
        let f = Folder::new();
        let dirs = f.dirs();
        let odd = Path::new("/a/<b> & \"c\"");
        add(&dirs, odd, "text/plain", "files", "'files %u'", at(100)).unwrap();
        add(&dirs, Path::new("/d"), "x/y", "files", "'files %u'", at(200)).unwrap();
        let list = load(&dirs).unwrap();
        assert_eq!(list[1].path.as_deref(), Some(odd));
        assert_eq!(list[1].mime.as_deref(), Some("text/plain"));
        add(&dirs, odd, "text/plain", "files", "'files %u'", at(300)).unwrap();
        let list = load(&dirs).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].path.as_deref(), Some(odd));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(file(&dirs)).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn removing_leaves_the_others_byte_for_byte() {
        let f = Folder::new();
        let dirs = f.dirs();
        let head = "<?xml version=\"1.0\"?>\n<xbel version=\"1.0\">\n";
        let one = "  <bookmark href=\"file:///one\" added=\"2026-01-01T00:00:00Z\">\n    <title>Mine &amp; yours</title>\n  </bookmark>\n";
        let two = "  <bookmark href=\"file:///two\"/>\n";
        f.write("data/recently-used.xbel", format!("{head}{one}{two}</xbel>\n"));
        remove(&dirs, "file:///two").unwrap();
        let text = std::fs::read_to_string(file(&dirs)).unwrap();
        assert_eq!(text, format!("{head}{one}</xbel>\n"));
        clear(&dirs).unwrap();
        let text = std::fs::read_to_string(file(&dirs)).unwrap();
        assert_eq!(text, format!("{head}</xbel>\n"));
    }

    #[test]
    fn a_list_that_is_not_one_is_left_alone() {
        let f = Folder::new();
        let dirs = f.dirs();
        f.write("data/recently-used.xbel", "something else");
        assert!(add(&dirs, Path::new("/x"), "a/b", "files", "files", at(1)).is_err());
        assert_eq!(std::fs::read_to_string(file(&dirs)).unwrap(), "something else");
    }
}
