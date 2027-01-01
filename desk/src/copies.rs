//! What was copied, asked of the program of xic that keeps it (`xic copies`), over a socket of its
//! own: a line for each question and each answer, and the bytes a line counts after it.
//! `xic/src/backend/copies/asker.rs` is the other side of this.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use crate::xic;

/// Longer than any line that is said.
const LINE: u64 = 256;
/// More than is ever kept of one copy. Whoever says it has more is not who was asked.
const MOST: usize = 256 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    /// A list of addresses, a line each.
    Files,
    Picture,
}

/// One copy, without its whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    pub id: u64,
    pub kind: Kind,
    /// By the clock on the wall, in seconds.
    pub when: u64,
    /// How many bytes all of it is.
    pub bytes: usize,
    /// Of a picture, in pixels; 0 where that is not known.
    pub size: [u32; 2],
    /// What it begins with, which of a short one is all. Nothing of a picture.
    pub begins: String,
}

impl Copy {
    /// Whether there is more of it than it begins with.
    pub fn has_more(&self) -> bool {
        self.begins.len() < self.bytes
    }
}

/// What is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Every copy there is, and each from now on.
    Follow,
    Whole(u64),
    /// Put it on the clipboard again.
    Take(u64),
    Forget(u64),
    Clear,
    /// Put this on the clipboard: a PNG.
    PutPicture(Vec<u8>),
    PutText(String),
}

/// What is said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// One that is the newest now. It may have been there before.
    Copy(Copy),
    Gone(u64),
    /// The one on the clipboard, if it is one of these.
    Now(Option<u64>),
    /// That were all of them: from here on it is news.
    All,
    Whole(u64, Vec<u8>),
    /// It is on the clipboard.
    Taken(u64),
    /// It was asked for and is not there any more.
    Lost(u64),
    Rules(Rules),
}

/// What is kept, as the user has set it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// So many at most; of 0 none is.
    pub most: u32,
    /// So long, in seconds; 0 until one logs out.
    pub lasts: u32,
}

/// The socket, beside that of xic.
pub fn socket(variable: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let xic = xic::socket(variable)?;
    let name = xic.file_stem()?.to_str()?;
    Some(xic.with_file_name(format!("{name}-copies.sock")))
}

pub struct Asker(UnixStream);

/// Waits for what is said next: for a thread of its own.
pub struct Teller(BufReader<UnixStream>);

/// An error is that nobody keeps the copies, or not for this program.
pub fn connect(socket: &Path) -> io::Result<(Asker, Teller)> {
    let stream = UnixStream::connect(socket)?;
    let other = stream.try_clone()?;
    Ok((Asker(stream), Teller(BufReader::new(other))))
}

impl Asker {
    /// Returns at once, but for what puts something large there.
    pub fn ask(&mut self, what: &Ask) -> io::Result<()> {
        self.0.write_all(&said(what))
    }
}

fn said(what: &Ask) -> Vec<u8> {
    let put = |kind: &str, bytes: &[u8]| {
        [format!("put {kind} {}\n", bytes.len()).as_bytes(), bytes].concat()
    };
    match what {
        Ask::Follow => b"follow\n".to_vec(),
        Ask::Whole(id) => format!("whole {id}\n").into_bytes(),
        Ask::Take(id) => format!("take {id}\n").into_bytes(),
        Ask::Forget(id) => format!("forget {id}\n").into_bytes(),
        Ask::Clear => b"clear\n".to_vec(),
        Ask::PutPicture(png) => put("image/png", png),
        Ask::PutText(text) => put("text/plain;charset=utf-8", text.as_bytes()),
    }
}

impl Teller {
    /// The next that is said. An error is that there will be no more.
    pub fn hear(&mut self) -> io::Result<Told> {
        hear(&mut self.0)
    }
}

