//! `wlr-output-management`: the monitor as tools that arrange monitors see
//! it, and what they may change of it. Nested, the mode is the host window's
//! and there is one monitor: only its scale can be set.

use wire::codec::Fixed;
use wire::proto::{
    Iface, zwlr_output_configuration_v1 as configuration, zwlr_output_head_v1 as head_v1,
    zwlr_output_manager_v1 as manager, zwlr_output_mode_v1 as mode_v1,
};

use super::{Cx, Data, Fault, Object, OutputInfo, Server, Wish};
use crate::render::scale;

/// The versions that added the head's make and model, a mode's and a head's
/// release, and adaptive sync.
const NAMED_SINCE: u32 = 2;
const RELEASE_SINCE: u32 = 3;
const SYNC_SINCE: u32 = 4;

/// What a bound manager has been told: its head and that head's mode, none
/// while there is no monitor.
#[derive(Debug, Default, Clone)]
pub struct Told {
    head: u32,
    mode: u32,
    info: Option<OutputInfo>,
}

/// What a configuration being put together says of the head.
#[derive(Debug, Default, Clone, Copy)]
pub struct Draft {
    /// The configuration serial it was made for.
    pub serial: u32,
    pub used: bool,
    pub head: Choice,
    /// Something asked cannot be done here.
    pub wrong: bool,
    pub scale: Option<u32>,
    /// A bit for each property set, which may be set once.
    pub set: u8,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    #[default]
    Unmentioned,
    Enabled,
    Disabled,
}

/// A scale as the protocol writes it.
fn fixed(scale_120: u32) -> Fixed {
    let one = i64::from(scale::ONE);
    let steps = (i64::from(scale_120) * 256 + one / 2) / one;
    Fixed(i32::try_from(steps).unwrap_or(256))
}

