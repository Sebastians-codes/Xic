use super::*;

const LOGO: Held = Held {
    shift: false,
    ctrl: false,
    alt: false,
    logo: true,
};
const SHIFT: Held = Held {
    shift: true,
    ..LOGO
};
const LOGO_ALT: Held = Held { alt: true, ..LOGO };
const ALT: Held = Held {
    logo: false,
    alt: true,
    ..LOGO
};

fn layout(code: u32, held: Held) -> Option<Action> {
    match press(code, held, false)? {
        Command::Layout(action) => Some(action),
        other => panic!("{other:?}"),
    }
}

#[test]
fn accepts_focus_and_move_on_letters_and_arrows() {
    use Horizontal::{Left, Right};
    use Vertical::{Down, Up};
    for (letter, arrow, to) in [(key::H, key::LEFT, Left), (key::L, key::RIGHT, Right)] {
        for code in [letter, arrow] {
            assert_eq!(layout(code, LOGO), Some(Action::FocusColumn(to)));
            let moved = Action::MoveColumn { to, cross: true };
            assert_eq!(layout(code, SHIFT), Some(moved));
        }
    }
    for (letter, arrow, to) in [(key::J, key::DOWN, Down), (key::K, key::UP, Up)] {
        for code in [letter, arrow] {
            assert_eq!(layout(code, LOGO), Some(Action::FocusWindow(to)));
            assert_eq!(layout(code, SHIFT), Some(Action::MoveWindow(to)));
        }
    }
}

#[test]
fn accepts_the_other_layout_binds() {
    use Action::*;
    let plain = [
        (key::R, CyclePresetWidth),
        (key::MINUS, ShrinkWidth),
        (key::EQUAL, GrowWidth),
        (key::F, TogglePinFull),
        (key::Q, CloseFocused),
        (key::V, ToggleFloating),
    ];
    for (code, action) in plain {
        assert_eq!(layout(code, LOGO), Some(action));
    }
    assert_eq!(layout(key::F, SHIFT), Some(ToggleFullscreen));
    assert_eq!(layout(key::V, SHIFT), Some(ToggleFloatingFocus));
    let stay = |to| MoveColumn { to, cross: false };
    assert_eq!(layout(key::COMMA, SHIFT), Some(stay(Horizontal::Left)));
    assert_eq!(layout(key::DOT, SHIFT), Some(stay(Horizontal::Right)));
    let consume = ConsumeOrExpel(Horizontal::Left);
    assert_eq!(layout(key::H, LOGO_ALT), Some(consume));
    let expel = ConsumeOrExpel(Horizontal::Right);
    assert_eq!(layout(key::L, LOGO_ALT), Some(expel));
}

#[test]
fn accepts_digits_as_workspaces_one_to_ten() {
    for (code, index) in [(key::DIGIT_1, 0), (key::DIGIT_1 + 6, 6), (key::DIGIT_0, 9)] {
        let ws = WorkspaceId(index);
        assert_eq!(layout(code, LOGO), Some(Action::FocusWorkspace(ws)));
        let moved = Action::MoveColumnToWorkspace(ws);
        assert_eq!(layout(code, SHIFT), Some(moved));
    }
}

#[test]
fn rejects_keys_without_mod_or_with_extra_modifiers() {
    let none = Held::default();
    let ctrl = Held { ctrl: true, ..LOGO };
    let all = Held { alt: true, ..SHIFT };
    for held in [none, ctrl, all, ALT] {
        assert_eq!(press(key::H, held, false), None, "{held:?}");
    }
}

#[test]
fn rejects_unbound_keys() {
    for code in [0, 30, key::COMMA, 200] {
        assert_eq!(press(code, LOGO, false), None, "{code}");
    }
    assert_eq!(press(key::R, SHIFT, false), None);
    assert_eq!(press(key::J, LOGO_ALT, false), None);
}

#[test]
fn accepts_alt_as_mod_when_asked_with_ctrl_for_the_second_modifier() {
    let focus = Command::Layout(Action::FocusColumn(Horizontal::Left));
    assert_eq!(press(key::H, ALT, true), Some(focus.clone()));
    let consume = Command::Layout(Action::ConsumeOrExpel(Horizontal::Left));
    let alt_ctrl = Held { ctrl: true, ..ALT };
    assert_eq!(press(key::H, alt_ctrl, true), Some(consume.clone()));
    // Super keeps working as before.
    assert_eq!(press(key::H, LOGO, true), Some(focus));
    assert_eq!(press(key::H, LOGO_ALT, true), Some(consume));
}

