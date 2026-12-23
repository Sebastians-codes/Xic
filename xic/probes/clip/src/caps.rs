//! What the NVIDIA GPU's video encoder says it can do, asked through ash as
//! a recorder of ours would. ash 0.38 has the types for H.264 and HEVC; it
//! knows nothing of AV1 encoding.

use ash::{khr, vk};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    use vk::VideoCodecOperationFlagsKHR as Codec;
    unsafe {
        let entry = ash::Entry::linked();
        let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_3);
        let instance = entry.create_instance(
            &vk::InstanceCreateInfo::default().application_info(&app),
            None,
        )?;
        let video = khr::video_queue::Instance::new(&entry, &instance);
        let gpu = instance
            .enumerate_physical_devices()?
            .into_iter()
            .find(|&g| instance.get_physical_device_properties(g).vendor_id == 0x10de)
            .ok_or("no NVIDIA GPU")?;
        for (name, codec) in [("H.264", Codec::ENCODE_H264), ("HEVC", Codec::ENCODE_H265)] {
            let mut h264 = vk::VideoEncodeH264ProfileInfoKHR::default().std_profile_idc(
                vk::native::StdVideoH264ProfileIdc_STD_VIDEO_H264_PROFILE_IDC_HIGH,
            );
            let mut h265 = vk::VideoEncodeH265ProfileInfoKHR::default().std_profile_idc(
                vk::native::StdVideoH265ProfileIdc_STD_VIDEO_H265_PROFILE_IDC_MAIN,
            );
            let mut profile = vk::VideoProfileInfoKHR::default()
                .video_codec_operation(codec)
                .chroma_subsampling(vk::VideoChromaSubsamplingFlagsKHR::TYPE_420)
                .luma_bit_depth(vk::VideoComponentBitDepthFlagsKHR::TYPE_8)
                .chroma_bit_depth(vk::VideoComponentBitDepthFlagsKHR::TYPE_8);
            let (mut of_h264, mut of_h265) = (
                vk::VideoEncodeH264CapabilitiesKHR::default(),
                vk::VideoEncodeH265CapabilitiesKHR::default(),
            );
            let mut encode = vk::VideoEncodeCapabilitiesKHR::default();
            let mut caps = vk::VideoCapabilitiesKHR::default().push_next(&mut encode);
            if codec == Codec::ENCODE_H264 {
                profile = profile.push_next(&mut h264);
                caps = caps.push_next(&mut of_h264);
            } else {
                profile = profile.push_next(&mut h265);
                caps = caps.push_next(&mut of_h265);
            }
            let ask = video.fp().get_physical_device_video_capabilities_khr;
            ask(gpu, &profile, &mut caps).result()?;
            let (most, slots) = (caps.max_coded_extent, caps.max_dpb_slots);
            println!(
                "{name}: up to {}x{}, {slots} reference slots; rate control bits {:#x}, up to {} Mbit/s",
                most.width,
                most.height,
                encode.rate_control_modes.as_raw(),
                encode.max_bitrate / 1_000_000,
            );
        }
    }
    Ok(())
}
