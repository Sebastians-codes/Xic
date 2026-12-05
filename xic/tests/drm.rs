//! The display's side of the tty backend against this machine's cards, as far
//! as it goes while another session holds them: asking what there is and
//! making framebuffers of Vulkan's images. Nothing is committed.
#![cfg(feature = "hw")]

use layout::Size;
use xic::backend::drm::plan;
use xic::backend::drm::{XRGB8888, choose};
use xic::backend::drm_node::DrmNode;
use xic::render::vulkan::Renderer;

#[test]
fn accepts_the_gpus_images_as_framebuffers_of_the_displays_plane() {
    let (path, card, plan) = plan::find(None, None).expect("a card with a display");
    let size = Size {
        w: plan.mode.hdisplay.into(),
        h: plan.mode.vdisplay.into(),
    };
    println!(
        "{}: {} {}x{} at {} mHz, {} layouts",
        path.display(),
        plan.name,
        size.w,
        size.h,
        choose::millihertz(&plan.mode),
        plan.modifiers.len()
    );
    assert!(size.w > 0 && size.h > 0 && plan.mode.vrefresh > 0);
    let node = DrmNode::of(&path).unwrap();
    let mut renderer = Renderer::new(Some(node)).expect("the card's GPU");
    let mut shared = renderer.modifiers();
    shared.retain(|m| plan.modifiers.contains(m));
    assert!(!shared.is_empty(), "no layout both take");
    let export = renderer.share(size, &shared).expect("an image");
    let framebuffer = card.add_framebuffer(size, XRGB8888, &export);
    let framebuffer = framebuffer.expect("the display takes the image");
    card.remove_framebuffer(framebuffer).unwrap();
    // The mode's blob, as a mode set hands it over.
    let blob = card.create_blob(&plan.mode.bytes()).unwrap();
    assert_eq!(card.blob(blob).unwrap(), plan.mode.bytes());
    card.destroy_blob(blob).unwrap();
}

#[test]
fn rejects_a_connector_this_machine_does_not_have() {
    assert!(plan::find(None, Some("DP-99")).is_err());
}
