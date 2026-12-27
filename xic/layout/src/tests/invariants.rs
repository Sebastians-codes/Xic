//! Each invariant accepts a busy, sound layout and rejects one broken by hand.

use super::*;

/// Two columns (one stacked) on 1, a window on 7.
fn busy() -> Desk {
    let mut desk = Desk::new();
    desk.open_n::<3>();
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    desk.go(7);
    desk.open();
    desk.go(1);
    desk
}

fn accepts() {
    assert_eq!(busy().layout.check(), Ok(()));
    assert_eq!(Desk::unplugged(config(5)).layout.check(), Ok(()));
}

fn rejects(invariant: &str, damage: impl FnOnce(&mut Layout)) {
    let mut desk = busy();
    damage(&mut desk.layout);
    let violation = desk.layout.check().expect_err(invariant);
    assert_eq!(violation.invariant, invariant, "{}", violation.detail);
}

#[test]
fn inv_all_accept_a_sound_layout() {
    accepts();
}

#[test]
fn inv_focus_is_live() {
    rejects("inv_focus_is_live", |l| l.workspaces[0].focus = 9);
    rejects("inv_focus_is_live", |l| {
        l.workspaces[0].columns[1].focus = 9
    });
}

#[test]
fn inv_no_empty_columns() {
    rejects("inv_no_empty_columns", |l| {
        let window = l.workspaces[6].columns[0].windows.pop().unwrap();
        l.windows.remove(window);
    });
}

#[test]
fn inv_window_in_exactly_one_place() {
    rejects("inv_window_in_exactly_one_place", |l| {
        let window = l.workspaces[0].columns[0].windows[0];
        l.workspaces[6].columns[0].windows.push(window);
    });
    rejects("inv_window_in_exactly_one_place", |l| {
        l.windows.insert(Default::default());
    });
    rejects("inv_window_in_exactly_one_place", |l| {
        let window = l.workspaces[6].columns[0].windows[0];
        l.windows.remove(window);
    });
}

#[test]
fn inv_workspace_on_one_monitor() {
    rejects("inv_workspace_on_one_monitor", |l| {
        l.monitors[1].active = l.monitors[0].active;
    });
    rejects("inv_workspace_on_one_monitor", |l| {
        l.monitors[1].active = None
    });
}

#[test]
fn inv_workspaces_fixed() {
    rejects("inv_workspaces_fixed", |l| {
        l.workspaces.pop();
    });
    rejects("inv_workspaces_fixed", |l| {
        l.workspaces[2].name = "x".into()
    });
}

#[test]
fn inv_focused_column_visible() {
    rejects("inv_focused_column_visible", |l| {
        l.workspaces[0].view.target = 5000;
        l.workspaces[0].view.offset = 5000;
    });
}

#[test]
fn inv_focused_column_visible_at_rest() {
    // Nothing moving, yet the view isn't where it should rest.
    rejects("inv_focused_column_visible", |l| {
        l.workspaces[0].view.offset += 7;
    });
    // Held by the pointer, but nothing of the column shows.
    rejects("inv_focused_column_visible", |l| {
        l.workspaces[0].view.held = true;
        l.workspaces[0].view.target = 9000;
        l.workspaces[0].view.offset = 9000;
    });
    // Nor does the pointer keep a fullscreen one partly out.
    rejects("inv_focused_column_visible", |l| {
        let ws = &mut l.workspaces[6];
        ws.columns[0].fullscreen = true;
        ws.view.held = true;
        ws.view.target += 100;
        ws.view.offset = ws.view.target;
    });
    // Nor one pinned to full width.
    rejects("inv_focused_column_visible", |l| {
        let ws = &mut l.workspaces[0];
        ws.columns[ws.focus].pinned = true;
        ws.view.held = true;
        let x = l.screen_of(WorkspaceId(0)).and_then(|s| {
            let ws = &l.workspaces[0];
            s.spans(ws).nth(ws.focus).map(|(x, _)| x)
        });
        let view = &mut l.workspaces[0].view;
        view.target = (x.unwrap() - 100).max(0);
        view.offset = view.target;
    });
}

#[test]
fn inv_no_blank_when_fits() {
    // The strip fits and the focused column stays visible, but it's shifted.
    rejects("inv_no_blank_when_fits", |l| {
        l.workspaces[6].view.target = -1;
        l.workspaces[6].view.offset = -1;
        l.workspaces[6].columns[0].width = Width::User(0.5);
    });
}

#[test]
fn inv_widths_positive() {
    rejects("inv_widths_positive", |l| {
        l.workspaces[0].columns[0].width = Width::User(0.0);
    });
    rejects("inv_widths_positive", |l| {
        l.workspaces[0].columns[0].width = Width::User(1.5);
    });
}

#[test]
fn inv_fullscreen_column_is_single() {
    rejects("inv_fullscreen_column_is_single", |l| {
        l.workspaces[0].columns[1].fullscreen = true;
    });
}
