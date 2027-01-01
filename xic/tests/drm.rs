//! The display's side of the tty backend against this machine's cards, as far
//! as it goes while another session holds them: asking what there is and
//! making framebuffers of Vulkan's images. Nothing is committed.
#![cfg(feature = "hw")]

use layout::Size;
use xic::backend::drm::atomic::Request;
use xic::backend::drm::dumb::{ARGB8888, Dumb};
use xic::backend::drm::plan::Wanted;
use xic::backend::drm::{Drm, Hotplug, XRGB8888, choose, plan, scanout, uapi};
use xic::backend::drm_node::DrmNode;
use xic::desktop::Options;
use xic::event_loop::EventLoop;
use xic::modes::Wish;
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
            "{}: {} \"{}\" {}x{} at {} mHz, {} layouts, VRR {}, tearing flips {}",
            path.display(),
            plan.name,
            plan.id,
            size.w,
            size.h,
            choose::millihertz(&plan.mode),
            plan.modifiers.len(),
            plan.vrr_capable,
            plan.tears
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

/// A client's buffer as `gamescope -f` would make one: the monitor's size,
/// exported from Vulkan by a device of its own. While another session holds
/// the display the kernel tries no commit of ours: then only the framebuffer
/// is proven, and the output says so.
#[test]
fn a_clients_buffer_the_size_of_the_monitor_can_be_tried_for_scanout() {
    let (path, card, plans) = plan::find(None, None).expect("a card with a display");
    let node = DrmNode::of(&path).unwrap();
    let mut client = Renderer::new(Some(node)).expect("the card's GPU");
    let (_, offered) = client.client_formats().expect("dmabuf support");
    for plan in &plans {
        let size = Size {
            w: plan.mode.hdisplay.into(),
            h: plan.mode.vdisplay.into(),
        };
        let sampled = offered.iter().filter(|o| o.fourcc == XRGB8888);
        let sampled: Vec<u64> = sampled.map(|o| o.modifier).collect();
        let (on_plane, off_plane): (Vec<u64>, Vec<u64>) =
            sampled.iter().partition(|m| plan.modifiers.contains(m));
        println!(
            "{}: offered to clients and on the plane: {on_plane:#x?}",
            plan.name
        );
        println!("{}: offered to clients only: {off_plane:#x?}", plan.name);
        let drawable = client.modifiers();
        let both: Vec<u64> = drawable
            .into_iter()
            .filter(|m| on_plane.contains(m))
            .collect();
        let export = client.share(size, &both).expect("an exportable image");
        let framebuffer = card.add_framebuffer(size, XRGB8888, &export);
        let framebuffer = framebuffer.expect("a framebuffer of a client's buffer");
        let request = plan.pipe.flip(framebuffer, None);
        match card.commit(&request, uapi::ATOMIC_TEST_ONLY, 0) {
            Ok(()) => println!("{}: the test of a flip to it passes", plan.name),
            Err(e) if e.raw_os_error() == Some(libc::EACCES) => {
                println!("{}: the display is another's, no test: {e}", plan.name);
            }
            Err(e) => panic!("{}: the flip is refused: {e}", plan.name),
        }
        card.remove_framebuffer(framebuffer).expect("let go");
    }
}

/// What a cursor plane needs, as far as it goes without the display: a plane
/// for every display, and buffers of the kernel's own with their
/// framebuffers.
#[test]
fn accepts_dumb_buffers_for_every_displays_cursor_plane() {
    let (_, card, plans) = plan::find(None, None).expect("a card with a display");
    let mut planes = Vec::new();
    for plan in &plans {
        let plane = plan.pipe.pointer.map(|o| o.plane).expect("a cursor plane");
        let size = plan.cursor_size.expect("its buffers' size");
        println!("{}: cursor plane {plane}, buffers of {size:?}", plan.name);
        planes.push(plane);
        let mut buffer = Dumb::new(&card, size, ARGB8888).expect("a dumb buffer");
        buffer.write(&vec![0x8040_2010; (size.0 * size.1) as usize]);
        assert!(buffer.framebuffer != 0);
        buffer.remove(&card);
    }
    planes.dedup();
    assert_eq!(planes.len(), plans.len(), "one of its own for each");
}

