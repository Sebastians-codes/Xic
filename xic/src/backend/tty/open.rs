//! Getting the display to run on: the card is chosen by what it shows, and
//! taken from logind, or, while xic reads no input of its own, opened as it
//! is on a terminal whose keyboard and switching stay the console's.

use std::io;
use std::path::Path;

use crate::backend::drm::card::Card;
use crate::backend::drm::vt::{self, Terminal};
use crate::backend::drm::{Drm, plan};
use crate::backend::drm_node::DrmNode;
use crate::backend::nested::kept_folder;
use crate::backend::session::Session;
use crate::session::Device;

/// What to open.
#[derive(Debug, Default)]
pub struct Wanted<'a> {
    /// Open the card ourselves and see to the terminal, without logind.
    pub direct: bool,
    /// The card, as `/dev/dri/card2`, and the connector, as `eDP-2`; else the
    /// best there is.
    pub card: Option<&'a Path>,
    pub connector: Option<&'a str>,
    pub session: Option<String>,
    /// The system bus, where not the usual one.
    pub bus: Option<&'a str>,
}

/// The display, and the session it was taken through, which has to outlive
/// it.
pub struct Display {
    pub drm: Drm,
    pub session: Option<Session>,
}

/// A node's numbers as logind names devices.
pub fn device(node: DrmNode) -> Device {
    Device {
        major: node.major as u32,
        minor: node.minor as u32,
    }
}

pub fn open(wanted: Wanted<'_>) -> io::Result<Display> {
    let kept = kept_folder();
    if wanted.direct {
        let terminal = Terminal::take()?;
        vt::restore_on_panic();
        let (path, card, plans) = plan::find(wanted.card, wanted.connector)?;
        let found = (path.as_path(), card, plans);
        let drm = Drm::new(found, kept.as_deref(), Some(terminal), wanted.connector)?;
        return Ok(Display { drm, session: None });
    }
    let who = super::whoami(wanted.session)?;
    let mut session = super::session(wanted.bus, &who)?;
    let (path, looked, plans) = plan::find(wanted.card, wanted.connector)?;
    // A card opened while nobody holds its display holds it: ours has to be
    // let go before logind gives its own the display.
    drop(looked);
    let (descriptor, paused) = session.take_now(device(DrmNode::of(&path)?))?;
    if paused {
        return Err(io::Error::other("this terminal is not on screen"));
    }
    let card = Card::given(descriptor)?;
    card.use_atomic()?;
    let found = (path.as_path(), card, plans);
    let drm = Drm::new(found, kept.as_deref(), None, wanted.connector)?;
    Ok(Display {
        drm,
        session: Some(session),
    })
}