fn hear(from: &mut impl BufRead) -> io::Result<Told> {
    let mut line = String::new();
    from.by_ref().take(LINE).read_line(&mut line)?;
    let Some(line) = line.strip_suffix('\n') else {
        return Err(io::ErrorKind::UnexpectedEof.into());
    };
    let unknown = || io::Error::other("said something unknown");
    let number = |text: &str| text.parse::<u64>().map_err(|_| unknown());
    let bytes = |from: &mut dyn BufRead, count: &str| -> io::Result<Vec<u8>> {
        let count = count.parse().ok().filter(|&c| c <= MOST).ok_or_else(unknown)?;
        // as it comes, and not all the room for it at once on the word of a line
        let mut bytes = Vec::new();
        from.take(count as u64).read_to_end(&mut bytes)?;
        if bytes.len() == count { Ok(bytes) } else { Err(io::ErrorKind::UnexpectedEof.into()) }
    };
    let words: Vec<&str> = line.split(' ').collect();
    Ok(match words[..] {
        ["copy", id, kind, when, all, w, h, begins] => {
            let begins = bytes(from, begins)?;
            Told::Copy(Copy {
                id: number(id)?,
                kind: match kind {
                    "text" => Kind::Text,
                    "files" => Kind::Files,
                    "picture" => Kind::Picture,
                    _ => return Err(unknown()),
                },
                when: number(when)?,
                bytes: all.parse().map_err(|_| unknown())?,
                size: [w.parse().map_err(|_| unknown())?, h.parse().map_err(|_| unknown())?],
                begins: String::from_utf8_lossy(&begins).into_owned(),
            })
        }
        ["gone", id] => Told::Gone(number(id)?),
        ["now", id] => Told::Now(Some(number(id)?).filter(|id| *id != 0)),
        ["all"] => Told::All,
        ["whole", id, all] => Told::Whole(number(id)?, bytes(from, all)?),
        ["taken", id] => Told::Taken(number(id)?),
        ["lost", id] => Told::Lost(number(id)?),
        ["rules", most, lasts] => {
            let small = |text: &str| text.parse().map_err(|_| unknown());
            Told::Rules(Rules { most: small(most)?, lasts: small(lasts)? })
        }
        _ => return Err(unknown()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_socket_is_beside_that_of_xic() {
        let of = |path: &'static str| {
            socket(|name| (name == "XIC_SOCKET").then(|| path.to_owned())).unwrap()
        };
        assert_eq!(
            of("/run/user/1000/xic-wayland-1.sock"),
            Path::new("/run/user/1000/xic-wayland-1-copies.sock")
        );
        assert_eq!(socket(|_| None), None);
    }

    #[test]
    fn what_is_said_is_heard_with_the_bytes_that_belong_to_it() {
        let words = b"copy 3 text 1700 9000 0 0 7\na\nb\xc3\xa5\n!\
copy 4 picture 1701 20 640 480 0\n\
now 3\nnow 0\nwhole 4 4\n\x89\n\0\nall\ngone 3\ntaken 4\nlost 9\nrules 0 600\n";
        let mut from = &words[..];
        let text = Copy {
            id: 3,
            kind: Kind::Text,
            when: 1700,
            bytes: 9000,
            size: [0, 0],
            begins: "a\nbå\n!".into(),
        };
        assert!(text.has_more());
        let picture = Copy {
            id: 4,
            kind: Kind::Picture,
            when: 1701,
            bytes: 20,
            size: [640, 480],
            begins: String::new(),
        };
        let all = [
            Told::Copy(text),
            Told::Copy(picture),
            Told::Now(Some(3)),
            Told::Now(None),
            Told::Whole(4, vec![0x89, b'\n', 0, b'\n']),
            Told::All,
            Told::Gone(3),
            Told::Taken(4),
            Told::Lost(9),
            Told::Rules(Rules { most: 0, lasts: 600 }),
        ];
        for told in all {
            assert_eq!(hear(&mut from).unwrap(), told);
        }
        assert!(hear(&mut from).is_err(), "that is the end");
    }

    #[test]
    fn what_makes_no_sense_ends_it() {
        for words in [
            "hello\n",
            "copy 1 song 1 1 0 0 0\n",
            "whole 1 99999999999\n",
            "whole 1 5\nabc",
            "now\n",
            "rules 5\n",
            "all",
            &"a".repeat(1000),
        ] {
            assert!(hear(&mut words.as_bytes()).is_err(), "{words:.20}");
        }
    }

    #[test]
    fn a_question_is_a_line_and_what_is_put_follows_it() {
        assert_eq!(said(&Ask::Take(7)), b"take 7\n");
        assert_eq!(said(&Ask::PutPicture(vec![1, 10, 2])), b"put image/png 3\n\x01\n\x02");
        assert_eq!(said(&Ask::PutText("å".into())), "put text/plain;charset=utf-8 2\nå".as_bytes());
    }
}
