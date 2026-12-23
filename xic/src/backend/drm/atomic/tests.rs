use super::*;

fn pipe() -> Pipe {
    Pipe {
        connector: 1,
        crtc: 2,
        plane: 3,
        connector_crtc: 10,
        active: 20,
        mode: 21,
        plane_props: PlaneProps {
            framebuffer: 30,
            crtc: 31,
            source: [32, 33, 34, 35],
            place: [36, 37, 38, 39],
        },
        in_fence: Some(40),
        vrr: None,
        colours: None,
        pointer: None,
        above: None,
    }
}

#[test]
fn a_flip_sets_the_framebuffer_and_its_fence() {
    let arrays = pipe().flip(7, Some(5)).arrays();
    let wanted = Arrays {
        objects: vec![3],
        counts: vec![2],
        properties: vec![30, 40],
        values: vec![7, 5],
    };
    assert_eq!(arrays, wanted);
}

#[test]
fn a_flip_names_no_fence_without_one_or_without_the_property() {
    assert_eq!(pipe().flip(7, None).arrays().properties, [30]);
    let mut blind = pipe();
    blind.in_fence = None;
    assert_eq!(blind.flip(7, Some(5)).arrays().properties, [30]);
}

#[test]
fn a_modeset_lights_the_whole_way_and_darkens_the_rest() {
    let others = [
        Other::Plane(4, 30, 31),
        Other::Crtc(5, 20, 21),
        Other::Connector(6, 10),
    ];
    let arrays = pipe().modeset(9, (200, 100), 7, None, &others).arrays();
    let wanted = Arrays {
        objects: vec![4, 5, 6, 1, 2, 3],
        counts: vec![2, 2, 1, 1, 2, 10],
        properties: vec![
            30, 31, 20, 21, 10, 10, 21, 20, 31, 32, 33, 34, 35, 36, 37, 38, 39, 30,
        ],
        values: vec![
            0,
            0,
            0,
            0,
            0,
            2,
            9,
            1,
            2,
            0,
            0,
            200 << 16,
            100 << 16,
            0,
            0,
            200,
            100,
            7,
        ],
    };
    assert_eq!(arrays, wanted);
}

/// The panel's way and a second display's, on the same card.
fn second() -> Pipe {
    Pipe {
        connector: 101,
        crtc: 102,
        plane: 103,
        ..pipe()
    }
}

#[test]
fn each_of_two_displays_is_set_by_a_request_of_its_own_objects() {
    let left_lit = [Other::Plane(4, 30, 31)];
    let first = pipe().modeset(9, (200, 100), 7, None, &left_lit).arrays();
    let other = second().modeset(8, (64, 32), 6, None, &left_lit).arrays();
    assert_eq!(first.objects, [4, 1, 2, 3]);
    assert_eq!(other.objects, [4, 101, 102, 103]);
    assert_eq!(other.counts, [2, 1, 2, 10]);
    assert_eq!(other.values[..5], [0, 0, 102, 8, 1]);
    assert_eq!(second().flip(6, None).arrays().objects, [103]);
}

#[test]
fn a_display_unplugged_has_its_whole_way_darkened() {
    let wanted = Arrays {
        objects: vec![103, 102, 101],
        counts: vec![2, 2, 1],
        properties: vec![30, 31, 20, 21, 10],
        values: vec![0; 5],
    };
    assert_eq!(second().off().arrays(), wanted);
}

#[test]
fn the_refresh_rate_varies_by_the_crtcs_property_where_it_has_one() {
    let mut request = pipe().flip(7, None);
    pipe().vary(&mut request, true);
    assert_eq!(request.to_string(), "3{30=7}");
    let able = Pipe {
        vrr: Some(22),
        ..pipe()
    };
    able.vary(&mut request, true);
    assert_eq!(request.to_string(), "3{30=7} 2{22=1}");
    // A display let go keeps its fixed rate for whoever comes next.
    assert_eq!(
        able.off().to_string(),
        "3{30=0 31=0} 2{20=0 21=0 22=0} 1{10=0}"
    );
}

