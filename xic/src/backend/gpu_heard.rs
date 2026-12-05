//! When the loop must watch for the GPU to finish a frame: whoever waits on
//! it, the nested window's and the terminal's backends alike. Pure.

/// Who waits for the frame the GPU is drawing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Waiting {
    /// A picture's commit or flip waits for it.
    pub commit: bool,
    /// The next frame waits: the GPU was still busy when it was due.
    pub blocked: bool,
    /// The GPU copies from clients' memory, which they get back after.
    pub copying: bool,
    /// The frame reads clients' dmabufs with no fence to tell them when it
    /// is done: the buffers they let go meanwhile wait for it.
    pub reading: bool,
}

/// Whether the frame's end is to be watched for.
pub fn watched(waiting: Waiting) -> bool {
    waiting.commit || waiting.blocked || waiting.copying || waiting.reading
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_a_frame_that_reads_clients_dmabufs_as_one_to_watch() {
        let reading = Waiting {
            reading: true,
            ..Waiting::default()
        };
        // Else what clients let go waits for a next frame, which a client
        // out of buffers never brings.
        assert!(watched(reading));
    }

    #[test]
    fn rejects_a_frame_nobody_waits_for() {
        assert!(!watched(Waiting::default()));
    }

    #[test]
    fn accepts_each_other_waiter() {
        let each = [
            Waiting {
                commit: true,
                ..Waiting::default()
            },
            Waiting {
                blocked: true,
                ..Waiting::default()
            },
            Waiting {
                copying: true,
                ..Waiting::default()
            },
        ];
        assert!(each.into_iter().all(watched));
    }
}
