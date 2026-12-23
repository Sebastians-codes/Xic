use super::*;
use crate::config;

fn facts<'a>(app_id: &'a str, title: &'a str) -> Facts<'a> {
    Facts {
        app_id,
        title,
        dialog: false,
        x11: false,
    }
}

#[test]
fn accepts_text_a_pattern_stands_for() {
    for (pattern, text) in [
        ("foot", "foot"),
        ("*", ""),
        ("org.*.Calculator", "org.gnome.Calculator"),
        ("*Picture*in*", "Picture in picture"),
        ("Open *", "Open File"),
        ("*a*a", "aa"),
    ] {
        assert!(fits(pattern, text), "{pattern} {text}");
    }
}

#[test]
fn rejects_text_a_pattern_does_not_stand_for() {
    for (pattern, text) in [
        ("foot", "footclient"),
        ("foot*", "a foot"),
        ("a*a", "a"),
        ("*a*a*", "a"),
        ("*.kcalc", "org.kde.kcalc.old"),
    ] {
        assert!(!fits(pattern, text), "{pattern} {text}");
    }
}

const RULES: [Rule; 3] = [
    Rule {
        app_id: Some("a*"),
        set: Set {
            opacity: Some(50),
            float: Some(true),
            ..Set::NONE
        },
        ..Rule::ANY
    },
    Rule {
        title: Some("t"),
        x11: Some(false),
        set: Set {
            opacity: Some(80),
            ..Set::NONE
        },
        ..Rule::ANY
    },
    Rule {
        dialog: Some(true),
        set: Set {
            focus: Some(false),
            ..Set::NONE
        },
        ..Rule::ANY
    },
];

#[test]
fn accepts_later_rules_over_earlier_field_by_field() {
    let matched = Matched::of(&RULES, &facts("app", "t"));
    assert_eq!(matched.numbers().collect::<Vec<_>>(), [1, 2]);
    assert_eq!(matched.set.opacity, Some(80));
    assert_eq!(matched.set.float, Some(true));
    assert_eq!(matched.set.focus, None);
}

#[test]
fn rejects_a_rule_one_of_whose_conditions_fails() {
    let mut facts = facts("b", "t");
    facts.x11 = true;
    assert_eq!(Matched::of(&RULES, &facts), Matched::default());
}

#[test]
fn accepts_only_what_is_newly_matched_later() {
    let mut matched = Matched::of(&RULES, &facts("app", ""));
    let late = Matched::of(&RULES, &facts("app", "t"));
    let set = matched.and(&RULES, late).unwrap();
    assert_eq!((set.opacity, set.float), (Some(80), None));
    assert_eq!(matched, late);
    assert_eq!(matched.and(&RULES, late), None);
}

#[test]
fn accepts_the_shipped_rules() {
    assert!(config::RULES.len() <= MOST_RULES);
    for rule in config::RULES {
        let set = rule.set;
        assert!(
            set.opacity.is_none_or(|o| (1..=100).contains(&o)),
            "{rule:?}"
        );
        assert!(
            set.place.is_none_or(|(x, y)| x <= 100 && y <= 100),
            "{rule:?}"
        );
        assert!(set.size.is_none_or(|(w, h)| w > 0 && h > 0), "{rule:?}");
        let workspaces = 1..=config::WORKSPACES.len();
        let on = set.workspace.map(usize::from);
        assert!(on.is_none_or(|w| workspaces.contains(&w)), "{rule:?}");
    }
}
