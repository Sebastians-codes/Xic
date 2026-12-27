use super::*;

fn layouts(text: &str) -> Layouts {
    Layouts::parse(text).unwrap_or_else(|| panic!("{text}"))
}

#[test]
fn accepts_one_to_four_layouts_each_with_a_variant_or_none() {
    let lists = [
        "us",
        "us,se",
        "us(dvorak-alt-intl),de(T3)",
        "in(tel-kagapa),cz(qwerty_bksl)",
        "us,se,de,ru(phonetic)",
    ];
    for text in lists {
        assert_eq!(layouts(text).to_string(), text);
    }
    assert_eq!(layouts(" us , se ").to_string(), "us,se");
    assert_eq!(layouts("us,us(dvorak)").count(), 2);
}

#[test]
fn rejects_what_is_no_layout_or_might_be_more_than_a_name() {
    let long = "a".repeat(LONGEST + 1);
    let bad = [
        "",
        ",",
        "us,",
        "us,se,de,ru,fr",
        "us,us",
        "us(dvorak),us(dvorak)",
        "us()",
        "us(",
        "us)",
        "(dvorak)",
        "us(a)(b)",
        "us(a,b)",
        "us se",
        "-us",
        "us(-v)",
        "us;ls",
        "us+de",
        "us:2",
        "../us",
        "us\nse",
        "us\0",
        "sé",
        &long,
    ];
    for text in bad {
        assert_eq!(Layouts::parse(text), None, "{text:?}");
    }
}

#[test]
fn accepts_each_name_for_caps_lock() {
    for (caps, name, ..) in CAPS {
        assert_eq!(Caps::parse(name), Some(caps));
        assert_eq!(caps.name(), name);
    }
}

#[test]
fn rejects_other_names_for_caps_lock() {
    for name in ["", "Escape", "caps:escape", "on"] {
        assert_eq!(Caps::parse(name), None, "{name:?}");
    }
}

#[test]
fn the_compiler_is_told_of_layouts_variants_and_caps_lock_apart() {
    let chosen = Chosen {
        layouts: layouts("us,de(neo),se"),
        caps: Caps::Control,
    };
    let told = chosen.arguments();
    assert_eq!(told[4..6], ["--layout", "us,de,se"]);
    assert_eq!(told[6..8], ["--variant", ",neo,"]);
    assert_eq!(told[8..], ["--options", "ctrl:nocaps"]);
}

/// `scripts/keymap.sh` made the embedded keymap; what is chosen at first has
/// to be that one.
#[test]
fn the_first_choice_is_what_the_embedded_keymap_was_compiled_from() {
    let script = include_str!("../../../scripts/keymap.sh");
    let told = Chosen::default().arguments();
    for pair in [&told[..2], &told[2..4], &told[4..6], &told[8..]] {
        let option = pair.join(" ");
        assert!(script.contains(&option), "{option}");
    }
    assert_eq!(told[7], ",", "no variant");
}

#[test]
fn a_layout_keeps_its_place_by_its_name_and_else_gives_way_to_the_first() {
    let before = layouts("us,se,us(dvorak)");
    let after = layouts("us(dvorak),us");
    let stays = |group| after.stays(&before, group);
    assert_eq!([stays(0), stays(1), stays(2), stays(7)], [1, 0, 0, 0]);
}

#[test]
fn caps_lock_stands_for_the_key_it_was_chosen_to_be_and_no_other_does() {
    let is = [
        (Caps::Escape, KEY_ESC),
        (Caps::Control, KEY_LEFTCTRL),
        (Caps::Super, KEY_LEFTMETA),
        (Caps::Backspace, KEY_BACKSPACE),
        (Caps::Layout, KEY_CAPSLOCK),
        (Caps::Nothing, KEY_CAPSLOCK),
    ];
    for (caps, key) in is {
        assert_eq!(caps.stands_for(KEY_CAPSLOCK), key, "{caps:?}");
        for other in [KEY_ESC, KEY_LEFTCTRL, 30] {
            assert_eq!(caps.stands_for(other), other, "{caps:?}");
        }
    }
}