#[test]
fn a_log_names_every_object_and_what_is_set_on_it() {
    let request = pipe().flip(7, Some(5));
    assert_eq!(request.to_string(), "3{30=7 40=5}");
    let others = [Other::Connector(6, 10), Other::Crtc(5, 20, 21)];
    assert_eq!(Request::dark(&others).to_string(), "6{10=0} 5{20=0 21=0}");
}

#[test]
fn a_property_set_twice_holds_the_later_value() {
    let mut request = Request::default();
    request.set(1, 2, 3);
    request.set(1, 2, 4);
    assert_eq!(request.arrays().values, [4]);
    assert_eq!(request.arrays().counts, [1]);
}

fn on_plane(at: (i32, i32), side: u32) -> OnPlane {
    OnPlane {
        framebuffer: 7,
        at,
        size: (side, side),
    }
}

fn pointed() -> Pipe {
    let props = PlaneProps {
        framebuffer: 50,
        crtc: 51,
        source: [52, 53, 54, 55],
        place: [56, 57, 58, 59],
    };
    Pipe {
        pointer: Some(Overlay { plane: 9, props }),
        ..pipe()
    }
}

#[test]
fn a_cursor_is_shown_whole_where_it_lies_also_off_the_monitor() {
    let mut request = Request::default();
    pointed().small(
        pointed().pointer,
        &mut request,
        Some(on_plane((-3, 20), 256)),
    );
    let arrays = request.arrays();
    assert_eq!(arrays.objects, [9]);
    assert_eq!(arrays.properties, [50, 51, 52, 53, 54, 55, 56, 57, 58, 59]);
    let side = 256 << 16;
    let left = (-3_i64).cast_unsigned();
    assert_eq!(arrays.values, [7, 2, 0, 0, side, side, left, 20, 256, 256]);
}

#[test]
fn a_cursor_darkens_with_its_plane_and_with_the_whole_way() {
    let mut request = Request::default();
    pointed().small(pointed().pointer, &mut request, None);
    assert_eq!(request.to_string(), "9{50=0 51=0}");
    assert!(pointed().off().to_string().starts_with("9{50=0 51=0}"));
    let mut without = Request::default();
    pipe().small(pipe().pointer, &mut without, Some(on_plane((0, 0), 64)));
    assert!(without.is_empty(), "no plane for it");
}

#[test]
fn an_object_can_be_taken_out_of_a_request() {
    let mut request = pipe().flip(7, None);
    pointed().small(pointed().pointer, &mut request, None);
    request.remove(9);
    assert_eq!(request, pipe().flip(7, None));
}

#[test]
fn both_planes_beside_the_primary_one_go_dark_with_the_way() {
    let above = Overlay {
        plane: 8,
        ..pointed().pointer.unwrap_or_default()
    };
    let way = Pipe {
        above: Some(above),
        ..pointed()
    };
    assert_eq!(way.small_planes().collect::<Vec<_>>(), [9, 8]);
    let said = way.off().to_string();
    assert!(said.starts_with("9{50=0 51=0} 8{50=0 51=0}"), "{said}");
}

#[test]
fn colours_are_told_and_taken_back_out_of_a_request() {
    let mut pipe = pipe();
    let mut request = pipe.flip(7, None);
    pipe.tint(&mut request, 9);
    assert_eq!(request, pipe.flip(7, None), "a CRTC without a table");
    pipe.colours = Some(23);
    pipe.tint(&mut request, 9);
    assert_eq!(request.arrays().values, [7, 9]);
    pipe.untinted(&mut request);
    assert_eq!(request, pipe.flip(7, None));
    let mut alone = Request::default();
    pipe.tint(&mut alone, 0);
    pipe.untinted(&mut alone);
    assert!(alone.is_empty());
}

#[test]
fn a_way_darkened_is_left_neutral() {
    let mut pipe = pipe();
    pipe.colours = Some(23);
    let arrays = pipe.off().arrays();
    let told = arrays.properties.iter().zip(&arrays.values);
    assert!(told.into_iter().any(|t| t == (&23, &0)));
}
