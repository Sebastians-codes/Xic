//! What a program in a terminal can know of the desktop it is on: what xic answers, which monitor
//! it is on, and the accents in use there. Every program that lives in xic is built with it, and
//! so has the same colours at the same moment. Without xic all of it says nothing, and that is no
//! error.
//!
//! To wear the desktop's accents a program keeps a [`Wearer`] and has a message of [`News`] for it:
//!
//! ```ignore
//! // where it starts
//! let title = desk::Title::new("pulse")?;
//! desk::follow(&ui, &title, Msg::Desk)?;
//! // in its `update`
//! Msg::Desk(news) => self.wearer.take(ui, news, Msg::Desk),
//! ```
//!
//! From then on the accent is the one of its theme, and [`shade::level`] and [`shade::mark`] are the
//! two others, each for what xiq has it for.

pub mod accent;
mod beat;
pub mod copies;
pub mod glide;
pub mod home;
pub mod shade;
pub mod sketch;
mod title;
mod wear;
pub mod xic;

pub use beat::Beat;
pub use title::Title;
pub use wear::{News, Wearer, follow};
