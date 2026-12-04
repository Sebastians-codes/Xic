//! The descriptors a recorded client has sent. A shared memory file can grow
//! after it was sent (`wl_shm_pool.resize`), and the replay's stand-in must
//! then grow with it.

use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;

use super::Record;
use super::format::MOST_FD_SIZE;

/// The most descriptors followed per client; the oldest are let go, so that
/// recording does not use up our own.
const MOST_PER_CLIENT: usize = 32;

#[derive(Debug)]
struct Sent {
    number: u64,
    /// Which of the client's descriptors, counted from 0.
    fd: u32,
    file: File,
    size: u64,
}

#[derive(Debug, Default)]
pub struct Watched {
    sent: Vec<Sent>,
}

fn size(file: &File) -> io::Result<u64> {
    Ok(file.metadata()?.len().min(MOST_FD_SIZE))
}

impl Watched {
    /// Follows a newly received descriptor and returns its size.
    pub fn add(&mut self, number: u64, fd: &OwnedFd) -> io::Result<u64> {
        let file = File::from(fd.try_clone()?);
        let size = size(&file)?;
        let mut own = self.sent.iter().filter(|s| s.number == number);
        let next = own.next_back().map_or(0, |s| s.fd.wrapping_add(1));
        let count = self.sent.iter().filter(|s| s.number == number).count();
        if count >= MOST_PER_CLIENT
            && let Some(oldest) = self.sent.iter().position(|s| s.number == number)
        {
            self.sent.remove(oldest);
        }
        self.sent.push(Sent {
            number,
            fd: next,
            file,
            size,
        });
        Ok(size)
    }

    /// The records for whatever of a client's has grown since last asked.
    pub fn grown(&mut self, number: u64) -> io::Result<Vec<Record<'static>>> {
        let mut records = Vec::new();
        for sent in self.sent.iter_mut().filter(|s| s.number == number) {
            let now = size(&sent.file)?;
            if now > sent.size {
                sent.size = now;
                records.push(Record::Grown {
                    number,
                    fd: sent.fd,
                    size: now,
                });
            }
        }
        Ok(records)
    }

    pub fn forget(&mut self, number: u64) {
        self.sent.retain(|s| s.number != number);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::shm;

    #[test]
    fn growth_is_reported_once_under_the_descriptors_count() {
        let mut watched = Watched::default();
        let (first, second) = (shm::anonymous(8).unwrap(), shm::anonymous(8).unwrap());
        assert_eq!(watched.add(3, &first).unwrap(), 8);
        watched.add(3, &second).unwrap();
        assert!(watched.grown(3).unwrap().is_empty());
        File::from(second.try_clone().unwrap()).set_len(64).unwrap();
        let wanted = Record::Grown {
            number: 3,
            fd: 1,
            size: 64,
        };
        assert_eq!(watched.grown(3).unwrap(), [wanted]);
        assert!(watched.grown(3).unwrap().is_empty());
    }

    #[test]
    fn only_so_many_are_followed_and_a_gone_client_none() {
        let mut watched = Watched::default();
        let fd = shm::anonymous(1).unwrap();
        for _ in 0..MOST_PER_CLIENT + 5 {
            watched.add(1, &fd).unwrap();
        }
        assert_eq!(watched.sent.len(), MOST_PER_CLIENT);
        assert_eq!(watched.sent.last().map(|s| s.fd), Some(36));
        watched.forget(1);
        assert!(watched.sent.is_empty());
    }
}
