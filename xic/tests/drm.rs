//! The display's side of the tty backend against this machine's cards, as far
//! as it goes while another session holds them: asking what there is and
//! making framebuffers of Vulkan's images. Nothing is committed.
#![cfg(feature = "hw")]

use layout::Size;
use xic::backend::drm::{Drm, choose, plan, scanout, uapi};
use xic::backend::drm_node::DrmNode;
use xic::desktop::Options;
use xic::event_loop::EventLoop;
use xic::render::vulkan::Renderer;
use xic::server::Settings;

#[test]
fn accepts_the_gpus_images_as_framebuffers_of_the_displays_plane() {
    let (path, card, plans) = plan::find(None, None).expect("a card with a display");
    let node = DrmNode::of(&path).unwrap();
    // One for all, as the tty has.
    let mut renderer = Renderer::new(Some(node)).expect("the card's GPU");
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
        // Made on the card's own descriptor, and again as a monitor plugged
        // in anew would have them made.
        for _ in 0..2 {
            let made = scanout::make(&mut renderer, &card, size, &plan.modifiers);
            let made = made.expect("the display takes images of its own card");
            assert!(made.iter().all(|s| s.framebuffer != 0));
            scanout::remove(&mut renderer, &card, &made).expect("let go");
        }
        // The mode's blob, as a mode set hands it over.
        let blob = card.create_blob(&plan.mode.bytes()).unwrap();
        assert_eq!(card.blob(blob).unwrap(), plan.mode.bytes());
        card.destroy_blob(blob).unwrap();
    }
}

/// The kernel is asked, changing nothing, whether each display that can vary
/// its refresh rate may be set with it on. It answers only the display's
/// master, so this fails with a refused permission while a session holds the
/// card: run it with that one's terminal switched away from.
#[test]
fn accepts_a_mode_set_with_a_variable_refresh_rate() {
    let (path, card, plans) = plan::find(None, None).expect("a card with a display");
    let node = DrmNode::of(&path).unwrap();
    let mut renderer = Renderer::new(Some(node)).expect("the card's GPU");
    let able: Vec<_> = plans.iter().filter(|p| p.vrr_capable).collect();
    assert!(!able.is_empty(), "no display here can vary its rate");
    for plan in able {
        let size = Size {
            w: plan.mode.hdisplay.into(),
            h: plan.mode.vdisplay.into(),
        };
        let made = scanout::make(&mut renderer, &card, size, &plan.modifiers).unwrap();
        let blob = card.create_blob(&plan.mode.bytes()).unwrap();
        let others = plan::others(&card, &[plan.pipe]).unwrap();
        let whole = (size.w as u32, size.h as u32);
        let mut request = plan
            .pipe
            .modeset(blob, whole, made[0].framebuffer, None, &others);
        plan.pipe.vary(&mut request, true);
        let flags = uapi::ATOMIC_TEST_ONLY | uapi::ATOMIC_ALLOW_MODESET;
        let tested = card.commit(&request, flags, 0);
        card.destroy_blob(blob).unwrap();
        scanout::remove(&mut renderer, &card, &made).unwrap();
        println!("{}: VRR, {tested:?}", plan.name);
        tested.expect("the kernel passes it");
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
