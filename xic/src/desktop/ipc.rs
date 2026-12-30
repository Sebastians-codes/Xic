//! The desktop's side of xic's shell protocol: what the layout shows it, and
//! doing what it asks.

use layout::{Action, Rect, WindowId, WorkspaceId};

use super::Desktop;
use super::settings::Change;
use crate::handlers::xic_shell_v1;
use crate::input::bindings::Spawn;
use crate::server::{Order, ShellWish, Snapshot, WindowInfo, WorkspaceInfo};

/// The bits of `xic_shell_v1.workspace_state` and `.window_state`.
const ACTIVE: u32 = 1;
const WS_FOCUSED: u32 = 2;
const FOCUSED: u32 = 1;
const FULLSCREEN: u32 = 2;
const FLOATING: u32 = 4;
const MINIMIZED: u32 = 8;

impl Desktop {
    /// Whether the layout may have changed since this was last asked.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Writes the state into `into`, titles left to whoever knows them.
    pub fn snapshot(&self, into: &mut Snapshot) {
        into.quiet = self.game.notifications();
        into.recording = self.recording_since();
        into.now = self.now;
        let layout = &self.layout;
        let current = layout.current_workspace();
        let count = layout.workspaces().len();
        into.workspaces.resize_with(count, WorkspaceInfo::default);
        into.windows.clear();
        for (at, (workspace, info)) in layout
            .workspaces()
            .iter()
            .zip(&mut into.workspaces)
            .enumerate()
        {
            let id = WorkspaceId(at);
            info.name.clear();
            info.name.push_str(workspace.name());
            info.output.clear();
            let host = layout.host_info(id).filter(|_| !layout.is_free(id));
            info.output.push_str(host.map_or("", |m| &m.connector));
            let shown = layout.shown().any(|w| w == id);
            info.state = if shown { ACTIVE } else { 0 };
            if current == id {
                info.state |= WS_FOCUSED;
            }
            let tiled = workspace.columns().iter().flat_map(|column| {
                let full = if column.fullscreen() { FULLSCREEN } else { 0 };
                column.windows().iter().map(move |&w| (w, full))
            });
            let floats = workspace.floating().iter().map(|&w| (w, FLOATING));
            for (window, state) in tiled.chain(floats) {
                let focused = layout.focus() == Some(window);
                into.windows.push(WindowInfo {
                    number: self.number_of(window),
                    client: self.clients.of(window),
                    workspace: at as u32 + 1,
                    state: state | if focused { FOCUSED } else { 0 },
                    place: (state == FLOATING).then(|| self.place_of(window)).flatten(),
                    titlebar: self.title_room(window).unwrap_or_default(),
                    ..WindowInfo::default()
                });
            }
        }
        for (window, WorkspaceId(at)) in layout.minimized() {
            into.windows.push(WindowInfo {
                number: self.number_of(window),
                client: self.clients.of(window),
                workspace: at as u32 + 1,
                state: MINIMIZED,
                ..WindowInfo::default()
            });
        }
        into.windows.sort_unstable_by_key(|w| w.number);
        into.focused_output.clear();
        let focused = layout.focused_info();
        into.focused_output
            .push_str(focused.map_or("", |m| &m.connector));
        self.write_cards(&mut into.cards);
        self.write_choice(&mut into.choice);
        self.write_settings(into);
        self.write_modes(into);
    }

    /// Where a floating window rests, from its output's corner.
    fn place_of(&self, window: WindowId) -> Option<Rect> {
        let mut rect = self.layout.placement(window)?.rect;
        let output = self.layout.host_info(self.layout.workspace_of(window)?)?;
        rect.loc.x -= output.rect.loc.x;
        rect.loc.y -= output.rect.loc.y;
        Some(rect)
    }

    pub(super) fn number_of(&self, window: WindowId) -> u32 {
        let found = self.numbers.iter().find(|n| n.0 == window);
        found.map_or(0, |n| n.1)
    }

    pub(super) fn numbered(&self, number: u32) -> Option<WindowId> {
        let found = self.numbers.iter().find(|n| n.1 == number);
        found.map(|n| n.0)
    }

    /// Whether the column holding `window` covers the output.
    fn is_fullscreen(&self, window: WindowId) -> bool {
        let mut columns = self.layout.workspaces().iter().flat_map(|w| w.columns());
        columns.any(|c| c.fullscreen() && c.windows().contains(&window))
    }

    /// Does what the shell asked to have set; `Err` says why it means
    /// nothing. A locked session is left as it is, but for the sizes and rates
    /// of its displays and the keyboard: a display that shows nothing in what
    /// was just chosen has to go back also behind the lock, and what was chosen
    /// for good is set as the session starts, which is locked, and not as it is
    /// unlocked: the password is typed on that keyboard.
    pub fn shell_set(&mut self, name: &str, value: &str) -> Result<(), String> {
        let change = self.read_setting(name, value)?;
        let always = matches!(
            change,
            Change::Modes(_) | Change::KeyboardLayouts(_) | Change::CapsLock(_)
        );
        if !self.locked || always {
            self.change(change);
        }
        Ok(())
    }

    /// Asks a client's window to close; one of xic's own closes at once.
    pub(super) fn close_window(&mut self, window: WindowId) {
        match self.clients.of(window) {
            Some(client) => self.order(Order::Close(client)),
            None => {
                self.numbers.retain(|n| n.0 != window);
                self.apply(Action::CloseWindow(window));
            }
        }
    }

    pub(super) fn shell_wish(&mut self, wish: ShellWish) {
        // Asked for also of a locked session, whose locker may have died.
        if wish == ShellWish::Lock {
            self.spawns.push(Spawn::Lock);
            return;
        }
        // Answered at once behind the lock.
        if let ShellWish::CatchKey(on) = wish {
            self.wait_for_key(on);
            return;
        }
        // A locked session is not to be rearranged, nor ended: what lies
        // beneath it would show. The emergency exit still ends it.
        if self.locked {
            return;
        }
        match wish {
            ShellWish::FocusWorkspace(number) => {
                let at = (number as usize).checked_sub(1);
                if let Some(at) = at.filter(|&at| at < self.layout.workspaces().len()) {
                    self.apply(Action::FocusWorkspace(WorkspaceId(at)));
                }
            }
            ShellWish::FocusWindow(number) => {
                if let Some(window) = self.numbered(number) {
                    self.apply(Action::Activate(window));
                }
            }
            ShellWish::GoToWindow(number) => {
                if let Some(window) = self.numbered(number) {
                    self.go_to(window);
                }
            }
            ShellWish::CloseWindow(number) => {
                if let Some(window) = self.numbered(number) {
                    self.close_window(window);
                }
            }
            ShellWish::ToggleFullscreen(number) => {
                if let Some(window) = self.numbered(number) {
                    let on = !self.is_fullscreen(window);
                    self.apply(Action::SetFullscreen { window, on });
                }
            }
            ShellWish::Act(number) => {
                if let Some(action) = xic_shell_v1::meant(number) {
                    self.apply(action);
                }
            }
            ShellWish::Quit => self.quit = true,
            ShellWish::Record => self.toggle_recording(),
            ShellWish::Lock | ShellWish::CatchKey(_) => {}
        }
    }
}

#[cfg(test)]
mod tests;
