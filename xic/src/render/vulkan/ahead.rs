//! Clients' dmabufs made into images before they are drawn, on a thread of
//! its own, which also frees what textures are done with: a driver keeps
//! whoever asks for either waiting, for tens of milliseconds while another
//! program starts on the GPU. The import begins with the buffer and belongs
//! to it; a commit that attaches one not yet made waits for it as for a
//! fence. What the driver is asked is `Driver`'s, so all else runs without a
//! GPU. The thread sleeps while there is nothing to make or free.
//!
//! NVIDIA's driver serves one call of a device at a time: a frame's submit
//! waits for an import or a free under way. So what a turn of the loop orders
//! goes to the thread at its end (`Importer::send`), once its picture is
//! submitted, and has until the next one.

use std::fs::File;
use std::os::fd::OwnedFd;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::JoinHandle;

use ash::vk;

use crate::backend::{priority, waiter};
use crate::surface::dmabuf::{Descriptor, Dmabuf, Plane};

/// The most of one client's buffers that are made ahead and kept so; those
/// past it are imported when drawn, and let go when no longer shown.
pub const MOST_AHEAD: usize = 256;

/// A texture's objects; null ones are none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Handles {
    pub image: vk::Image,
    pub memory: vk::DeviceMemory,
    pub view: vk::ImageView,
}

/// A plane of an [`Order`].
#[derive(Debug)]
pub struct Part {
    /// Shared with the buffer.
    pub fd: Arc<Descriptor>,
    pub offset: u32,
    pub stride: u32,
}

/// What an import is made from: a dmabuf. Its import keeps it, so that the
/// thread closes its descriptors last: that can take the driver as long.
#[derive(Debug)]
pub struct Order {
    pub width: i32,
    pub height: i32,
    pub fourcc: u32,
    pub modifier: u64,
    pub planes: Vec<Part>,
}

impl Order {
    pub fn of(dmabuf: &Dmabuf) -> Self {
        let part = |p: &Plane| Part {
            fd: Arc::clone(&p.fd),
            offset: p.offset,
            stride: p.stride,
        };
        Order {
            width: dmabuf.width,
            height: dmabuf.height,
            fourcc: dmabuf.fourcc,
            modifier: dmabuf.modifier,
            planes: dmabuf.planes.iter().map(part).collect(),
        }
    }
}

/// What the thread asks of the GPU's driver.
pub trait Driver: Send + 'static {
    /// The image, memory and view of a dmabuf; `None` if it is refused.
    fn make(&self, order: &Order) -> Option<Handles>;
    /// Destroys them. No frame draws with them.
    fn free(&self, handles: Handles);
}

#[derive(Debug)]
enum State {
    /// Not made yet; what is told once it is, if somebody waits.
    Making(Option<File>),
    Made(Handles, Order),
    Refused,
    /// The renderer it was made for is gone.
    Gone,
}

/// How far an import is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    Made(Handles),
    Refused,
    /// Not made, or for a renderer that is gone.
    Nothing,
}

/// The import of one buffer. The buffer and the texture showing it share it;
/// it is freed when both are done with it.
#[derive(Debug)]
pub struct Import {
    state: Mutex<State>,
    /// Which renderer it is for.
    by: vk::Device,
    orders: Orders,
}

impl Import {
    /// Held for a few instructions only, on either thread.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// While it is being made, what turns readable once it is or has failed.
    pub fn unfinished(&self) -> Option<OwnedFd> {
        let mut state = self.state();
        let State::Making(told) = &mut *state else {
            return None;
        };
        // Without a descriptor it is not waited for, and imported as drawn.
        if told.is_none() {
            *told = waiter::event(libc::EFD_NONBLOCK).ok();
        }
        told.as_ref()?.try_clone().ok().map(OwnedFd::from)
    }

    /// What there is of it for the renderer of `device`.
    pub fn found(&self, device: vk::Device) -> Found {
        match &*self.state() {
            _ if self.by != device => Found::Nothing,
            State::Made(handles, _) => Found::Made(*handles),
            State::Refused => Found::Refused,
            State::Making(_) | State::Gone => Found::Nothing,
        }
    }

    /// Settles it, telling who waits; what there was to free.
    fn settle(&self, now: State) -> Option<(Handles, Order)> {
        match std::mem::replace(&mut *self.state(), now) {
            State::Making(told) => {
                // One that cannot be told has a full count: it is readable.
                told.inspect(|told| drop(waiter::tell(told)));
                None
            }
            State::Made(handles, order) => Some((handles, order)),
            State::Refused | State::Gone => None,
        }
    }
}

impl Drop for Import {
    fn drop(&mut self) {
        if let Some((handles, order)) = self.settle(State::Gone) {
            // Closed orders leave nothing made: the thread took it all.
            let _ = add(&self.orders, Job::Free(handles, Some(order)));
        }
    }
}