#[test]
fn rejects_ctrl_alone_as_mod_even_with_alt_as_mod() {
    let ctrl = Held {
        ctrl: true,
        ..Held::default()
    };
    assert_eq!(press(key::H, ctrl, true), None);
}

#[test]
fn accepts_the_emergency_exit_and_rejects_half_of_it() {
    let both = Held { ctrl: true, ..ALT };
    for alt_is_mod in [false, true] {
        let quit = press(key::BACKSPACE, both, alt_is_mod);
        assert_eq!(quit, Some(Command::Quit));
        // Half of it is at most the launcher's bind, never the exit.
        let half = press(key::BACKSPACE, ALT, alt_is_mod);
        assert_eq!(half, alt_is_mod.then_some(Command::Spawn(Spawn::Launcher)));
    }
}

#[test]
fn accepts_mod_wheel_and_rejects_the_bare_wheel() {
    assert_eq!(wheel(true, LOGO, false), Some(Vertical::Down));
    assert_eq!(wheel(false, ALT, true), Some(Vertical::Up));
    assert_eq!(wheel(true, Held::default(), true), None);
    assert_eq!(wheel(true, ALT, false), None);
    assert_eq!(wheel(true, SHIFT, false), None);
}

#[test]
fn accepts_focus_move_and_width_for_repeating() {
    for code in [key::H, key::J, key::R, key::MINUS, key::EQUAL] {
        assert!(repeats(&layout(code, LOGO).unwrap()), "{code}");
    }
    for code in [key::L, key::K, key::COMMA] {
        assert!(repeats(&layout(code, SHIFT).unwrap()), "{code}");
    }
    assert!(repeats(&layout(key::H, LOGO_ALT).unwrap()));
}

#[test]
fn rejects_repeating_what_opens_closes_toggles_or_switches() {
    for code in [key::Q, key::F, key::DIGIT_1] {
        assert!(!repeats(&layout(code, LOGO).unwrap()), "{code}");
    }
    for code in [key::F, key::DIGIT_1] {
        assert!(!repeats(&layout(code, SHIFT).unwrap()), "{code}");
    }
}

#[test]
fn accepts_mod_shift_o_for_the_overlay_and_rejects_o_otherwise() {
    assert_eq!(press(key::O, SHIFT, false), Some(Command::ToggleOverlay));
    let scanout = Some(Command::ToggleDirectScanout);
    assert_eq!(press(key::D, SHIFT, false), scanout);
    let alt_shift = Held { shift: true, ..ALT };
    assert_eq!(press(key::O, alt_shift, true), Some(Command::ToggleOverlay));
    for held in [LOGO, LOGO_ALT, Held::default()] {
        assert_eq!(press(key::O, held, false), None, "{held:?}");
    }
}

#[test]
fn reads_the_standard_modifier_bits() {
    assert_eq!(Held::from_xkb(0x40), LOGO);
    assert_eq!(Held::from_xkb(0x41), SHIFT);
    assert_eq!(Held::from_xkb(0x08), ALT);
    // Caps lock and Num lock change nothing.
    assert_eq!(Held::from_xkb(0x12), Held::default());
}

#[test]
fn accepts_the_program_binds() {
    let spawn = |code, held| match press(code, held, false) {
        Some(Command::Spawn(spawn)) => Some(spawn),
        _ => None,
    };
    assert_eq!(spawn(key::ENTER, LOGO), Some(Spawn::Terminal));
    assert_eq!(spawn(key::BACKSPACE, LOGO), Some(Spawn::Launcher));
    assert_eq!(spawn(key::ESC, LOGO), Some(Spawn::PowerMenu));
    assert_eq!(spawn(key::W, LOGO), Some(Spawn::Wallpaper));
    assert_eq!(spawn(key::W, SHIFT), Some(Spawn::WallpaperPicker));
    let lock = Held { ctrl: true, ..LOGO };
    assert_eq!(spawn(key::L, lock), Some(Spawn::Lock));
    // Hardware keys need nothing held.
    assert_eq!(spawn(key::MUTE, Held::default()), Some(Spawn::Mute));
    assert_eq!(spawn(key::VOLUME_UP, SHIFT), Some(Spawn::VolumeUp));
}

#[test]
fn rejects_program_keys_without_mod_or_with_extra_modifiers() {
    let none = Held::default();
    for code in [key::ENTER, key::W, key::ESC, key::BACKSPACE] {
        assert_eq!(press(code, none, false), None, "{code}");
    }
    assert_eq!(press(key::ENTER, SHIFT, false), None);
    assert_eq!(press(key::ENTER, LOGO_ALT, false), None);
    // With Alt as Mod, Ctrl+Alt+L keeps meaning expel.
    let ctrl_alt = Held { ctrl: true, ..ALT };
    let expel = Command::Layout(Action::ConsumeOrExpel(Horizontal::Right));
    assert_eq!(press(key::L, ctrl_alt, true), Some(expel));
}

