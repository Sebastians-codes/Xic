use super::*;
use crate::bar::notch::Geom;

/// An output with the notch bar, measured at `width` and shrunk to the notch.
fn notch_on(width: u32) -> Out {
    let (sock, peer) = std::os::unix::net::UnixStream::pair().unwrap();
    std::mem::forget(peer);
    let backend = wayland_client::backend::Backend::connect(sock).unwrap();
    let mut o = Out::new(<WlOutput as wayland_client::Proxy>::inert(backend.downgrade()));
    o.bar_configured(width);
    o.shrunk(Geom::for_screen(o.screen_w).win_w);
    o
}

#[test]
fn a_resized_output_is_measured_again_and_laid_out_anew() {
    let mut o = notch_on(1280);
    assert_eq!(o.screen_w, 1280);
    let notch = Geom::for_screen(1280).win_w;
    o.drop_mut(Kind::Sys).geom = crate::bar::nowplaying::Geom::span(900, 1200, 16);
    o.output_changed();
    assert!(!o.sized && o.measuring(), "the bar is to span the output again");
    // One still underway for the notch says nothing of the output.
    o.bar_configured(notch);
    assert_eq!(o.screen_w, 1280);
    assert!(o.measuring());
    o.bar_configured(1920);
    assert_eq!((o.screen_w, o.screen_px, o.sized), (1920, 1920, false));
    assert!(!o.measuring(), "and shrinks to the new notch");
    assert!(o.drop(Kind::Sys).geom.is_none(), "its panels are placed anew");
}

#[test]
fn a_notch_bar_says_nothing_of_the_output_and_an_unchanged_output_stays() {
    let mut o = notch_on(1280);
    o.bar_configured(Geom::for_screen(1280).win_w);
    assert_eq!(o.screen_w, 1280);
    o.output_changed();
    o.bar_configured(1280);
    assert_eq!((o.screen_w, o.measuring()), (1280, false));
}

#[test]
fn a_bar_across_the_output_follows_it_by_itself() {
    let mut o = notch_on(1280);
    o.bar_style = crate::app::scale::STYLE_FULL;
    o.bar_configured(1920);
    assert_eq!(o.screen_w, 1920);
}

#[test]
fn what_the_output_says_before_it_is_measured_changes_nothing() {
    let (sock, peer) = std::os::unix::net::UnixStream::pair().unwrap();
    std::mem::forget(peer);
    let backend = wayland_client::backend::Backend::connect(sock).unwrap();
    let mut o = Out::new(<WlOutput as wayland_client::Proxy>::inert(backend.downgrade()));
    o.output_changed();
    assert!(!o.measuring() && o.screen_w == 0);
}

#[test]
fn a_late_configure_of_the_notch_after_a_new_ui_scale_is_not_the_output() {
    let mut o = notch_on(1280);
    // What a change of UI scale does before the bar is drawn again.
    o.sized = false;
    o.bar_configured(900);
    assert_eq!(o.screen_w, 1280);
}

/// Its own width says nothing of the output's: the compositor does.
#[test]
fn a_bar_at_the_side_goes_by_what_the_compositor_says_of_the_output() {
    let mut o = notch_on(1280);
    (o.bar_style, o.bar_edge) = (crate::app::scale::STYLE_FULL, crate::app::dock::Edge::Left);
    o.bar_configured(74);
    assert_eq!(o.screen_w, 1280);
    o.is_large((1920, 1080));
    assert_eq!((o.screen_w, o.screen_px), (1920, 1920));
    // A bar across it finds out by itself.
    let mut o = notch_on(1280);
    o.is_large((1920, 1080));
    assert_eq!(o.screen_w, 1280);
}
