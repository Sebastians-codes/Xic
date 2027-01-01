//! A DRM card: asking what it has, being its master, making framebuffers of
//! dmabufs and committing atomic requests.

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use layout::Size;

use super::atomic::Request;
use super::choose::{Connector, Plane};
use super::uapi::{self, ioctl};
use crate::render::vulkan::Export;

/// The values of a plane's `type` property.
const PRIMARY: u64 = 1;
const CURSOR: u64 = 2;

pub struct Card(File);

/// One property of an object: its id, name and value now.
#[derive(Debug, Clone)]
pub struct Property {
    pub id: u32,
    pub name: String,
    pub value: u64,
}

/// Asks twice: how many there are, then for them; again if they grew
/// meanwhile.
fn listed<T: Clone + Default>(
    ask: impl FnMut(&mut [T]) -> io::Result<usize>,
) -> io::Result<Vec<T>> {
    listed_into(Vec::new(), ask)
}

/// The same, asking the first time with room for what `found` holds.
fn listed_into<T: Clone + Default>(
    mut found: Vec<T>,
    mut ask: impl FnMut(&mut [T]) -> io::Result<usize>,
) -> io::Result<Vec<T>> {
    loop {
        let count = ask(&mut found)?;
        if count <= found.len() {
            found.truncate(count);
            return Ok(found);
        }
        found.resize(count, T::default());
    }
}

fn pointer<T>(slice: &mut [T]) -> u64 {
    match slice.is_empty() {
        true => 0,
        false => slice.as_mut_ptr() as u64,
    }
}

