//! `xic_shell_v1`: xic's own protocol with its shell.

use layout::{Action, Horizontal, Rect, Vertical};
use wire::proto::xic_shell_v1::{Request, action, error};

use crate::server::{Cx, Data, Fault, Object, Picture, ShellWish, Wish};

pub fn bind(cx: &mut Cx<'_>, id: u32) -> Result<(), Fault> {
    cx.resources.set(id, Data::XicShell);
    cx.listen_to_ipc(id);
    Ok(())
}

/// What an action number stands for.
pub fn meant(number: u32) -> Option<Action> {
    use Horizontal::{Left, Right};
    use Vertical::{Down, Up};
    let column = |to| Action::MoveColumn { to, cross: true };
    Some(match number {
        action::FOCUS_COLUMN_LEFT => Action::FocusColumn(Left),
        action::FOCUS_COLUMN_RIGHT => Action::FocusColumn(Right),
        action::FOCUS_WINDOW_UP => Action::FocusWindow(Up),
        action::FOCUS_WINDOW_DOWN => Action::FocusWindow(Down),
        action::MOVE_COLUMN_LEFT => column(Left),
        action::MOVE_COLUMN_RIGHT => column(Right),
        action::MOVE_WINDOW_UP => Action::MoveWindow(Up),
        action::MOVE_WINDOW_DOWN => Action::MoveWindow(Down),
        action::CONSUME_OR_EXPEL_LEFT => Action::ConsumeOrExpel(Left),
        action::CONSUME_OR_EXPEL_RIGHT => Action::ConsumeOrExpel(Right),
        action::CYCLE_WIDTH => Action::CyclePresetWidth,
        action::GROW_WIDTH => Action::GrowWidth,
        action::SHRINK_WIDTH => Action::ShrinkWidth,
        action::TOGGLE_PIN_FULL => Action::TogglePinFull,
        action::TOGGLE_FULLSCREEN => Action::ToggleFullscreen,
        action::CLOSE_FOCUSED => Action::CloseFocused,
        action::TOGGLE_FLOATING => Action::ToggleFloating,
        action::TOGGLE_FLOATING_FOCUS => Action::ToggleFloatingFocus,
        _ => return None,
    })
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let wish = match request {
        Request::Destroy => {
            cx.shared.ipc.remove(cx.client, Some(id));
            return Ok(());
        }
        Request::Dump => {
            cx.shared.ipc.ask_dump(cx.client, id);
            return Ok(());
        }
        Request::FocusWorkspace { workspace } => ShellWish::FocusWorkspace(workspace),
        Request::FocusWindow { window } => ShellWish::FocusWindow(window),
        Request::GoToWindow { window } => ShellWish::GoToWindow(window),
        Request::CloseWindow { window } => ShellWish::CloseWindow(window),
        Request::ToggleWindowFullscreen { window } => ShellWish::ToggleFullscreen(window),
        Request::Act { action } => {
            if meant(action).is_none() {
                let code = error::INVALID_ACTION;
                return Err(Fault::protocol(id, code, "no such action"));
            }
            ShellWish::Act(action)
        }
        Request::Quit => ShellWish::Quit,
        Request::Lock => ShellWish::Lock,
        Request::Record => ShellWish::Record,
        Request::CatchKey { on } => ShellWish::CatchKey(on != 0),
        Request::Set { name, value } => {
            cx.shared.ipc.ask_set(cx.client, id, name, value);
            return Ok(());
        }
        Request::TitlesSurface { surface } => return cx.show_titles_on(id, surface),
        Request::TitlebarSurface { surface } => return cx.draw_bars_on(id, surface),
        Request::TitlebarPiece {
            surface,
            part,
            window,
            x,
            y,
            width,
            height,
        } => return cx.add_bar_piece(id, surface, (part, window), [x, y, width, height]),
        Request::Pictures { surface } => return cx.begin_pictures(id, surface),
        Request::Picture {
            surface,
            window,
            x,
            y,
            width,
            height,
        } => {
            let at = Rect::new(x, y, width, height);
            return cx.add_picture(id, surface, Picture { window, at });
        }
    };
    cx.shared.wishes.push(Wish::Shell(wish));
    Ok(())
}
