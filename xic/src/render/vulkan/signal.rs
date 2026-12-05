//! A semaphore a frame signals, exported as a `sync_file` right after the
//! submission, so that others can wait for the frame without anyone waiting
//! on the CPU.

use std::os::fd::{FromRawFd, OwnedFd};

use ash::vk;

use super::device::Device;
use super::{Error, call};

const SYNC_FD: vk::ExternalSemaphoreHandleTypeFlags = vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD;

pub struct Signal {
    device: ash::Device,
    loader: ash::khr::external_semaphore_fd::Device,
    pub semaphore: vk::Semaphore,
}

impl Drop for Signal {
    fn drop(&mut self) {
        // SAFETY: our semaphore; its owner has waited for the device.
        unsafe { self.device.destroy_semaphore(self.semaphore, None) };
    }
}

impl Signal {
    /// `None` if the GPU cannot export its semaphores this way, or should
    /// not: frames are then waited for.
    pub fn new(device: &Device) -> Option<Self> {
        if !device.gpu.fences_frames() {
            return None;
        }
        let instance = device.instance();
        let info = vk::PhysicalDeviceExternalSemaphoreInfo::default().handle_type(SYNC_FD);
        let mut can = vk::ExternalSemaphoreProperties::default();
        // SAFETY: a live device of this instance.
        unsafe {
            instance.get_physical_device_external_semaphore_properties(
                device.physical,
                &info,
                &mut can,
            );
        }
        let exportable = vk::ExternalSemaphoreFeatureFlags::EXPORTABLE;
        if !can.external_semaphore_features.contains(exportable) {
            return None;
        }
        let mut export = vk::ExportSemaphoreCreateInfo::default().handle_types(SYNC_FD);
        let info = vk::SemaphoreCreateInfo::default().push_next(&mut export);
        // SAFETY: a live device with the extension; the infos live across the
        // call.
        let semaphore = unsafe { device.raw.create_semaphore(&info, None) }.ok()?;
        Some(Signal {
            device: device.raw.clone(),
            loader: ash::khr::external_semaphore_fd::Device::new(instance, &device.raw),
            semaphore,
        })
    }

    /// The fence of the submission that signals the semaphore, which leaves it
    /// ready for the next; `None` if that work is done already. Only right
    /// after such a submission.
    pub fn export(&self) -> Result<Option<OwnedFd>, Error> {
        let info = vk::SemaphoreGetFdInfoKHR::default()
            .semaphore(self.semaphore)
            .handle_type(SYNC_FD);
        // SAFETY: an exportable semaphore with a signal pending.
        let raw = call("vkGetSemaphoreFdKHR", unsafe {
            self.loader.get_semaphore_fd(&info)
        })?;
        // SAFETY: a new descriptor that is ours; -1 stands for none.
        Ok((raw >= 0).then(|| unsafe { OwnedFd::from_raw_fd(raw) }))
    }
}
