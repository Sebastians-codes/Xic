//! Object id allocation and reuse, in the order libwayland expects: the id
//! freed last is taken first, and a new id is only the next unused one,
//! because a libwayland peer rejects gaps. It does not know what the objects
//! are.

/// The display is object 1 and exists from the start.
pub const FIRST_CLIENT_ID: u32 = 2;
pub const LAST_CLIENT_ID: u32 = 0xfeff_ffff;
pub const FIRST_SERVER_ID: u32 = 0xff00_0000;
pub const LAST_SERVER_ID: u32 = u32::MAX;

/// `release` was given an id that is not allocated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotAllocated(pub u32);

/// The ids one side of a connection hands out.
#[derive(Debug)]
pub struct Ids {
    first: u32,
    last: u32,
    /// Whether each id taken so far is in use, from `first` up.
    live: Vec<bool>,
    free: Vec<u32>,
}

impl Ids {
    /// A client's ids; it releases one when `wl_display.delete_id` names it.
    pub fn client() -> Self {
        Self::range(FIRST_CLIENT_ID, LAST_CLIENT_ID)
    }

    /// The server's ids, for objects it creates itself.
    pub fn server() -> Self {
        Self::range(FIRST_SERVER_ID, LAST_SERVER_ID)
    }

    fn range(first: u32, last: u32) -> Self {
        Ids {
            first,
            last,
            live: Vec::new(),
            free: Vec::new(),
        }
    }

    /// The id for a new object; `None` when the range is used up.
    pub fn allocate(&mut self) -> Option<u32> {
        if let Some(id) = self.free.pop() {
            let index = self.index(id)?;
            self.live[index] = true;
            return Some(id);
        }
        let offset = u32::try_from(self.live.len()).ok()?;
        let id = self
            .first
            .checked_add(offset)
            .filter(|&id| id <= self.last)?;
        self.live.push(true);
        Some(id)
    }

    pub fn release(&mut self, id: u32) -> Result<(), NotAllocated> {
        match self.index(id) {
            Some(index) if self.live[index] => {
                self.live[index] = false;
                self.free.push(id);
                Ok(())
            }
            _ => Err(NotAllocated(id)),
        }
    }

    /// The slot of an id taken before.
    fn index(&self, id: u32) -> Option<usize> {
        let index = usize::try_from(id.checked_sub(self.first)?).ok()?;
        (index < self.live.len()).then_some(index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(ids: &mut Ids, count: usize) -> Vec<u32> {
        (0..count).map(|_| ids.allocate().unwrap()).collect()
    }

    #[test]
    fn counts_up_without_gaps() {
        assert_eq!(take(&mut Ids::client(), 4), [2, 3, 4, 5]);
        let server = take(&mut Ids::server(), 2);
        assert_eq!(server, [0xff00_0000, 0xff00_0001]);
    }

    #[test]
    fn reuses_the_last_freed_id_first_before_taking_a_new_one() {
        let mut ids = Ids::client();
        take(&mut ids, 4);
        ids.release(3).unwrap();
        ids.release(5).unwrap();
        ids.release(2).unwrap();
        assert_eq!(take(&mut ids, 5), [2, 5, 3, 6, 7]);
    }

    #[test]
    fn accepts_releasing_a_live_id_again_after_reuse() {
        let mut ids = Ids::client();
        take(&mut ids, 1);
        for _ in 0..3 {
            assert_eq!(ids.release(2), Ok(()));
            assert_eq!(ids.allocate(), Some(2));
        }
    }

    #[test]
    fn rejects_releasing_what_is_not_allocated() {
        let mut ids = Ids::client();
        take(&mut ids, 2);
        ids.release(2).unwrap();
        for id in [0, 1, 2, 4, FIRST_SERVER_ID, u32::MAX] {
            assert_eq!(ids.release(id), Err(NotAllocated(id)), "{id}");
        }
        assert_eq!(take(&mut ids, 2), [2, 4]);
    }

    #[test]
    fn stops_at_the_end_of_the_range() {
        let mut ids = Ids::range(u32::MAX - 1, u32::MAX);
        assert_eq!(take(&mut ids, 2), [u32::MAX - 1, u32::MAX]);
        assert_eq!(ids.allocate(), None);
        ids.release(u32::MAX).unwrap();
        assert_eq!(ids.allocate(), Some(u32::MAX));
    }
}
