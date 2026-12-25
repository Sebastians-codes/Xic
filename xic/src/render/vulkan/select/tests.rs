//! A made-up laptop like this one: two GPUs.

use super::*;

fn node(minor: u64) -> DrmNode {
    DrmNode { major: 226, minor }
}

fn gpu(name: &str, card: u64) -> Gpu {
    Gpu {
        name: name.to_owned(),
        vendor: 0,
        primary: Some(node(card)),
        render: Some(node(127 + card)),
        api: NEEDED_API,
        family: Some(0),
        copies: None,
        host: false,
        export: false,
        priority_extension: None,
    }
}

fn laptop() -> [Gpu; 2] {
    [gpu("integrated", 1), gpu("discrete", 2)]
}

#[test]
fn accepts_the_device_owning_the_wanted_node_though_it_is_not_first() {
    assert_eq!(choose(&laptop(), Some(node(2))), Ok(1));
    assert_eq!(choose(&laptop(), Some(node(129))), Ok(1));
    assert_eq!(choose(&laptop(), Some(node(128))), Ok(0));
}

#[test]
fn rejects_the_first_device_for_a_node_it_does_not_own() {
    let wanted = node(130);
    assert_eq!(
        choose(&laptop(), Some(wanted)),
        Err(Refusal::NotThatNode(wanted))
    );
    // The owner cannot render: no other device stands in for it.
    let mut gpus = laptop();
    gpus[1].api = ash::vk::API_VERSION_1_2;
    assert_eq!(
        choose(&gpus, Some(node(2))),
        Err(Refusal::NotThatNode(node(2)))
    );
    // A device that reports no nodes owns none.
    gpus[0].primary = None;
    gpus[0].render = None;
    assert_eq!(
        choose(&gpus, Some(node(1))),
        Err(Refusal::NotThatNode(node(1)))
    );
}

#[test]
fn accepts_the_only_usable_device_without_a_node() {
    let mut gpus = laptop();
    gpus[0].family = None;
    assert_eq!(choose(&gpus, None), Ok(1));
}

#[test]
fn rejects_guessing_among_several_or_none() {
    assert_eq!(choose(&laptop(), None), Err(Refusal::Undecided));
    assert_eq!(choose(&[], None), Err(Refusal::NoneUsable));
}

/// The families as NVIDIA's driver has them, and as radv.
#[test]
fn accepts_the_queue_that_only_copies() {
    use vk::QueueFlags as Does;
    let (copies, binds) = (Does::TRANSFER, Does::SPARSE_BINDING);
    let families = [
        Does::GRAPHICS | Does::COMPUTE | copies | binds,
        copies | binds,
        Does::COMPUTE | copies | binds,
    ];
    assert_eq!(copying(families), Some(1));
}

#[test]
fn rejects_queues_that_draw_shade_or_code_video_as_the_one_that_copies() {
    use vk::QueueFlags as Does;
    let (copies, binds) = (Does::TRANSFER, Does::SPARSE_BINDING);
    let families = [
        Does::GRAPHICS | Does::COMPUTE | copies | binds,
        Does::COMPUTE | copies | binds,
        copies | binds | Does::VIDEO_ENCODE_KHR,
        copies | binds | Does::OPTICAL_FLOW_NV,
        binds,
    ];
    assert_eq!(copying(families), None);
}

#[test]
fn asks_for_high_priority_where_offered_and_can_always_do_without() {
    for extension in [PriorityExtension::Khr, PriorityExtension::Ext] {
        assert_eq!(priority_attempts(Some(extension)), [Some(extension), None]);
    }
    assert_eq!(priority_attempts(None), [None]);
}

#[test]
fn accepts_only_permission_refusals_as_a_reason_to_ask_for_less() {
    assert!(refused_priority(ash::vk::Result::ERROR_NOT_PERMITTED_KHR));
    assert!(refused_priority(
        ash::vk::Result::ERROR_INITIALIZATION_FAILED
    ));
    assert!(!refused_priority(ash::vk::Result::ERROR_DEVICE_LOST));
}

#[test]
fn picks_memory_with_what_is_needed_and_preferably_more() {
    let types = [0b001, 0b110, 0b010];
    assert_eq!(memory_type(&types, 0b111, 0b010, 0), Some(1));
    assert_eq!(memory_type(&types, 0b101, 0b010, 0b100), Some(2));
    assert_eq!(memory_type(&types, 0b111, 0b010, 0b100), Some(1));
    assert_eq!(memory_type(&types, 0b001, 0b010, 0), None);
}

#[test]
fn timestamps_wrap_at_the_bits_the_queue_keeps() {
    assert_eq!(elapsed_ns(100, 350, 64, 1.0), 250);
    assert_eq!(elapsed_ns(0xffff_fff0, 0x10, 32, 1.0), 32);
    assert_eq!(elapsed_ns(0, 1000, 36, 10.0), 10_000);
    assert_eq!(elapsed_ns(0, 4, 64, 0.5), 2);
    assert_eq!(elapsed_ns(0, 4, 0, 1.0), 0);
}

#[test]
fn accepts_fencing_frames_where_the_gpu_can_share_and_does_not_stall() {
    let amd = Gpu {
        export: true,
        vendor: 0x1002,
        ..gpu("amd", 0)
    };
    assert!(amd.fences_frames());
}

#[test]
fn rejects_fencing_frames_on_nvidia_or_without_sharing() {
    let nvidia = Gpu {
        export: true,
        vendor: NVIDIA,
        ..gpu("nvidia", 0)
    };
    assert!(!nvidia.fences_frames());
    let unshared = Gpu {
        vendor: 0x1002,
        ..gpu("amd", 1)
    };
    assert!(!unshared.fences_frames());
}
