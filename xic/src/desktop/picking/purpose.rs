//! What something is picked for, and what a picked thing then means.

use super::super::sharing::Wanted;
use super::{Desktop, Picking, Recorded, Taken};

/// What is done with what is picked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum Purpose {
    /// Saved as a picture.
    Shot,
    Record,
    /// Given to a program that asked for something to share.
    Share(Wanted),
}

impl Picking {
    /// What is being picked for, if anything.
    pub(in crate::desktop) fn purpose(&self) -> Option<&Purpose> {
        self.open.as_ref().map(|open| &open.purpose)
    }
}

impl Desktop {
    /// What picking `taken` means, if it was to be recorded.
    pub(super) fn to_record(&self, taken: Taken) -> Option<Recorded> {
        self.picking.purpose().filter(|&p| *p == Purpose::Record)?;
        Some(match taken {
            Taken::Monitor(number) => Recorded::Monitor(number),
            Taken::Region { monitor, rect } => Recorded::Region { monitor, rect },
            Taken::Window(number) => Recorded::Window(self.target(number)?),
        })
    }
}
