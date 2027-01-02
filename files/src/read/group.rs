//! The sections a folder can be shown in: which one an entry is of, and what each is called.

use std::borrow::Cow;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::time::{SystemTime, UNIX_EPOCH};

use super::entry::{Entry, Kind};
use super::key::fold;
use super::look::Sort;

/// What the entries are put into sections by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Group {
    #[default]
    None,
    Kind,
    Date,
    Size,
    Letter,
}

/// What a file is, as far as its name tells. The order is that of the sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Folder,
    Picture,
    Video,
    Sound,
    Archive,
    Code,
    Pdf,
    Text,
    Settings,
    File,
    /// A link that leads nowhere.
    Broken,
    /// A pipe, socket or device.
    Special,
}

impl Category {
    const ALL: [Category; 12] = [
        Category::Folder,
        Category::Picture,
        Category::Video,
        Category::Sound,
        Category::Archive,
        Category::Code,
        Category::Pdf,
        Category::Text,
        Category::Settings,
        Category::File,
        Category::Broken,
        Category::Special,
    ];

    pub fn of(kind: Kind, name: &OsStr) -> Category {
        match kind {
            Kind::Folder => return Category::Folder,
            Kind::Broken => return Category::Broken,
            Kind::Pipe | Kind::Socket | Kind::Block | Kind::Char => return Category::Special,
            Kind::File | Kind::Unknown => {}
        }
        let name = name.as_bytes();
        let ending = match name.iter().rposition(|&b| b == b'.') {
            Some(at) if at > 0 && name.len() - at <= 8 => name[at + 1..].to_ascii_lowercase(),
            _ => return Category::File,
        };
        match ending.as_slice() {
            b"png" | b"jpg" | b"jpeg" | b"gif" | b"webp" | b"svg" | b"avif" | b"bmp" | b"heic"
            | b"heif" | b"jxl" | b"tif" | b"tiff" | b"ico" | b"psd" | b"shots" => Category::Picture,
            b"mp4" | b"mkv" | b"webm" | b"mov" | b"avi" | b"m4v" | b"ogv" | b"m2ts" => {
                Category::Video
            }
            b"mp3" | b"flac" | b"ogg" | b"opus" | b"wav" | b"m4a" | b"oga" | b"aac" => {
                Category::Sound
            }
            b"zip" | b"tar" | b"gz" | b"xz" | b"zst" | b"bz2" | b"7z" | b"rar" => Category::Archive,
            b"pdf" => Category::Pdf,
            b"md" | b"txt" | b"log" => Category::Text,
            b"rs" | b"c" | b"h" | b"cpp" | b"cs" | b"py" | b"js" | b"ts" | b"go" | b"java"
            | b"lua" | b"sh" | b"html" | b"css" => Category::Code,
            b"toml" | b"json" | b"yaml" | b"yml" | b"ini" | b"conf" | b"xml" => Category::Settings,
            _ => Category::File,
        }
    }

    fn many(self) -> &'static str {
        match self {
            Category::Folder => "Folders",
            Category::Picture => "Pictures",
            Category::Video => "Videos",
            Category::Sound => "Audio",
            Category::Archive => "Archives",
            Category::Code => "Code",
            Category::Pdf => "PDFs",
            Category::Text => "Text",
            Category::Settings => "Settings",
            Category::File => "Other files",
            Category::Broken => "Broken links",
            Category::Special => "Special",
        }
    }
}

/// The folders' own section, where they are first or have nothing to be grouped by. Every
/// other code is above it.
pub(super) const FOLDERS: u32 = 0;
pub(super) const UNKNOWN: u32 = u32::MAX - 1;

/// Where the days that have names begin, in seconds since 1970.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Days {
    from: [i64; 5],
}

const DATES: [&str; 6] =
    ["Today", "Yesterday", "Last 7 days", "This month", "This year", "Earlier"];
const SIZES: [(u64, &str); 4] = [
    (100_000, "Under 100 kB"),
    (10_000_000, "100 kB to 10 MB"),
    (1_000_000_000, "10 MB to 1 GB"),
    (u64::MAX, "1 GB and more"),
];

impl Days {
    pub fn now() -> Days {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        Days::at(i64::try_from(now).unwrap_or(0))
    }

