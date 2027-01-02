//! Showing a file without opening it, and thumbnails.
//!
//! [`Preview`] is a widget that shows any file: tell it which with [`Preview::show`], and which
//! ones may come next with [`Preview::ahead`]. It reads and decodes in jobs of its own, so
//! nothing here waits on a disk. [`Thumbs`] makes the small pictures of a list or a grid, for
//! jobs of the app's; they are shared with the desktop's other programs.

mod alone;
mod bar;
mod blend;
mod book;
pub mod code;
mod contents;
pub mod cut;
mod doc;
mod epub;
mod find;
mod flow;
mod foot;
mod front;
mod header;
mod html;
pub mod kind;
mod load;
mod loupe;
mod markup;
mod maths;
pub mod media;
mod pages;
mod pdf;
pub mod play;
mod prose;
pub mod scroll;
mod select;
mod shelf;
mod signs;
mod stage;
mod strip;
mod tags;
pub mod text;
pub mod thumbs;
mod tones;
pub mod tool;
mod view;
mod viewer;

pub use alone::view;
pub use kind::Kind;
pub use load::kind_of;
pub use thumbs::{Edge, Thumb, Thumbs};
pub use tool::Failed;
pub use view::{Facts, IN_MEDIA, IN_PAPER, IN_VIEW, Preview, PreviewEvent, Types};
pub use viewer::{Viewer, ViewerEvent};
