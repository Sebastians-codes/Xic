//! What a picture given to the H.264 encoder may also be used for, on each GPU.
use ash::{khr, vk};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    unsafe {
        let entry = ash::Entry::linked();
        let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_3);
        let info = vk::InstanceCreateInfo::default().application_info(&app);
        let instance = entry.create_instance(&info, None)?;
        let video = khr::video_queue::Instance::new(&entry, &instance);
        for gpu in instance.enumerate_physical_devices()? {
            let name = instance.get_physical_device_properties(gpu).device_name;
            println!("{:?}", std::ffi::CStr::from_ptr(name.as_ptr()));
            let mut h264 = vk::VideoEncodeH264ProfileInfoKHR::default().std_profile_idc(
                vk::native::StdVideoH264ProfileIdc_STD_VIDEO_H264_PROFILE_IDC_HIGH,
            );
            let profile = [vk::VideoProfileInfoKHR::default()
                .video_codec_operation(vk::VideoCodecOperationFlagsKHR::ENCODE_H264)
                .chroma_subsampling(vk::VideoChromaSubsamplingFlagsKHR::TYPE_420)
                .luma_bit_depth(vk::VideoComponentBitDepthFlagsKHR::TYPE_8)
                .chroma_bit_depth(vk::VideoComponentBitDepthFlagsKHR::TYPE_8)
                .push_next(&mut h264)];
            use vk::ImageUsageFlags as U;
            for (what, usage) in [
                ("src", U::VIDEO_ENCODE_SRC_KHR),
                ("src+storage", U::VIDEO_ENCODE_SRC_KHR | U::STORAGE),
                ("src+transfer", U::VIDEO_ENCODE_SRC_KHR | U::TRANSFER_DST),
                ("dpb", U::VIDEO_ENCODE_DPB_KHR),
            ] {
                let mut list = vk::VideoProfileListInfoKHR::default().profiles(&profile);
                let ask = vk::PhysicalDeviceVideoFormatInfoKHR::default()
                    .image_usage(usage)
                    .push_next(&mut list);
                let f = video.fp().get_physical_device_video_format_properties_khr;
                let mut n = 0;
                let said = f(gpu, &ask, &mut n, std::ptr::null_mut());
                let mut all = vec![vk::VideoFormatPropertiesKHR::default(); n as usize];
                if said == vk::Result::SUCCESS {
                    f(gpu, &ask, &mut n, all.as_mut_ptr()).result()?;
                }
                println!("  {what}: {}", said.as_raw());
                for p in all {
                    println!("    format {} tiling {} create {:#x} usage {:#x}", p.format.as_raw(), p.image_tiling.as_raw(), p.image_create_flags.as_raw(), p.image_usage_flags.as_raw());
                }
            }
        }
    }
    Ok(())
}
