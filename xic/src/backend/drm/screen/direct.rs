//! Direct scanout: where one client buffer is all of a monitor's picture, the
//! display reads it where it is and nothing is drawn. The kernel is asked
//! first, without anything changing; where it would not take the buffer, the
//! picture is composed as ever.

use std::io;
use std::os::fd::{AsFd, AsRawFd};

use super::{Gpu, Screen};
use crate::backend::drm::card::Card;
use crate::backend::drm::flips::{Commit, Source};
use crate::backend::drm::{atomic::Pipe, uapi};
use crate::backend::nested::Presented;
use crate::config;
use crate::log::Level;
use crate::render::cpu::{self, Pixels};
use crate::render::scene::{self, Refused, Scene, SurfaceKey};
use crate::surface::dmabuf::{ABGR, ARGB, Dmabuf, XBGR, XRGB};

/// The most buffers whose verdict is remembered: a client's swapchain is a
/// few.
const MOST: usize = 8;

/// What asks the kernel about a client's buffer for a plane.
pub(super) trait Primary {
    /// A framebuffer of it.
    fn adopt(&self, dmabuf: &Dmabuf) -> io::Result<u32>;
    /// Whether the plane could flip to it now; nothing changes.
    fn test(&self, framebuffer: u32) -> io::Result<()>;
    fn remove(&self, framebuffer: u32);
}

/// The primary plane of a way on a card.
struct OnCard<'a> {
    card: &'a Card,
    pipe: Pipe,
}

/// The format a plane is given: its alpha, if it has one, does not count
/// where we scan a buffer out.
fn opaque(fourcc: u32) -> u32 {
    match fourcc {
        ARGB => XRGB,
        ABGR => XBGR,
        other => other,
    }
}

impl Primary for OnCard<'_> {
    fn adopt(&self, dmabuf: &Dmabuf) -> io::Result<u32> {
        let size = layout::Size {
            w: dmabuf.width,
            h: dmabuf.height,
        };
        let planes = dmabuf.planes.iter();
        let planes = planes.map(|p| (p.fd.as_fd(), p.offset, p.stride));
        let planes: Vec<_> = planes.collect();
        let format = opaque(dmabuf.fourcc);
        self.card.add_planes(size, format, dmabuf.modifier, &planes)
    }

    fn test(&self, framebuffer: u32) -> io::Result<()> {
        let request = self.pipe.flip(framebuffer, None);
        self.card.commit(&request, uapi::ATOMIC_TEST_ONLY, 0)
    }

    fn remove(&self, framebuffer: u32) {
        // Nothing to do about a failure: closing the card frees it.
        let _ = self.card.remove_framebuffer(framebuffer);
    }
}

/// What a buffer is, as the log names it: should the screen show garbage, it
/// tells which buffers do.
fn describe(dmabuf: &Dmabuf) -> String {
    let fourcc = dmabuf.fourcc.to_le_bytes();
    let planes = dmabuf.planes.iter();
    let planes: Vec<String> = planes
        .map(|p| format!("{}+{}", p.offset, p.stride))
        .collect();
    let first = dmabuf.planes.first().map(|p| p.fd.as_raw_fd());
    let said = first.and_then(|fd| std::fs::read_to_string(format!("/proc/self/fdinfo/{fd}")).ok());
    let said = said.unwrap_or_default();
    let field = |name: &str| {
        let line = said.lines().find_map(|l| l.strip_prefix(name));
        line.map_or("?", str::trim)
    };
    format!(
        "{} {}x{} modifier {:#018x}, planes (offset+stride) {}, {} bytes from {}",
        String::from_utf8_lossy(&fourcc),
        dmabuf.width,
        dmabuf.height,
        dmabuf.modifier,
        planes.join(" "),
        field("size:"),
        field("exp_name:"),
    )
}

/// Why a monitor's picture is composed though a fullscreen client shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Why {
    /// No fullscreen window has the focus, the screen is locked, or direct
    /// scanout is switched off (`Mod+Shift+D`, `xic set direct-scanout`).
    Off,
    /// The picture is more than one client buffer as it is.
    Scene(Refused),
    /// The kernel would not take the buffer for the plane (logged with it).
    Kernel,
}

impl std::fmt::Display for Why {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Why::Off => write!(
                f,
                "no fullscreen window has the focus, or it is locked or off"
            ),
            Why::Scene(refused) => write!(f, "{refused}"),
            Why::Kernel => write!(f, "the plane does not take the buffer"),
        }
    }
}

/// Whether `then` and `now` say the same, sizes aside: a window growing in
/// is one story, not one a frame.
fn same(then: Option<Why>, now: Option<Why>) -> bool {
    use std::mem::discriminant as kind;
    match (then, now) {
        (Some(Why::Scene(a)), Some(Why::Scene(b))) => kind(&a) == kind(&b),
        (a, b) => a.map(|w| kind(&w)) == b.map(|w| kind(&w)),
    }
}

