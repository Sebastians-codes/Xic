//! Clients' dmabufs made into images before they are drawn, on a thread of
//! its own, which also frees what textures are done with: a driver keeps
//! whoever asks for either waiting, for tens of milliseconds while another
//! program starts on the GPU. The import begins with the buffer and belongs
//! to it; a commit that attaches one not yet made waits for it as for a
//! fence. What the driver is asked is `Driver`'s, so all else runs without a
//! GPU. The thread sleeps while there is nothing to make or free.

use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::JoinHandle;

use ash::vk;

use crate::backend::{priority, waiter};
use crate::surface::dmabuf::Dmabuf;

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
    pub fd: OwnedFd,
    pub offset: u32,
    pub stride: u32,
}

/// What an import is made from: a dmabuf, with descriptors of its own.
#[derive(Debug)]
pub struct Order {
    pub width: i32,
    pub height: i32,
    pub fourcc: u32,
    pub modifier: u64,
    pub planes: Vec<Part>,
}

impl Order {
    pub fn of(dmabuf: &Dmabuf) -> io::Result<Self> {
        let part = |p: &crate::surface::dmabuf::Plane| {
            Ok::<_, io::Error>(Part {
                fd: p.fd.try_clone()?,
                offset: p.offset,
                stride: p.stride,
            })
        };
        Ok(Order {
            width: dmabuf.width,
            height: dmabuf.height,
            fourcc: dmabuf.fourcc,
            modifier: dmabuf.modifier,
            planes: dmabuf.planes.iter().map(part).collect::<io::Result<_>>()?,
        })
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
    Made(Handles),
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
    jobs: Sender<Job>,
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
            State::Made(handles) => Found::Made(*handles),
            State::Refused => Found::Refused,
            State::Making(_) | State::Gone => Found::Nothing,
        }
    }

    /// Settles it, telling who waits; what there was to free.
    fn settle(&self, now: State) -> Option<Handles> {
        match std::mem::replace(&mut *self.state(), now) {
            State::Making(told) => {
                // One that cannot be told has a full count: it is readable.
                told.inspect(|told| drop(waiter::tell(told)));
                None
            }
            State::Made(handles) => Some(handles),
            State::Refused | State::Gone => None,
        }
    }
}

impl Drop for Import {
    fn drop(&mut self) {
        if let Some(handles) = self.settle(State::Gone) {
            // The thread ends only after taking what was made.
            let _ = self.jobs.send(Job::Free(handles));
        }
    }
}

#[derive(Debug)]
enum Job {
    /// Skipped if the buffer is gone by then.
    Make(Weak<Import>, Order),
    Free(Handles),
    End,
}

/// Hands the thread buffers to import.
#[derive(Clone, Debug)]
pub struct Importer {
    jobs: Sender<Job>,
    by: vk::Device,
}

impl Importer {
    /// Begins importing `dmabuf`; `None` if it cannot be done ahead.
    pub fn begin(&self, dmabuf: &Dmabuf) -> Option<Arc<Import>> {
        let order = Order::of(dmabuf).ok()?;
        let import = Arc::new(Import {
            state: Mutex::new(State::Making(None)),
            by: self.by,
            jobs: self.jobs.clone(),
        });
        let job = Job::Make(Arc::downgrade(&import), order);
        self.jobs.send(job).ok()?;
        Some(import)
    }

    /// Has the thread free `handles`; they come back if there is none.
    pub fn free(&self, handles: Handles) -> Result<(), Handles> {
        match self.jobs.send(Job::Free(handles)) {
            Err(mpsc::SendError(Job::Free(handles))) => Err(handles),
            _ => Ok(()),
        }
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
            importer: Importer { jobs, by: device },
            thread: thread.ok(),
        }
    }

    pub fn importer(&self) -> &Importer {
        &self.importer
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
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
                let now = driver.make(&order).map_or(State::Refused, State::Made);
                let Some(found) = import.upgrade() else {
                    // Its buffer went meanwhile.
                    if let State::Made(handles) = now {
                        driver.free(handles);
                    }
                    continue;
                };
                found.settle(now);
                if made.len() == made.capacity() {
                    made.retain(|import| import.strong_count() > 0);
                }
                made.push(import);
            }
            Job::Free(handles) => driver.free(handles),
            Job::End => break,
        }
    }
    // Buffers may outlive the renderer; what it made of them may not.
    for import in made.iter().filter_map(Weak::upgrade) {
        if let Some(handles) = import.settle(State::Gone) {
            driver.free(handles);
        }
    }
    // What was let go while the last of them were taken.
    for job in asked.try_iter() {
        if let Job::Free(handles) = job {
            driver.free(handles);
        }
    }
}

#[cfg(test)]
mod tests;