#[derive(Debug)]
enum Job {
    /// Skipped if the buffer is gone by then.
    Make(Weak<Import>, Order),
    /// And closes what they were made from.
    Free(Handles, Option<Order>),
    End,
}

/// What the loop's turn has for the thread so far; `None` without a thread.
type Orders = Arc<Mutex<Option<Vec<Job>>>>;

fn locked(orders: &Orders) -> MutexGuard<'_, Option<Vec<Job>>> {
    orders.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The job comes back if there is no thread.
fn add(orders: &Orders, job: Job) -> Result<(), Job> {
    match &mut *locked(orders) {
        Some(orders) => orders.push(job),
        None => return Err(job),
    }
    Ok(())
}

/// Hands the thread buffers to import.
#[derive(Clone, Debug)]
pub struct Importer {
    jobs: Sender<Job>,
    orders: Orders,
    by: vk::Device,
}

impl Importer {
    /// Orders the import of `dmabuf`; `send` begins it.
    pub fn order(&self, dmabuf: &Dmabuf) -> Arc<Import> {
        let import = Arc::new(Import {
            state: Mutex::new(State::Making(None)),
            by: self.by,
            orders: Arc::clone(&self.orders),
        });
        let job = Job::Make(Arc::downgrade(&import), Order::of(dmabuf));
        // With no thread it is imported when drawn.
        if add(&self.orders, job).is_err() {
            import.settle(State::Gone);
        }
        import
    }

    /// Hands the thread what was ordered: at the end of a turn, after its
    /// picture.
    pub fn send(&self) {
        for job in locked(&self.orders).iter_mut().flat_map(|o| o.drain(..)) {
            // Should the thread have died, nobody is to wait for it.
            if let Err(mpsc::SendError(Job::Make(import, _))) = self.jobs.send(job)
                && let Some(import) = import.upgrade()
            {
                import.settle(State::Gone);
            }
        }
    }

    /// Orders `handles` freed, at the turn's end too: another monitor's
    /// picture may come after the one that let go of them. They come back if
    /// there is no thread.
    pub fn free(&self, handles: Handles) -> Result<(), Handles> {
        add(&self.orders, Job::Free(handles, None)).map_err(|_| handles)
    }
}

/// The thread, for as long as its renderer. It takes all it made with it, so
/// drop it before the device and after the last frame.
pub struct Ahead {
    importer: Importer,
    thread: Option<JoinHandle<()>>,
}

impl Ahead {
    /// Starts it for the renderer of `device`. If no thread is to be had, all
    /// is made and freed as it is drawn.
    pub fn start(driver: impl Driver, device: vk::Device) -> Self {
        let (jobs, asked) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("xic-gpu-import".to_owned())
            .spawn(move || work(&driver, &asked));
        let thread = thread.inspect_err(|error| {
            crate::log!(crate::log::Level::Warn, "no imports ahead: {error}");
        });
        Ahead {
            importer: Importer {
                jobs,
                orders: Arc::new(Mutex::new(thread.is_ok().then(Vec::new))),
                by: device,
            },
            thread: thread.ok(),
        }
    }

    pub fn importer(&self) -> &Importer {
        &self.importer
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        self.importer.send();
        *locked(&self.importer.orders) = None;
        let _ = self.importer.jobs.send(Job::End);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn work(driver: &impl Driver, asked: &Receiver<Job>) {
    let mut made: Vec<Weak<Import>> = Vec::new();
    let mut ahead = false;
    while let Ok(job) = asked.recv() {
        // Commits wait on us: we are woken as soon as the loop is.
        priority::follow(&mut ahead);
        match job {
            Job::Make(import, order) => {
                if import.strong_count() == 0 {
                    continue;
                }
                let now = match driver.make(&order) {
                    Some(handles) => State::Made(handles, order),
                    None => State::Refused,
                };
                let Some(found) = import.upgrade() else {
                    // Its buffer went meanwhile.
                    if let State::Made(handles, _) = now {
                        driver.free(handles);
                    }
                    continue;
                };
                found.settle(now);
                if made.len() == made.capacity() {
                    made.retain(|import| import.strong_count() > 0);
                }
                made.push(import);
                // The buffer may have gone since: the last to hold it frees
                // it, and an order from here might never be sent.
                if let Some(last) = Arc::into_inner(found)
                    && let Some((handles, _order)) = last.settle(State::Gone)
                {
                    driver.free(handles);
                }
            }
            Job::Free(handles, _order) => driver.free(handles),
            Job::End => break,
        }
    }
    // Buffers may outlive the renderer; what it made of them may not.
    for import in made.iter().filter_map(Weak::upgrade) {
        if let Some((handles, _)) = import.settle(State::Gone) {
            driver.free(handles);
        }
    }
    // What was let go while the last of them were taken.
    for job in asked.try_iter() {
        if let Job::Free(handles, _) = job {
            driver.free(handles);
        }
    }
}

#[cfg(test)]
mod tests;
