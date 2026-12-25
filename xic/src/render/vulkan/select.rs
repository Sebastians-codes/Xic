//! Which GPU, queue and priority to use, decided from what the driver
//! reports. Pure, so that a made-up machine can be tested.

use std::fmt;

use ash::vk;

use crate::backend::drm_node::DrmNode;

/// What matters about one physical device.
#[derive(Clone, Debug, Default)]
pub struct Gpu {
    pub name: String,
    /// The PCI vendor.
    pub vendor: u32,
    /// Its DRM nodes, where the driver reports them.
    pub primary: Option<DrmNode>,
    pub render: Option<DrmNode>,
    /// The Vulkan version it implements.
    pub api: u32,
    /// A queue family that does graphics and counts time.
    pub family: Option<u32>,
    /// One that only copies: an engine apart from what draws.
    pub copies: Option<u32>,
    /// It can share the images it draws as dmabufs.
    pub export: bool,
    /// It can import host memory.
    pub host: bool,
    /// It can be asked for a global queue priority.
    pub priority_extension: Option<PriorityExtension>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PriorityExtension {
    Khr,
    Ext,
}

/// NVIDIA's PCI vendor id.
pub const NVIDIA: u32 = 0x10de;

/// The oldest Vulkan we use: 1.3, for dynamic rendering.
pub const NEEDED_API: u32 = ash::vk::API_VERSION_1_3;

impl Gpu {
    /// Whether a frame's completion may be exported as a fence. NVIDIA's
    /// driver now and then keeps a submission that signals an exportable
    /// semaphore or fence for 10 to 120 ms; waiting for such a frame instead
    /// costs well under a millisecond.
    pub fn fences_frames(&self) -> bool {
        self.export && self.vendor != NVIDIA
    }

    fn usable(&self) -> bool {
        self.api >= NEEDED_API && self.family.is_some()
    }

    fn drives(&self, node: DrmNode) -> bool {
        self.primary == Some(node) || self.render == Some(node)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No device can do what is needed.
    NoneUsable,
    /// The wanted node belongs to no usable device.
    NotThatNode(DrmNode),
    /// Several could, and nothing says which.
    Undecided,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::NoneUsable => f.write_str("no device offers Vulkan 1.3 graphics"),
            Refusal::NotThatNode(node) => write!(f, "no usable device has DRM node {node}"),
            Refusal::Undecided => f.write_str("several GPUs: name one with XIC_GPU"),
        }
    }
}

/// The device owning the wanted DRM node. Without a node, the only usable
/// device. Never simply the first.
pub fn choose(gpus: &[Gpu], wanted: Option<DrmNode>) -> Result<usize, Refusal> {
    let mut usable = gpus.iter().enumerate().filter(|(_, g)| g.usable());
    match wanted {
        Some(node) => {
            let found = usable.find(|(_, g)| g.drives(node));
            found.map(|(i, _)| i).ok_or(Refusal::NotThatNode(node))
        }
        None => match (usable.next(), usable.next()) {
            (Some((only, _)), None) => Ok(only),
            (None, _) => Err(Refusal::NoneUsable),
            (Some(_), Some(_)) => Err(Refusal::Undecided),
        },
    }
}

/// The queue family of `families` that copies and does nothing else that
/// other work could keep busy.
pub fn copying(families: impl IntoIterator<Item = vk::QueueFlags>) -> Option<u32> {
    use vk::QueueFlags as Does;
    let only = Does::TRANSFER | Does::SPARSE_BINDING | Does::PROTECTED;
    let copies = |f: Does| f.contains(Does::TRANSFER) && only.contains(f);
    (0..)
        .zip(families)
        .find_map(|(n, f)| copies(f).then_some(n))
}

/// The queue priorities to ask for, best first; the last needs no permission.
/// `Some` is the high global priority through that extension.
pub fn priority_attempts(
    extension: Option<PriorityExtension>,
) -> &'static [Option<PriorityExtension>] {
    match extension {
        Some(PriorityExtension::Khr) => &[Some(PriorityExtension::Khr), None],
        Some(PriorityExtension::Ext) => &[Some(PriorityExtension::Ext), None],
        None => &[None],
    }
}

/// Whether a refused device creation is a reason to ask for less.
pub fn refused_priority(result: ash::vk::Result) -> bool {
    use ash::vk::Result as R;
    [R::ERROR_NOT_PERMITTED_KHR, R::ERROR_INITIALIZATION_FAILED].contains(&result)
}

/// The memory type allowed by `allowed` that has every wanted property,
/// preferring one that also has `preferred`.
pub fn memory_type(properties: &[u32], allowed: u32, wanted: u32, preferred: u32) -> Option<u32> {
    let found = |flags: u32| {
        (0..).zip(properties).find_map(|(index, &has)| {
            (index < 32 && allowed & (1 << index) != 0 && has & flags == flags).then_some(index)
        })
    };
    found(wanted | preferred).or_else(|| found(wanted))
}

/// Nanoseconds between two timestamps of a queue that keeps `bits` of its
/// counter, each tick lasting `period` ns.
pub fn elapsed_ns(start: u64, end: u64, bits: u32, period: f32) -> u64 {
    let mask = u64::MAX.checked_shr(64 - bits.min(64)).unwrap_or(0);
    let ticks = end.wrapping_sub(start) & mask;
    (ticks as f64 * f64::from(period)).round() as u64
}

#[cfg(test)]
mod tests;
