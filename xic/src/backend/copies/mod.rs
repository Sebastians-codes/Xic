//! `xic copies`: the program xic starts with the session to remember what is
//! copied, with a trusted connection. It alone hears of every copy (`board`),
//! keeps them in memory (`store`) and tells the program that shows them, over
//! a socket of its own (`asker`).

mod asker;
mod store;

use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::board::{Board, Heard, Offer, Paste};
use super::control::{ControlSocket, peer};
use super::cpu_time::monotonic;
use super::poll::PollSet;
use super::trusted;
use crate::config::{COPIES_ASKERS, COPIES_VARIABLE, COPY_BYTES};
use crate::log::Level;
use asker::{Ask, Asker};
use store::{Form, Store};

/// How long a program may take to hand over what was copied.
const PATIENCE: Duration = Duration::from_secs(10);
/// How many ask at once, and paste at once; of more the oldest is given up.
const ASKERS: usize = 16;
const PASTES: usize = 64;
/// The longest until it looks whether a copy was kept long enough.
const LOOKS: Duration = Duration::from_secs(600);

/// The socket of the xic whose Wayland socket is `display`.
pub fn path(directory: &Path, display: &str) -> PathBuf {
    directory.join(format!("xic-{display}-copies.sock"))
}

/// A copy on its way here.
struct Coming {
    offer: Offer,
    forms: Vec<Part>,
    until: Duration,
}

struct Part {
    kind: String,
    from: File,
    bytes: Vec<u8>,
    whole: bool,
}