impl Cx<'_> {
    /// An object of ours at `version`, or the newest its interface has.
    fn server_object(&mut self, iface: Iface, version: u32) -> Option<u32> {
        let version = version.min(iface.version());
        self.objects.create(Object { iface, version })
    }

    fn version_of(&self, object: u32) -> u32 {
        self.objects.get(object).map_or(1, |o| o.version)
    }

    /// A manager is bound: it hears of the head, and then `done`.
    pub fn manage_outputs(&mut self, manager: u32) -> Result<(), Fault> {
        let mut told = Told::default();
        let info = self.shared.outputs.iter().next().map(|o| o.info.clone());
        if let Some(info) = info {
            self.introduce_head(manager, &mut told, &info)?;
        }
        self.resources
            .set(manager, Data::OutputManager(Box::new(told)));
        self.outputs_done(manager)
    }

    fn outputs_done(&mut self, object: u32) -> Result<(), Fault> {
        let serial = self.shared.outputs.serial();
        self.send(object, |out| manager::ev::done(out, object, serial))
    }

    fn introduce_head(
        &mut self,
        manager: u32,
        told: &mut Told,
        info: &OutputInfo,
    ) -> Result<(), Fault> {
        let version = self.version_of(manager);
        let full = || Fault::implementation(manager, "too many objects of ours");
        let head = self
            .server_object(Iface::ZwlrOutputHeadV1, version)
            .ok_or_else(full)?;
        self.resources.set(head, Data::OutputHead);
        self.send(manager, |out| manager::ev::head(out, manager, head))?;
        self.send(head, |out| {
            head_v1::ev::name(out, head, &info.name)?;
            head_v1::ev::description(out, head, &info.model)?;
            if version >= NAMED_SINCE {
                head_v1::ev::make(out, head, &info.make)?;
                head_v1::ev::model(out, head, &info.model)?;
            }
            Ok(())
        })?;
        told.head = head;
        told.mode = self.introduce_mode(head, info).ok_or_else(full)??;
        self.send(head, |out| {
            head_v1::ev::enabled(out, head, 1)?;
            head_v1::ev::current_mode(out, head, told.mode)?;
            head_v1::ev::position(out, head, info.position.0, info.position.1)?;
            head_v1::ev::transform(out, head, 0)?;
            head_v1::ev::scale(out, head, fixed(info.scale))?;
            if version >= SYNC_SINCE {
                head_v1::ev::adaptive_sync(out, head, head_v1::adaptive_sync_state::DISABLED)?;
            }
            Ok(())
        })?;
        told.info = Some(info.clone());
        Ok(())
    }

    /// A new mode of `head`: the window as it is. `None` if the client holds
    /// too many objects of ours.
    fn introduce_mode(&mut self, head: u32, info: &OutputInfo) -> Option<Result<u32, Fault>> {
        let version = self.version_of(head);
        let mode = self.server_object(Iface::ZwlrOutputModeV1, version)?;
        self.resources.set(mode, Data::OutputMode);
        let sent = self
            .send(head, |out| head_v1::ev::mode(out, head, mode))
            .and_then(|()| {
                self.send(mode, |out| {
                    mode_v1::ev::size(out, mode, info.window.0, info.window.1)?;
                    mode_v1::ev::refresh(out, mode, info.refresh)?;
                    mode_v1::ev::preferred(out, mode)
                })
            });
        Some(sent.map(|()| mode))
    }

    /// Tells manager `object` how the monitor changed.
    fn retell(&mut self, object: u32, info: &OutputInfo) -> Result<(), Fault> {
        let Data::OutputManager(told) = self.resources.data(object) else {
            return Ok(());
        };
        let mut told = (**told).clone();
        let Some(before) = told.info.clone() else {
            self.introduce_head(object, &mut told, info)?;
            self.resources
                .set(object, Data::OutputManager(Box::new(told)));
            return self.outputs_done(object);
        };
        if (before.window, before.refresh, before.scale) == (info.window, info.refresh, info.scale)
        {
            return Ok(());
        }
        let head = told.head;
        if (before.window, before.refresh) != (info.window, info.refresh) {
            // A client that releases none keeps its old picture for now.
            let Some(mode) = self.introduce_mode(head, info) else {
                return Ok(());
            };
            let old = std::mem::replace(&mut told.mode, mode?);
            let mode = told.mode;
            self.send(head, |out| head_v1::ev::current_mode(out, head, mode))?;
            self.retire_mode(old)?;
        }
        if before.scale != info.scale {
            self.send(head, |out| head_v1::ev::scale(out, head, fixed(info.scale)))?;
        }
        told.info = Some(info.clone());
        self.resources
            .set(object, Data::OutputManager(Box::new(told)));
        self.outputs_done(object)
    }

    fn retire_mode(&mut self, mode: u32) -> Result<(), Fault> {
        // Released already by a client quick about it.
        if self.objects.get(mode).is_none() {
            return Ok(());
        }
        let version = self.version_of(mode);
        self.send(mode, |out| mode_v1::ev::finished(out, mode))?;
        // Older clients cannot say they are done with it: it ends here.
        match version < RELEASE_SINCE {
            true => self.destroy(mode),
            false => Ok(()),
        }
    }

    /// Whether `mode` is the one some manager of the client has as current.
    pub fn current_mode(&self, mode: u32) -> bool {
        self.objects.iter().any(
            |(id, _)| matches!(self.resources.data(id), Data::OutputManager(t) if t.mode == mode),
        )
    }

    /// Answers an `apply` or a `test` of configuration `object`.
    pub fn judge_outputs(&mut self, object: u32, draft: Draft, apply: bool) -> Result<(), Fault> {
        let stale = draft.serial != self.shared.outputs.serial();
        let cannot = draft.wrong || draft.head == Choice::Disabled || self.shared.lock.covered();
        if !stale && !cannot && apply {
            let wish = draft.scale.map(Wish::Scale);
            self.shared.wishes.extend(wish);
        }
        self.send(object, |out| match (stale, cannot) {
            (true, _) => configuration::ev::cancelled(out, object),
            (_, true) => configuration::ev::failed(out, object),
            _ => configuration::ev::succeeded(out, object),
        })
    }
}

impl Server {
    /// The monitor changed: everyone who arranges monitors hears.
    pub(super) fn tell_managers(&mut self) {
        let info = self.shared.outputs.iter().next().map(|o| o.info.clone());
        let Some(info) = info else {
            return;
        };
        self.each_client(|cx| {
            cx.each(
                |d| matches!(d, Data::OutputManager(_)),
                |cx, object, _| cx.retell(object, &info),
            )
        });
    }
}