#[test]
fn accepts_mod_binds_as_such_and_rejects_media_keys_and_the_exit() {
    let bound = |code, mask| {
        let command = press(code, Held::from_xkb(mask), false).expect("a bind");
        modded(code, &command)
    };
    assert!(bound(key::H, 0x40));
    assert!(bound(key::ENTER, 0x40));
    assert!(!bound(key::VOLUME_UP, 0));
    assert!(!bound(key::BACKSPACE, 0x0c));
}

const CTRL_ALT: Held = Held {
    shift: false,
    ctrl: true,
    alt: true,
    logo: false,
};

#[test]
fn accepts_ctrl_alt_function_keys_as_terminal_switches() {
    for (code, vt) in [
        (key::F1, 1),
        (key::F2, 2),
        (key::F10, 10),
        (key::F11, 11),
        (key::F12, 12),
    ] {
        assert_eq!(
            press(code, CTRL_ALT, false),
            Some(Command::Session(Session::SwitchVt(vt)))
        );
    }
    assert!(while_locked(&Command::Session(Session::SwitchVt(2))));
}

#[test]
fn rejects_function_keys_without_both_ctrl_and_alt() {
    let ctrl = Held {
        alt: false,
        ..CTRL_ALT
    };
    for held in [Held::default(), ctrl, ALT, LOGO] {
        assert_eq!(press(key::F2, held, false), None, "{held:?}");
    }
}

#[test]
fn accepts_mod_space_as_the_next_layout() {
    assert_eq!(
        press(key::SPACE, LOGO, false),
        Some(Command::Session(Session::NextLayout))
    );
    assert!(while_locked(&Command::Session(Session::NextLayout)));
}

#[test]
fn rejects_space_without_mod_or_with_shift() {
    assert_eq!(press(key::SPACE, Held::default(), false), None);
    assert_ne!(
        press(key::SPACE, SHIFT, false),
        Some(Command::Session(Session::NextLayout))
    );
}

const PLAIN_SHIFT: Held = Held {
    shift: true,
    ctrl: false,
    alt: false,
    logo: false,
};

#[test]
fn accepts_print_as_a_screenshot_of_a_region_and_shift_print_of_the_screen() {
    let shot = |held| press(key::PRINT, held, false);
    let region = Some(Command::Spawn(Spawn::Screenshot));
    let screen = Some(Command::Spawn(Spawn::ScreenshotScreen));
    assert_eq!(shot(Held::default()), region);
    assert_eq!(shot(PLAIN_SHIFT), screen);
    // Not a Mod bind: a locked pointer stays locked.
    assert!(!modded(key::PRINT, &Command::Spawn(Spawn::Screenshot)));
}

#[test]
fn rejects_screenshots_while_locked_and_print_with_other_modifiers() {
    assert!(!while_locked(&Command::Spawn(Spawn::Screenshot)));
    assert!(!while_locked(&Command::Spawn(Spawn::ScreenshotScreen)));
    for held in [CTRL_ALT, ALT] {
        let command = press(key::PRINT, held, false);
        assert!(
            !matches!(
                command,
                Some(Command::Spawn(Spawn::Screenshot | Spawn::ScreenshotScreen))
            ),
            "{held:?}"
        );
    }
}

#[test]
fn alt_tab_starts_choosing_and_shift_goes_back() {
    let alt = Held {
        alt: true,
        ..Held::default()
    };
    let shift = Held { shift: true, ..alt };
    let step = |back, same_app| Some(Command::Switch(Switch::Step { back, same_app }));
    assert_eq!(press(key::TAB, alt, false), step(false, false));
    assert_eq!(press(key::TAB, shift, false), step(true, false));
    assert_eq!(press(key::GRAVE, alt, false), step(false, true));
    // Alt standing in for Mod changes nothing of it.
    assert_eq!(press(key::TAB, alt, true), step(false, false));
    assert_eq!(switching(key::ESC, alt), Some(Switch::Stay));
}

#[test]
fn tab_is_the_window_s_with_anything_but_alt_and_shift() {
    let alt = Held {
        alt: true,
        ..Held::default()
    };
    let others = [
        Held::default(),
        Held { ctrl: true, ..alt },
        Held { logo: true, ..alt },
    ];
    for held in others {
        assert_eq!(press(key::TAB, held, false), None, "{held:?}");
        assert_eq!(switching(key::ESC, held), None, "{held:?}");
    }
}