    fn at(now: i64) -> Days {
        let seconds: libc::time_t = now;
        let mut parts = std::mem::MaybeUninit::<libc::tm>::uninit();
        // SAFETY: both pointers are to values of this frame, and `tm` is read only when
        // localtime_r says it filled it.
        let tm = unsafe {
            if libc::localtime_r(&seconds, parts.as_mut_ptr()).is_null() {
                return Days::default();
            }
            parts.assume_init()
        };
        // midnight `back` days before the day of the month `day`: mktime carries over
        let midnight = |day: i32, month: i32| {
            let mut tm = tm;
            (tm.tm_hour, tm.tm_min, tm.tm_sec, tm.tm_isdst) = (0, 0, 0, -1);
            (tm.tm_mday, tm.tm_mon) = (day, month);
            // SAFETY: `tm` is a whole value of this frame, which mktime may write.
            unsafe { libc::mktime(&mut tm) }
        };
        let (day, month) = (tm.tm_mday, tm.tm_mon);
        Days {
            from: [
                midnight(day, month),
                midnight(day - 1, month),
                midnight(day - 6, month),
                midnight(1, month),
                midnight(1, 0),
            ],
        }
    }

    fn section(&self, time: i64) -> u32 {
        let at = self.from.iter().position(|&from| time >= from);
        at.unwrap_or(self.from.len()) as u32
    }
}

/// The number of the section `entry` is in: sections stand in the order of their numbers.
pub(super) fn section(group: Group, entry: &Entry<'_>, days: &Days) -> u32 {
    1 + match group {
        Group::None => 0,
        Group::Kind => Category::of(entry.kind, entry.name) as u32,
        Group::Date => match entry.facts {
            // the disk's times are nanoseconds, the days seconds
            Some(facts) => days.section(facts.modified.div_euclid(1_000_000_000)),
            None => return UNKNOWN,
        },
        // a folder's own size says nothing
        Group::Size if entry.is_folder() => return FOLDERS,
        Group::Size => match entry.facts {
            Some(facts) => {
                SIZES.iter().take_while(|&&(under, _)| facts.size >= under).count() as u32
            }
            None => return UNKNOWN,
        },
        Group::Letter => {
            let name = entry.name.as_bytes();
            let name = name.strip_prefix(b".").unwrap_or(name);
            let mut folded = Vec::new();
            fold(&name[..name.len().min(8)], &mut folded);
            let first = folded.utf8_chunks().next().and_then(|chunk| chunk.valid().chars().next());
            match first {
                Some(c) if c.is_ascii_digit() => 1,
                Some(c) if c.is_alphabetic() => u32::from(c.to_uppercase().next().unwrap_or(c)),
                _ => 0,
            }
        }
    }
}

/// What the section is called.
pub(super) fn name(group: Group, section: u32) -> Cow<'static, str> {
    let fixed = match section {
        FOLDERS => "Folders",
        UNKNOWN => "Unknown",
        _ => {
            let at = section - 1;
            match group {
                Group::None => "",
                Group::Kind => Category::ALL.get(at as usize).map_or("", |c| c.many()),
                Group::Date => DATES.get(at as usize).copied().unwrap_or(""),
                Group::Size => SIZES.get(at as usize).map_or("", |&(_, said)| said),
                Group::Letter => match at {
                    0 => "Signs",
                    1 => "0 to 9",
                    _ => return char::from_u32(at).map_or_else(String::new, String::from).into(),
                },
            }
        }
    };
    fixed.into()
}

/// Whether the sections run the same way as the sort, so that turning the sort round turns
/// them too.
pub(super) fn follows(group: Group, sort: Sort) -> bool {
    matches!(
        (group, sort),
        (Group::Kind, Sort::Extension)
            | (Group::Date, Sort::Modified)
            | (Group::Size, Sort::Size)
            | (Group::Letter, Sort::Name)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_told_apart_by_midnights() {
        // noon in the middle of June, far from the clocks changing
        let now = 1_781_697_600;
        let days = Days::at(now);
        let ago = |back: i64| name(Group::Date, 1 + days.section(now - back * 86_400));
        assert_eq!(
            [0, 1, 5, 10, 60, 400].map(ago),
            ["Today", "Yesterday", "Last 7 days", "This month", "This year", "Earlier"]
        );
    }

    #[test]
    fn a_section_is_called_after_what_it_holds() {
        assert_eq!(name(Group::Kind, 1 + Category::Picture as u32), "Pictures");
        assert_eq!(name(Group::Size, 2), "100 kB to 10 MB");
        assert_eq!(name(Group::Letter, 1 + u32::from('\u{c4}')), "\u{c4}");
        assert_eq!(name(Group::Date, FOLDERS), "Folders");
    }
}
