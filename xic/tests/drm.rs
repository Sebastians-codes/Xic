//! The display's side of the tty backend against this machine's cards, as far
//! as it goes while another session holds them: asking what there is and
//! making framebuffers of Vulkan's images. Nothing is committed.
#![cfg(feature = "hw")]

use layout::Size;
use xic::backend::drm::{Drm, XRGB8888, choose, plan};
use xic::backend::drm_node::DrmNode;
use xic::desktop::Options;
use xic::event_loop::EventLoop;
use xic::render::vulkan::Renderer;
use xic::server::Settings;

#[test]
fn accepts_the_gpus_images_as_framebuffers_of_the_displays_plane() {
    let (path, card, plans) = plan::find(None, None).expect("a card with a display");
    for plan in &plans {
        let size = Size {
            w: plan.mode.hdisplay.into(),
            h: plan.mode.vdisplay.into(),
        };
        println!(
            "{}: {} \"{}\" {}x{} at {} mHz, {} layouts",
            path.display(),
            plan.name,
            plan.id,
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
}

#[test]
fn rejects_a_connector_this_machine_does_not_have() {
    assert!(plan::find(None, Some("DP-99")).is_err());
}

/// No turn of the loop, so nothing is ever committed.
#[test]
fn every_display_becomes_a_monitor_and_clients_are_offered_blur() {
    let (path, card, plans) = plan::find(None, None).expect("a card with a display");
    let names: Vec<_> = plans.iter().map(|p| p.name.clone()).collect();
    let drm = Drm::new((&path, card, plans), None, None, None).expect("the displays");
    let options = Options {
        demo: 0,
        alt_is_mod: false,
    };
    let mut server = EventLoop::tty(Settings::default(), drm, options);
    assert!(!server.server().offers_blur());
    server.start_output();
    assert!(server.server().offers_blur());
    let monitors = server.desktop().monitors();
    let mut shown: Vec<_> = monitors.map(|m| m.connector().to_owned()).collect();
    shown.sort();
    let mut names = names;
    names.sort();
    assert_eq!(shown, names);
    for monitor in server.desktop().monitors() {
        println!("{} at {:?}", monitor.connector(), monitor.bounds());
    }
}