#[derive(Debug)]
struct Known {
    serial: u64,
    /// `None` once there is none to be had, or it was let go.
    framebuffer: Option<u32>,
    refused: bool,
}

/// What a screen keeps for scanning clients' buffers out.
#[derive(Default)]
pub(super) struct Direct {
    /// The buffers asked about, the one used last at the end.
    known: Vec<Known>,
    /// The picture last shown this way, without what lay over it.
    holds: Scene,
    /// The one to show, reused.
    base: Scene,
    /// The last commit was of a client's buffer.
    pub(super) scanning: bool,
    /// Why the last picture was composed; `None` if it was scanned out or
    /// nothing was said yet.
    why: Option<Why>,
}

impl Direct {
    /// The framebuffer of `dmabuf`, made and tried if it is new; `None` if
    /// the plane does not take it. Those of `held` are on screen or on their
    /// way there; `of` says whose it is.
    pub(super) fn framebuffer(
        &mut self,
        plane: &impl Primary,
        dmabuf: &Dmabuf,
        held: [Option<u64>; 2],
        of: &str,
    ) -> Option<u32> {
        let serial = dmabuf.serial;
        if let Some(at) = self.known.iter().position(|k| k.serial == serial) {
            let known = self.known.remove(at);
            let found = known.framebuffer.filter(|_| !known.refused);
            let done = known.refused || found.is_some();
            if done {
                self.known.push(known);
                return found;
            }
        }
        let made = plane.adopt(dmabuf).and_then(|framebuffer| {
            let tried = plane.test(framebuffer);
            if tried.is_err() {
                plane.remove(framebuffer);
            }
            tried.map(|()| framebuffer)
        });
        let framebuffer = match made {
            Ok(framebuffer) => {
                crate::log!(
                    Level::Info,
                    "{of}'s buffer can be scanned out: {}",
                    describe(dmabuf)
                );
                Some(framebuffer)
            }
            // The display is not ours just now: nothing is learnt.
            Err(e) if e.raw_os_error() == Some(libc::EACCES) => return None,
            Err(e) => {
                crate::log!(
                    Level::Info,
                    "{of}'s buffer cannot be scanned out, it is composed: {e}: {}",
                    describe(dmabuf)
                );
                None
            }
        };
        self.remember(
            plane,
            held,
            Known {
                serial,
                framebuffer,
                refused: framebuffer.is_none(),
            },
        );
        framebuffer
    }

    fn remember(&mut self, plane: &impl Primary, held: [Option<u64>; 2], known: Known) {
        if self.known.len() >= MOST {
            let free = |k: &Known| !held.contains(&Some(k.serial));
            if let Some(at) = self.known.iter().position(free)
                && let Some(framebuffer) = self.known.remove(at).framebuffer
            {
                plane.remove(framebuffer);
            }
        }
        self.known.push(known);
    }

    /// The framebuffers held.
    pub(super) fn framebuffers(&self) -> impl Iterator<Item = u32> {
        self.known.iter().filter_map(|k| k.framebuffer)
    }

    /// The framebuffer of the buffer of `serial`, if one is held.
    pub(super) fn of(&self, serial: u64) -> Option<u32> {
        let found = self.known.iter().find(|k| k.serial == serial);
        found.and_then(|k| k.framebuffer)
    }

    /// The kernel would not flip to it after all. Its framebuffer may be on
    /// screen: it goes with the others.
    pub(super) fn refuse(&mut self, serial: u64) {
        if let Some(known) = self.known.iter_mut().find(|k| k.serial == serial) {
            known.refused = true;
        }
    }

    pub(super) fn refused(&self, serial: u64) -> bool {
        self.known.iter().any(|k| k.serial == serial && k.refused)
    }

    /// No client's buffer is on screen or on its way: their framebuffers,
    /// which hold the clients' memory, are let go. What was refused stays
    /// known.
    pub(super) fn retire(&mut self, plane: &impl Primary) {
        for known in &mut self.known {
            if let Some(framebuffer) = known.framebuffer.take() {
                plane.remove(framebuffer);
            }
        }
        self.known.retain(|k| k.refused);
    }
}