impl Part {
    /// Reads what there is so far. An error says that it is not to be had.
    fn go_on(&mut self) -> io::Result<()> {
        let mut some = [0; 1 << 16];
        while !self.whole {
            match self.from.read(&mut some) {
                Ok(0) => self.whole = true,
                Ok(read) => self.bytes.extend_from_slice(&some[..read]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
            if self.bytes.len() > COPY_BYTES {
                return Err(io::ErrorKind::FileTooLarge.into());
            }
        }
        Ok(())
    }
}

struct Keeper {
    board: Board,
    socket: ControlSocket,
    store: Store,
    coming: Option<Coming>,
    askers: Vec<Asker>,
    /// What was put on the clipboard from here, by its source.
    offered: Vec<(u32, Vec<Form>)>,
    pastes: Vec<Paste>,
    /// Which is on the clipboard, if it is one of ours.
    now: Option<u64>,
    /// What had it is gone: where nobody offers it any more, it is offered from
    /// here. Who empties it on purpose, as some do with a password, wants
    /// nothing put there again.
    left: bool,
}

/// Seconds by the clock on the wall.
fn wall() -> u64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

/// Whether `program` may ask: one of ours, installed beside `xic`, or one that is
/// named to be tried. A program that means to can still get in by way of one
/// of these; this keeps out whoever merely finds the socket.
fn is_known(program: &Path, xic: &Path, tried: &[PathBuf]) -> bool {
    // So the kernel names one that was replaced since it was started.
    let program = program.to_string_lossy();
    let program = Path::new(program.trim_end_matches(" (deleted)"));
    let ours = |name: &&str| Some(program) == xic.parent().map(|dir| dir.join(name)).as_deref();
    tried.iter().any(|tried| tried == program) || COPIES_ASKERS.iter().any(ours)
}

fn may_ask(stream: &UnixStream) -> bool {
    let asks = || -> io::Result<PathBuf> {
        let process = peer::process(stream.as_fd())?;
        fs::read_link(format!("/proc/{process}/exe"))
    };
    let tried = std::env::var_os(COPIES_VARIABLE).unwrap_or_default();
    let tried: Vec<_> = std::env::split_paths(&tried).collect();
    let program = asks();
    let known = match (&program, std::env::current_exe()) {
        (Ok(program), Ok(xic)) => is_known(program, &xic, &tried),
        _ => false,
    };
    if !known {
        crate::log!(Level::Warn, "the copies are not for {program:?}");
    }
    known
}

/// Remembers what is copied until xic is gone.
pub fn run() -> io::Result<()> {
    let set = |name| std::env::var_os(name).filter(|v| !v.is_empty());
    let (Some(folder), Some(display)) = (set("XDG_RUNTIME_DIR"), set("WAYLAND_DISPLAY")) else {
        return Err(io::Error::other("only xic can start this"));
    };
    let path = path(Path::new(&folder), &display.to_string_lossy());
    let mut board = Board::open(trusted::given()?)?;
    board.follow_rules()?;
    Keeper {
        board,
        socket: ControlSocket::bind(path)?,
        store: Store::default(),
        coming: None,
        askers: Vec::new(),
        offered: Vec::new(),
        pastes: Vec::new(),
        now: None,
        left: false,
    }
    .serve()
}

impl Keeper {
    fn serve(mut self) -> io::Result<()> {
        let mut set = PollSet::default();
        loop {
            while let Some(heard) = self.board.heard() {
                self.hear(heard)?;
            }
            self.forget_old()?;
            self.pastes.retain_mut(Paste::go_on);
            self.askers.retain_mut(|asker| asker.go_on().is_ok());
            set.clear();
            self.board.watch(&mut set);
            set.watch(self.socket.as_fd(), false);
            for asker in &self.askers {
                set.watch(asker.as_fd(), asker.is_behind());
            }
            let asking = self.askers.len();
            let parts = self.coming.iter().flat_map(|c| &c.forms);
            for part in parts.filter(|p| !p.whole) {
                set.watch(part.from.as_fd(), false);
            }
            let first_paste = set.len();
            for paste in &self.pastes {
                set.watch_unread(paste.as_fd(), true);
            }
            let until = self.coming.as_ref().map(|c| c.until);
            let handed = until.map(|until| until.saturating_sub(monotonic()));
            // That runs by the clock on the wall, which goes on in standby.
            let old = self.store.until_next(wall()).map(Duration::from_secs);
            let old = old.map(|old| old.clamp(Duration::from_secs(1), LOOKS));
            set.wait(handed.into_iter().chain(old).min())?;
            if set.readable(0) && !self.board.read()? {
                return Ok(());
            }
            if (2 + asking..first_paste).any(|at| set.readable(at)) || until.is_some() {
                self.take_in()?;
            }
            let said: Vec<usize> = (0..asking).filter(|at| set.readable(2 + at)).collect();
            self.listen(&said)?;
            if set.readable(1) {
                self.let_in()?;
            }
        }
    }

    fn hear(&mut self, heard: Heard) -> io::Result<()> {
        match heard {
            Heard::Copied(offer) => self.copied(offer),
            Heard::Paste { source, kind, into } => {
                let of = self.offered.iter().find(|(s, _)| *s == source);
                if let Some(bytes) = of.and_then(|(_, forms)| store::pasted(forms, &kind)) {
                    if self.pastes.len() == PASTES {
                        self.pastes.remove(0);
                    }
                    self.pastes.push(Paste::new(into, Arc::clone(bytes))?);
                }
                Ok(())
            }
            Heard::Rules(rules) => {
                for id in self.store.obey(rules, wall()) {
                    self.forgotten(id);
                }
                self.tell(asker::says_rules(rules));
                Ok(())
            }
            Heard::Left => {
                self.left = true;
                Ok(())
            }
            Heard::Replaced(source) => {
                self.offered.retain(|(s, _)| *s != source);
                Ok(())
            }
        }
    }

    /// Something else is on the clipboard: has it handed over, if it is to be
    /// kept.
    fn copied(&mut self, offer: Option<Offer>) -> io::Result<()> {
        if let Some(before) = self.coming.take() {
            self.board.let_go(&before.offer)?;
        }
        let left = std::mem::take(&mut self.left);
        let Some(offer) = offer else {
            let last = self.now.filter(|_| left).and_then(|id| self.store.get(id));
            if let Some(forms) = last.map(|copy| copy.forms.clone()) {
                return self.offer(forms);
            }
            self.is_now(None);
            return Ok(());
        };
        if offer.kinds.iter().any(|k| k == store::OURS) {
            return self.board.let_go(&offer);
        }
        self.is_now(None);
        // What is not to be kept is not so much as read.
        if self.store.rules().most == 0 {
            return self.board.let_go(&offer);
        }
        let mut forms = Vec::new();
        for kind in store::wanted(&offer.kinds) {
            forms.push(Part {
                kind: kind.to_owned(),
                from: self.board.read_as(&offer, kind)?,
                bytes: Vec::new(),
                whole: false,
            });
        }
        if forms.is_empty() {
            return self.board.let_go(&offer);
        }
        self.coming = Some(Coming {
            offer,
            forms,
            until: monotonic() + PATIENCE,
        });
        Ok(())
    }

    /// Forgets what was kept long enough. If that is on the clipboard still, it
    /// is gone from there too: whoever wants it forgotten wants that.
    fn forget_old(&mut self) -> io::Result<()> {
        for id in self.store.outlived(wall()) {
            let there = self.now == Some(id);
            self.forgotten(id);
            if there {
                self.board.clear()?;
            }
        }
        Ok(())
    }

    /// Reads on what is handed over, and keeps it once all is there.
    fn take_in(&mut self) -> io::Result<()> {
        let Some(mut coming) = self.coming.take() else {
            return Ok(());
        };
        // One form that is not to be had leaves the others.
        coming.forms.retain_mut(|part| {
            let read = part.go_on();
            let failed = read.as_ref().err();
            failed.inspect(|e| crate::log!(Level::Info, "{} of a copy: {e}", part.kind));
            read.is_ok()
        });
        if !coming.forms.iter().all(|p| p.whole) && monotonic() < coming.until {
            self.coming = Some(coming);
            return Ok(());
        }
        self.board.let_go(&coming.offer)?;
        let parts = coming.forms.into_iter().filter(|p| p.whole);
        let forms = parts.map(|p| Form {
            kind: p.kind,
            bytes: Arc::new(p.bytes),
        });
        self.keep(forms.collect());
        Ok(())
    }

    /// Remembers a copy, which is the one on the clipboard, and tells of it.
    fn keep(&mut self, forms: Vec<Form>) -> Option<u64> {
        let added = self.store.add(forms, wall())?;
        let told = self.store.get(added.id).map(asker::told);
        self.tell(told.unwrap_or_default());
        for gone in added.gone {
            self.tell(format!("gone {gone}\n").into_bytes());
        }
        self.is_now(Some(added.id));
        Some(added.id)
    }

    /// Tells whoever follows.
    fn tell(&mut self, what: Vec<u8>) {
        let what = Arc::new(what);
        for asker in self.askers.iter_mut().filter(|a| a.follows) {
            asker.tell(Arc::clone(&what));
        }
    }

    fn is_now(&mut self, now: Option<u64>) {
        if self.now != now {
            self.now = now;
            self.tell(says_now(now));
        }
    }

    fn let_in(&mut self) -> io::Result<()> {
        while let Some(stream) = self.socket.accept()? {
            if !may_ask(&stream) {
                continue;
            }
            if self.askers.len() == ASKERS {
                self.askers.remove(0);
            }
            self.askers.push(Asker::new(stream));
        }
        Ok(())
    }

    /// Answers those of the askers that said something.
    fn listen(&mut self, said: &[usize]) -> io::Result<()> {
        let mut asks = Vec::new();
        let mut ended = Vec::new();
        for &at in said {
            if self.askers[at].listen(&mut asks).is_err() {
                ended.push(at);
            }
            for ask in asks.drain(..) {
                self.answer(at, ask)?;
            }
        }
        for at in ended.into_iter().rev() {
            self.askers.remove(at);
        }
        Ok(())
    }

    fn answer(&mut self, at: usize, ask: Ask) -> io::Result<()> {
        match ask {
            Ask::Follow => {
                let asker = &mut self.askers[at];
                asker.follows = true;
                // The oldest first, as they came: each is the newest then.
                for copy in self.store.iter().rev() {
                    asker.tell(asker::told(copy));
                }
                asker.tell(asker::says_rules(self.store.rules()));
                asker.tell(says_now(self.now));
                asker.tell(b"all\n".to_vec());
            }
            Ask::Whole(id) => match self.store.get(id) {
                Some(copy) => {
                    let bytes = copy.whole();
                    let line = format!("whole {id} {}\n", bytes.len());
                    self.askers[at].tell(line.into_bytes());
                    self.askers[at].tell(Arc::clone(bytes));
                }
                None => self.lost(at, id),
            },
            Ask::Take(id) => match self.store.touch(id, wall()) {
                Some(copy) => {
                    let (forms, told) = (copy.forms.clone(), asker::told(copy));
                    self.offer(forms)?;
                    self.tell(told);
                    self.is_now(Some(id));
                    self.askers[at].tell(format!("taken {id}\n").into_bytes());
                }
                None => self.lost(at, id),
            },
            Ask::Forget(id) => {
                if self.store.forget(id) {
                    self.forgotten(id);
                }
            }
            Ask::Clear => {
                for id in self.store.clear() {
                    self.forgotten(id);
                }
            }
            Ask::Put(form) => {
                let forms = vec![form];
                self.offer(forms.clone())?;
                let id = self.keep(forms).unwrap_or(0);
                self.askers[at].tell(format!("taken {id}\n").into_bytes());
            }
        }
        Ok(())
    }

    fn lost(&mut self, at: usize, id: u64) {
        self.askers[at].tell(format!("lost {id}\n").into_bytes());
    }

    /// It is still on the clipboard if it was, but it is no more one of ours.
    fn forgotten(&mut self, id: u64) {
        self.tell(format!("gone {id}\n").into_bytes());
        if self.now == Some(id) {
            self.is_now(None);
        }
    }

    /// Puts `forms` on the clipboard; once this returns they are there.
    fn offer(&mut self, forms: Vec<Form>) -> io::Result<()> {
        if let Some(before) = self.coming.take() {
            self.board.let_go(&before.offer)?;
        }
        let source = self.board.copy(store::offered(&forms))?;
        self.offered.push((source, forms));
        self.board.round_trip()
    }
}

fn says_now(now: Option<u64>) -> Vec<u8> {
    format!("now {}\n", now.unwrap_or(0)).into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_only_our_own_programs_beside_xic_and_the_one_to_be_tried() {
        let (xic, tried) = (Path::new("/home/me/bin/xic"), Path::new("/src/copies"));
        let both = ["/src/shots".into(), tried.into()];
        let known = |program: &str| is_known(Path::new(program), xic, &both);
        for ours in ["copies", "shots", "copies (deleted)"] {
            assert!(known(&format!("/home/me/bin/{ours}")), "{ours}");
        }
        assert!(known("/src/copies") && known("/src/shots"));
        for other in [
            "/usr/bin/cat",
            "/home/me/bin/xic",
            "/tmp/copies",
            "copies",
            "",
        ] {
            assert!(!known(other), "{other}");
        }
        assert!(!is_known(tried, xic, &[]));
    }
}