impl Card {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)?;
        Ok(Card(file))
    }

    /// A card someone else opened for us.
    pub fn given(descriptor: OwnedFd) -> io::Result<Self> {
        let raw = descriptor.as_raw_fd();
        // SAFETY: flags of a descriptor that is ours; no pointers.
        let flags = unsafe { libc::fcntl(raw, libc::F_GETFL) };
        // SAFETY: as above.
        if flags < 0 || unsafe { libc::fcntl(raw, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Card(File::from(descriptor)))
    }

    /// The same open card for another thread: master as long as this one is.
    pub fn shared(&self) -> io::Result<Self> {
        Ok(Card(self.0.try_clone()?))
    }

    /// Asks for every plane and for atomic commits.
    pub fn use_atomic(&self) -> io::Result<()> {
        for capability in [uapi::CLIENT_CAP_UNIVERSAL_PLANES, uapi::CLIENT_CAP_ATOMIC] {
            let mut cap = uapi::SetClientCap {
                capability,
                value: 1,
            };
            // SAFETY: no pointers.
            unsafe { ioctl(self.as_fd(), &mut cap) }?;
        }
        Ok(())
    }

    /// What the card says of a capability.
    fn capability(&self, capability: u64) -> io::Result<u64> {
        let mut cap = uapi::GetCap {
            capability,
            value: 0,
        };
        // SAFETY: no pointers.
        unsafe { ioctl(self.as_fd(), &mut cap) }?;
        Ok(cap.value)
    }

    /// Whether the card says it has the capability.
    pub fn has(&self, capability: u64) -> bool {
        self.capability(capability).is_ok_and(|value| value != 0)
    }

    /// How large the buffers of its cursor planes are to be, if it says.
    pub fn cursor_size(&self) -> Option<(u32, u32)> {
        let side = |capability| {
            let value = self.capability(capability).ok()?;
            u32::try_from(value).ok().filter(|&v| v > 0)
        };
        side(uapi::CAP_CURSOR_WIDTH).zip(side(uapi::CAP_CURSOR_HEIGHT))
    }

    /// Takes the display, or gives it up.
    pub fn master(&self, wanted: bool) -> io::Result<()> {
        let request = if wanted {
            uapi::SET_MASTER
        } else {
            uapi::DROP_MASTER
        };
        // SAFETY: a request without an argument.
        match unsafe { libc::ioctl(self.0.as_raw_fd(), request as _) } {
            0 => Ok(()),
            _ => Err(io::Error::last_os_error()),
        }
    }

    /// The ids of the CRTCs and of the connectors.
    pub fn resources(&self) -> io::Result<(Vec<u32>, Vec<u32>)> {
        let mut counts = uapi::CardRes::default();
        // SAFETY: all arrays null, so only counts are written.
        unsafe { ioctl(self.as_fd(), &mut counts) }?;
        let mut crtcs = vec![0; counts.count_crtcs as usize];
        let mut connectors = vec![0; counts.count_connectors as usize];
        let mut res = uapi::CardRes {
            crtc_id_ptr: pointer(&mut crtcs),
            connector_id_ptr: pointer(&mut connectors),
            count_crtcs: counts.count_crtcs,
            count_connectors: counts.count_connectors,
            ..uapi::CardRes::default()
        };
        // SAFETY: each array holds as many ids as its count says.
        unsafe { ioctl(self.as_fd(), &mut res) }?;
        crtcs.truncate(res.count_crtcs as usize);
        connectors.truncate(res.count_connectors as usize);
        Ok((crtcs, connectors))
    }

    fn encoder(&self, id: u32) -> io::Result<uapi::GetEncoder> {
        let mut encoder = uapi::GetEncoder {
            encoder_id: id,
            ..uapi::GetEncoder::default()
        };
        // SAFETY: no pointers.
        unsafe { ioctl(self.as_fd(), &mut encoder) }?;
        Ok(encoder)
    }

    /// What a connector is and has. With `probe`, a master's question has the
    /// kernel look at the display anew, which takes as long as reading it;
    /// else it is told what the kernel saw last, as after a hotplug.
    pub fn connector(&self, id: u32, probe: bool) -> io::Result<Connector> {
        let mut said = uapi::GetConnector::default();
        let mut encoders = Vec::new();
        // Asked with no room for modes, the kernel probes.
        let room = vec![uapi::ModeInfo::default(); usize::from(!probe)];
        let modes = listed_into(room, |modes: &mut [uapi::ModeInfo]| {
            said = uapi::GetConnector {
                connector_id: id,
                modes_ptr: pointer(modes),
                count_modes: modes.len() as u32,
                encoders_ptr: pointer(&mut encoders),
                count_encoders: encoders.len() as u32,
                ..uapi::GetConnector::default()
            };
            // SAFETY: each array holds as many entries as its count says.
            unsafe { ioctl(self.as_fd(), &mut said) }?;
            let wanted = said.count_encoders as usize;
            if wanted > encoders.len() {
                encoders.resize(wanted, 0_u32);
                return Ok(modes.len().max(said.count_modes as usize) + 1);
            }
            encoders.truncate(wanted);
            Ok(said.count_modes as usize)
        })?;
        let mut crtcs = 0;
        for &encoder in &encoders {
            crtcs |= self.encoder(encoder)?.possible_crtcs;
        }
        let crtc = match said.encoder_id {
            0 => 0,
            now => self.encoder(now)?.crtc_id,
        };
        Ok(Connector {
            id,
            kind: (said.connector_type, said.connector_type_id),
            connected: said.connection == uapi::CONNECTED,
            modes,
            crtcs,
            crtc,
        })
    }

    pub fn planes(&self) -> io::Result<Vec<Plane>> {
        let ids = listed(|ids: &mut [u32]| {
            let mut res = uapi::PlaneRes {
                plane_id_ptr: pointer(ids),
                count_planes: ids.len() as u32,
            };
            // SAFETY: the array holds `count_planes` ids.
            unsafe { ioctl(self.as_fd(), &mut res) }?;
            Ok(res.count_planes as usize)
        })?;
        ids.into_iter().map(|id| self.plane(id)).collect()
    }

    fn plane(&self, id: u32) -> io::Result<Plane> {
        let mut crtcs = 0;
        let formats = listed(|formats: &mut [u32]| {
            let mut plane = uapi::GetPlane {
                plane_id: id,
                format_type_ptr: pointer(formats),
                count_format_types: formats.len() as u32,
                ..uapi::GetPlane::default()
            };
            // SAFETY: the array holds `count_format_types` formats.
            unsafe { ioctl(self.as_fd(), &mut plane) }?;
            crtcs = plane.possible_crtcs;
            Ok(plane.count_format_types as usize)
        })?;
        let properties = self.properties(id, uapi::OBJECT_PLANE)?;
        let kind = properties.iter().find(|p| p.name == "type");
        let kind = kind.map(|p| p.value);
        Ok(Plane {
            id,
            crtcs,
            primary: kind == Some(PRIMARY),
            cursor: kind == Some(CURSOR),
            formats,
        })
    }

    pub fn properties(&self, object: u32, kind: u32) -> io::Result<Vec<Property>> {
        let mut values = Vec::new();
        let ids = listed(|ids: &mut [u32]| {
            values.resize(ids.len(), 0_u64);
            let mut said = uapi::ObjectProperties {
                props_ptr: pointer(ids),
                prop_values_ptr: pointer(&mut values),
                count_props: ids.len() as u32,
                obj_id: object,
                obj_type: kind,
            };
            // SAFETY: both arrays hold `count_props` entries.
            unsafe { ioctl(self.as_fd(), &mut said) }?;
            Ok(said.count_props as usize)
        })?;
        let named = ids.into_iter().zip(values).map(|(id, value)| {
            let mut property = uapi::GetProperty {
                prop_id: id,
                ..uapi::GetProperty::default()
            };
            // SAFETY: both arrays null, so only the name and counts are
            // written.
            unsafe { ioctl(self.as_fd(), &mut property) }?;
            let name = property.name.split(|&b| b == 0).next().unwrap_or(&[]);
            let name = String::from_utf8_lossy(name).into_owned();
            Ok(Property { id, name, value })
        });
        named.collect()
    }

    /// The bytes of a property blob.
    pub fn blob(&self, id: u32) -> io::Result<Vec<u8>> {
        listed(|data: &mut [u8]| {
            let mut blob = uapi::GetBlob {
                blob_id: id,
                length: data.len() as u32,
                data: pointer(data),
            };
            // SAFETY: the kernel writes only if `length` is the blob's.
            unsafe { ioctl(self.as_fd(), &mut blob) }?;
            Ok(blob.length as usize)
        })
    }

    pub fn create_blob(&self, data: &[u8]) -> io::Result<u32> {
        let mut blob = uapi::CreateBlob {
            data: data.as_ptr() as u64,
            length: data.len() as u32,
            blob_id: 0,
        };
        // SAFETY: the kernel reads `length` bytes of `data`.
        unsafe { ioctl(self.as_fd(), &mut blob) }?;
        Ok(blob.blob_id)
    }

    pub fn destroy_blob(&self, blob_id: u32) -> io::Result<()> {
        let mut blob = uapi::DestroyBlob { blob_id };
        // SAFETY: no pointers.
        unsafe { ioctl(self.as_fd(), &mut blob) }
    }

    /// A framebuffer of an exported image. Its planes all lie in the one
    /// dmabuf.
    pub fn add_framebuffer(&self, size: Size, format: u32, image: &Export) -> io::Result<u32> {
        let planes = image.planes.iter();
        let planes = planes.map(|&(offset, pitch)| (image.fd.as_fd(), offset, pitch));
        let planes: Vec<_> = planes.collect();
        self.add_planes(size, format, image.modifier, &planes)
    }

    /// A framebuffer of dmabufs in the layout `modifier`: for each plane its
    /// descriptor, offset and pitch.
    pub fn add_planes(
        &self,
        size: Size,
        format: u32,
        modifier: u64,
        planes: &[(BorrowedFd<'_>, u32, u32)],
    ) -> io::Result<u32> {
        let mut fb = uapi::AddFb {
            width: size.w.max(0) as u32,
            height: size.h.max(0) as u32,
            pixel_format: format,
            flags: uapi::FB_MODIFIERS,
            ..uapi::AddFb::default()
        };
        let mut made = Ok(());
        for (at, &(fd, offset, pitch)) in planes.iter().enumerate().take(4) {
            let mut prime = uapi::PrimeHandle {
                fd: fd.as_raw_fd(),
                ..uapi::PrimeHandle::default()
            };
            // SAFETY: no pointers.
            made = unsafe { ioctl(self.as_fd(), &mut prime) };
            if made.is_err() {
                break;
            }
            fb.handles[at] = prime.handle;
            (fb.offsets[at], fb.pitches[at]) = (offset, pitch);
            fb.modifier[at] = modifier;
        }
        // SAFETY: no pointers.
        let added = made.and_then(|()| unsafe { ioctl(self.as_fd(), &mut fb) });
        // The framebuffer holds the memory on its own.
        self.close_handles(&fb.handles);
        added.map(|()| fb.fb_id)
    }

    /// Closes each of `handles` once: planes of one buffer share one.
    fn close_handles(&self, handles: &[u32]) {
        for (at, &handle) in handles.iter().enumerate() {
            if handle == 0 || handles[..at].contains(&handle) {
                continue;
            }
            let mut close = uapi::GemClose { handle, pad: 0 };
            // Nothing to do about a failure: closing the card frees it.
            // SAFETY: no pointers.
            let _ = unsafe { ioctl(self.as_fd(), &mut close) };
        }
    }

    pub fn remove_framebuffer(&self, fb_id: u32) -> io::Result<()> {
        let mut fb = uapi::RemoveFb { fb_id };
        // SAFETY: no pointers.
        unsafe { ioctl(self.as_fd(), &mut fb) }
    }

    /// Forgets a framebuffer without taking it off a plane that shows it,
    /// which `remove_framebuffer` darkens the display for.
    pub fn close_framebuffer(&self, fb_id: u32) -> io::Result<()> {
        let mut fb = uapi::CloseFb { fb_id, pad: 0 };
        // SAFETY: no pointers.
        unsafe { ioctl(self.as_fd(), &mut fb) }
    }

    /// Hands the kernel a request; `token` comes back with its flip.
    pub fn commit(&self, request: &Request, flags: u32, token: u64) -> io::Result<()> {
        let mut arrays = request.arrays();
        let mut atomic = uapi::Atomic {
            flags,
            count_objs: arrays.objects.len() as u32,
            objs_ptr: pointer(&mut arrays.objects),
            count_props_ptr: pointer(&mut arrays.counts),
            props_ptr: pointer(&mut arrays.properties),
            prop_values_ptr: pointer(&mut arrays.values),
            reserved: 0,
            user_data: token,
        };
        // SAFETY: `objects` and `counts` hold `count_objs` entries, the other
        // two as many as the counts add up to; the kernel only reads them.
        unsafe { ioctl(self.as_fd(), &mut atomic) }
    }

    /// One read of the card's events; empty when there are none.
    pub fn read<'a>(&self, into: &'a mut [u8]) -> io::Result<&'a [u8]> {
        match (&self.0).read(into) {
            Ok(length) => Ok(&into[..length]),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(&[]),
            Err(e) => Err(e),
        }
    }
}

impl AsFd for Card {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}