impl Screen {
    fn primary<'a>(&self, card: &'a Card) -> OnCard<'a> {
        OnCard {
            card,
            pipe: self.plan.pipe,
        }
    }

    /// Notes why the picture is composed, or with `None` that it is scanned
    /// out, saying so in the log when that changes, sizes aside.
    pub(super) fn composed_because(&mut self, why: Option<Why>) {
        let told = same(self.direct.why, why);
        self.direct.why = why;
        if told {
            return;
        }
        match why {
            Some(why) => crate::log!(Level::Info, "{}: composed: {why}", self.way()),
            None => crate::log!(
                Level::Info,
                "{}: a client's buffer is scanned out",
                self.way()
            ),
        }
    }

    /// Shows the buffer that is all of `scene` as it is, if there is one and
    /// the plane takes it; `None` if the picture is to be composed.
    pub(super) fn directly(
        &mut self,
        gpu: &mut Gpu,
        card: &Card,
        scene: &Scene,
        again: bool,
        pixels: &mut impl Pixels,
    ) -> io::Result<Option<Presented>> {
        // A mode set is made with an image of ours.
        if self.flips.modeset_due() {
            return Ok(None);
        }
        let mut base = std::mem::take(&mut self.direct.base);
        base.copy_from(scene);
        let found = scene::why_not(scene, |key| pixels.image(key));
        let shown = match found {
            Ok(key) => {
                self.nothing_above();
                self.straight(gpu, card, (&base, key), again, pixels)
            }
            // Or with what lies over it on a plane of its own.
            Err(refused) => match self.aside(card, scene, &mut base, pixels) {
                Some(key) => self.straight(gpu, card, (&base, key), again, pixels),
                None => {
                    self.composed_because(Some(Why::Scene(refused)));
                    Ok(None)
                }
            },
        };
        self.direct.base = base;
        shown
    }

    /// Shows the buffer of surface `key`, which is all of `scene`.
    fn straight(
        &mut self,
        gpu: &mut Gpu,
        card: &Card,
        (scene, key): (&Scene, SurfaceKey),
        again: bool,
        pixels: &mut impl Pixels,
    ) -> io::Result<Option<Presented>> {
        let Some(dmabuf) = pixels.dmabuf(key) else {
            self.composed_because(Some(Why::Scene(Refused::NotDmabuf)));
            return Ok(None);
        };
        let serial = dmabuf.serial;
        let front = match self.flips.front() {
            Some(Source::Client { serial, .. }) => Some(serial),
            _ => None,
        };
        if front == Some(serial) && self.vrr.change().is_none() {
            cpu::damage(Some(&self.direct.holds), scene, &mut self.changed);
            if self.changed.is_empty() && (self.wait_above(again) || !again) {
                self.want = false;
                return Ok(Some(Presented::Done));
            }
        }
        // Nothing is on its way while another picture can be made.
        let primary = self.primary(card);
        let found = self
            .direct
            .framebuffer(&primary, dmabuf, [front, None], pixels.app_of(key));
        if found.is_none() {
            self.composed_because(Some(Why::Kernel));
            return Ok(None);
        }
        self.composed_because(None);
        let Some(lent) = pixels.lend(key) else {
            return Ok(None);
        };
        let mut commit = self.flips.picture(Source::Client { serial, lent }, again);
        commit.tear = config::TEARING && scene.fullscreen && pixels.tears(key);
        let shown = self.commit(gpu, card, &[], commit, false)?;
        if self.direct.refused(serial) {
            return Ok(None);
        }
        if shown == Presented::Done {
            self.direct.holds.copy_from(scene);
        }
        Ok(Some(self.made(commit, shown)))
    }

    /// A flip to a client's buffer was refused, though its test passed. If
    /// it changed the refresh rate's way too, that is taken to be why;
    /// else the buffer is composed from now on.
    pub(super) fn refused_directly(&mut self, serial: u64, error: &io::Error) {
        crate::log!(
            Level::Warn,
            "{}: a flip to a client's buffer was refused: {error}",
            self.way()
        );
        match self.vrr.change() {
            Some(_) => self.vrr.refused(),
            None => self.direct.refuse(serial),
        }
        (self.want, self.refused) = (true, false);
    }

    /// Notes what a commit that went through shows, for the log.
    pub(super) fn went(&mut self, commit: Commit) {
        if commit.source == Source::Kept {
            return;
        }
        let scanning = matches!(commit.source, Source::Client { .. });
        if scanning != std::mem::replace(&mut self.direct.scanning, scanning) {
            let what = match scanning {
                true => "scanout of a client's buffer, nothing is composed",
                false => "composing again",
            };
            crate::log!(Level::Info, "{}: {what}", self.way());
        }
    }

    /// A flip is done: with an image of ours on screen, the clients'
    /// framebuffers go.
    pub fn flipped(&mut self, card: &Card) {
        if matches!(self.flips.front(), Some(Source::Image(_))) {
            let primary = self.primary(card);
            self.direct.retire(&primary);
        }
    }

    /// Lets every client's framebuffer go.
    pub(super) fn let_clients_go(&mut self, card: &Card) {
        let primary = self.primary(card);
        self.direct.retire(&primary);
    }
}

#[cfg(test)]
mod tests;
