//! Encoding what xic draws into a dmabuf as H.264 on the GPU, for clips: one
//! shader turns the picture into the encoder's colours (`shading`), the
//! encoder's own queue copies that in and encodes it (`picture`). It is a
//! device of its own (`gpu`), in a process of its own: nothing here runs in
//! the compositor. What is done with the stream is the caller's.

#[allow(unsafe_code)]
mod gpu;
pub mod group;
#[allow(unsafe_code)]
mod picture;
#[allow(unsafe_code)]
mod session;
#[allow(unsafe_code)]
mod shading;

use ash::vk;

use super::ahead::Order;
use super::{Error, call, export, import};
use crate::backend::drm_node::DrmNode;
use crate::surface::dmabuf::XRGB;
use gpu::Gpu;
use group::{Frame, Place};
use picture::Pictures;
use session::Session;
use shading::Shading;

/// Longer, and the GPU is not coming back.
const LONGEST: u64 = 2_000_000_000;

/// The GPU clips are encoded on, before it is known of what.
pub struct Opened {
    gpu: Gpu,
}

/// One encoded picture.
#[derive(Debug)]
pub struct Encoded<'a> {
    /// As the encoder's stream has it, without the parameter sets.
    pub bytes: &'a [u8],
    /// It needs no other picture.
    pub key: bool,
}

pub struct Encoder {
    session: Session,
    shading: Shading,
    pictures: Pictures,
    place: Place,
    ready: vk::Semaphore,
    done: vk::Fence,
    stream: *const u8,
    // Last: everything above is of it.
    gpu: Gpu,
}

impl Opened {
    /// The GPU xic draws with, `wanted`, or the only one.
    pub fn new(wanted: Option<DrmNode>) -> Result<Self, Error> {
        Ok(Opened {
            gpu: Gpu::open(wanted)?,
        })
    }

    /// The layouts a picture may have: in one plane, and read by a shader.
    pub fn layouts(&self) -> Vec<u64> {
        let Some(format) = import::format(XRGB) else {
            return Vec::new();
        };
        let wanted = vk::FormatFeatureFlags::SAMPLED_IMAGE;
        let found = export::on(self.gpu.instance(), self.gpu.physical, format, wanted);
        let single = found.into_iter().filter(|&(_, planes)| planes == 1);
        single.map(|(modifier, _)| modifier).collect()
    }

    /// Encodes what is drawn into `from`, `rate` pictures a second that take
    /// `bits` a second.
    pub fn encoder(
        self,
        from: &Order,
        frame: Frame,
        rate: u32,
        bits: u64,
    ) -> Result<Encoder, Error> {
        let gpu = self.gpu;
        let session = Session::new(&gpu, frame, rate)?;
        let pictures = Pictures::new(&gpu, &session, frame, rate, bits)?;
        Ok(Encoder {
            shading: Shading::new(&gpu, from, frame)?,
            stream: map(&gpu, &pictures)?,
            session,
            pictures,
            place: Place::default(),
            ready: gpu.semaphore()?,
            done: gpu.fence()?,
            gpu,
        })
    }
}

/// Where the encoder's stream is for us to read, for as long as its memory.
#[allow(unsafe_code)]
fn map(gpu: &Gpu, pictures: &Pictures) -> Result<*const u8, Error> {
    let none = vk::MemoryMapFlags::empty();
    // SAFETY: memory we can see, mapped this once.
    let mapped = unsafe { gpu.raw.map_memory(pictures.memory, 0, vk::WHOLE_SIZE, none) };
    Ok(call("vkMapMemory", mapped)?.cast())
}

impl Encoder {
    /// The parameter sets a player needs, as they stand in a stream.
    pub fn head(&self) -> &[u8] {
        &self.session.head
    }

    /// The next picture needs none before it.
    pub fn restart(&mut self) {
        self.place = self.place.restarted();
    }

    /// Encodes the picture as it is now, and waits for it.
    pub fn encode(&mut self) -> Result<Encoded<'_>, Error> {
        self.shading.start(&self.gpu, self.ready)?;
        self.code(Some(self.ready))
    }

    /// Encodes the one encoded last once more. What it was made from is not
    /// looked at, and may be being drawn to.
    pub fn again(&mut self) -> Result<Encoded<'_>, Error> {
        self.code(None)
    }

    #[allow(unsafe_code)]
    fn code(&mut self, ready: Option<vk::Semaphore>) -> Result<Encoded<'_>, Error> {
        let place = self.place;
        let signals = (ready, self.done);
        let nv12 = self.shading.nv12;
        self.pictures
            .start(&self.gpu, &self.session, nv12, place, signals)?;
        let mut got = [[0i32; 3]];
        // SAFETY: our own fence and queries, submitted just now.
        unsafe {
            let waited = self.gpu.raw.wait_for_fences(&[self.done], true, LONGEST);
            waited.map_err(|_| Error::Broken)?;
            call("vkResetFences", self.gpu.raw.reset_fences(&[self.done]))?;
            let flags = vk::QueryResultFlags::WITH_STATUS_KHR;
            let read =
                self.gpu
                    .raw
                    .get_query_pool_results(self.pictures.feedback, 0, &mut got, flags);
            call("vkGetQueryPoolResults", read)?;
        }
        let [offset, length, status] = got[0];
        if status != vk::QueryResultStatusKHR::COMPLETE.as_raw() {
            return Err(Error::NoEncoder("a picture was not encoded"));
        }
        let (offset, length) = (offset.max(0) as usize, length.max(0) as usize);
        if (offset + length) as u64 > self.pictures.size {
            return Err(Error::NoEncoder("the encoder wrote beyond its memory"));
        }
        self.place = place.next();
        // SAFETY: within the mapped memory, which the encoder writes again
        // only in the next call, for which `self` has to be free.
        let bytes = unsafe { std::slice::from_raw_parts(self.stream.add(offset), length) };
        Ok(Encoded {
            bytes,
            key: place.alone(),
        })
    }
}