/// The same for what lies over a game, on the planes that are left.
#[test]
fn accepts_dumb_buffers_for_every_displays_overlay_plane() {
    let (_, card, plans) = plan::find(None, None).expect("a card with a display");
    let mut planes = Vec::new();
    for plan in &plans {
        let plane = plan.pipe.above.map(|o| o.plane).expect("an overlay plane");
        let size = xic::config::OVERLAY_SIZE;
        println!("{}: overlay plane {plane}, buffers of {size:?}", plan.name);
        planes.push(plane);
        let buffer = Dumb::new(&card, size, ARGB8888).expect("a dumb buffer");
        buffer.remove(&card);
    }
    planes.dedup();
    assert_eq!(planes.len(), plans.len(), "one of its own for each");
}

/// How the card is left at the end: a framebuffer closed rather than
/// removed, which would darken a display showing it. Nothing is on screen
/// here; that the kernel knows the request and then forgets the framebuffer
/// is what can be seen without the display.
#[test]
fn accepts_closing_a_framebuffer_and_rejects_closing_it_twice() {
    let (_, card, _) = plan::find(None, None).expect("a card with a display");
    let buffer = Dumb::new(&card, (64, 64), XRGB8888).expect("a dumb buffer");
    let framebuffer = buffer.framebuffer;
    card.close_framebuffer(framebuffer).expect("closed");
    assert!(card.close_framebuffer(framebuffer).is_err());
    buffer.leave(&card);
}

/// Only asks: nothing is set.
#[test]
fn every_display_lists_its_modes_with_the_one_it_is_to_have_among_them() {
    let (path, card, plans) = plan::find(None, None).expect("a card with a display");
    for plan in &plans {
        println!("{} on {}:", plan.id, path.display());
        for mode in &plan.modes {
            let hertz = f64::from(mode.refresh) / 1000.0;
            println!("  {}x{} {hertz} {}", mode.size.w, mode.size.h, mode.usual);
        }
        let marked = plan.modes.iter().filter(|m| m.current && m.usual);
        assert_eq!(marked.count(), 1, "nobody chose anything");
        assert!(!plan.chosen());
    }
    // Every one listed is the one planned once it is wished for.
    let plan = &plans[0];
    for mode in &plan.modes {
        let wish = Wish {
            name: plan.id.to_string(),
            size: mode.size,
            refresh: Some(mode.refresh),
        };
        let wanted = Wanted {
            wishes: vec![wish],
            ..Wanted::default()
        };
        let (_, found) = plan::plans(&card, None, &[], &wanted, false).expect("the card answers");
        let same = found
            .iter()
            .find(|p| p.name == plan.name)
            .expect("it is there");
        let current = same.modes.iter().find(|m| m.current).expect("it has one");
        assert_eq!((current.size, current.refresh), (mode.size, mode.refresh));
    }
}

#[test]
fn rejects_a_connector_this_machine_does_not_have() {
    assert!(plan::find(None, Some("DP-99")).is_err());
}

/// While another session holds the display, whose kernel then refuses what
/// this would commit; else nothing is tried.
#[test]
fn a_display_changes_its_mode_in_place_and_goes_back() {
    let (path, card, plans) = plan::find(None, None).expect("a card with a display");
    let asked = card.commit(&Request::default(), uapi::ATOMIC_TEST_ONLY, 0);
    let refused = asked.err().and_then(|e| e.raw_os_error());
    if refused != Some(libc::EACCES) {
        println!("the display is nobody's: not tried ({refused:?})");
        return;
    }
    let plan = plans[0].clone();
    let other = plan.modes.iter().find(|m| !m.usual && m.size.w >= 640);
    let Some(other) = other.copied() else {
        println!("{} has one mode only", plan.name);
        return;
    };
    let mut drm = Drm::new((&path, card, plans), None, None, None).expect("the displays");
    let mut change = |wishes| drm.want_modes(wishes).expect("the card answers");
    let shown = |changed: Vec<Hotplug>| match &changed[..] {
        [Hotplug::Here(shown)] => (shown.number, shown.size, shown.refresh),
        other => panic!("not one display changed: {other:?}"),
    };
    let wish = |refresh| Wish {
        name: plan.name.clone(),
        size: other.size,
        refresh: Some(refresh),
    };
    let there = shown(change(vec![wish(other.refresh)]));
    assert_eq!(there, (0, other.size, u64::from(other.refresh)));
    assert!(change(vec![wish(other.refresh)]).is_empty(), "it has that");
    let back = shown(change(Vec::new()));
    let usual = plan.modes.iter().find(|m| m.usual).expect("it has one");
    assert_eq!(back, (0, usual.size, u64::from(usual.refresh)));
    assert!(change(vec![wish(1)]).is_empty(), "no display has that");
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
