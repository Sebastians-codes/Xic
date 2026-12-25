//! `wlr-output-management`: the monitors as tools that arrange monitors see
//! them, and what they may change of them. A head for each, which comes and
//! goes with it; only their scales can be set.

use wire::codec::Fixed;
use wire::proto::{
    Iface, zwlr_output_configuration_v1 as configuration, zwlr_output_head_v1 as head_v1,
    zwlr_output_manager_v1 as manager, zwlr_output_mode_v1 as mode_v1,
};

use super::{Cx, Data, Fault, Object, OutputInfo, Server, Shared, Wish};
use crate::render::scale;

/// The versions that added the head's make and model, a mode's and a head's
/// release, and adaptive sync.
const NAMED_SINCE: u32 = 2;
const RELEASE_SINCE: u32 = 3;
const SYNC_SINCE: u32 = 4;

/// What a bound manager has been told: a head for each monitor, and the
/// serial of the last `done`.
#[derive(Debug, Default, Clone)]
pub struct Told {
    heads: Vec<Head>,
    serial: u32,
}

/// A head of ours: the output it is, its current mode, and what was said.
#[derive(Debug, Clone)]
struct Head {
    output: u32,
    object: u32,
    mode: u32,
    info: OutputInfo,
}

/// What a configuration being put together says.
#[derive(Debug, Default, Clone)]
pub struct Draft {
    /// The configuration serial it was made for.
    pub serial: u32,
    pub used: bool,
    pub heads: Vec<Configured>,
    /// Something asked cannot be done here.
    pub wrong: bool,
}

/// What it says of one head.
#[derive(Debug, Clone, Copy)]
pub struct Configured {
    /// The registry name of the head's output.
    pub output: u32,
    pub choice: Choice,
    pub scale: Option<u32>,
    /// A bit for each property set, which may be set once.
    pub set: u8,
}

impl Configured {
    pub fn new(output: u32, choice: Choice) -> Self {
        Configured {
            output,
            choice,
            scale: None,
            set: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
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

    /// A manager is bound: it hears of every head, and then `done`.
    pub fn manage_outputs(&mut self, manager: u32) -> Result<(), Fault> {
        let mut told = Told::default();
        for (output, info) in outputs(self.shared) {
            told.heads.push(self.introduce_head(manager, output, info)?);
        }
        self.outputs_done(manager, told)
    }

    /// Ends what belongs together, and keeps what has been told.
    fn outputs_done(&mut self, manager: u32, mut told: Told) -> Result<(), Fault> {
        told.serial = self.shared.outputs.serial();
        let serial = told.serial;
        self.resources
            .set(manager, Data::OutputManager(Box::new(told)));
        self.send(manager, |out| manager::ev::done(out, manager, serial))
    }

    fn introduce_head(
        &mut self,
        manager: u32,
        output: u32,
        info: OutputInfo,
    ) -> Result<Head, Fault> {
        let version = self.version_of(manager);
        let full = || Fault::implementation(manager, "too many objects of ours");
        let head = self
            .server_object(Iface::ZwlrOutputHeadV1, version)
            .ok_or_else(full)?;
        self.resources.set(head, Data::OutputHead(output));
        self.send(manager, |out| manager::ev::head(out, manager, head))?;
        self.send(head, |out| {
            head_v1::ev::name(out, head, &info.name)?;
            head_v1::ev::description(out, head, &info.identity())?;
            if version >= NAMED_SINCE {
                head_v1::ev::make(out, head, &info.make)?;
                head_v1::ev::model(out, head, &info.model)?;
                head_v1::ev::serial_number(out, head, &info.serial)?;
            }
            Ok(())
        })?;
        let mode = self
            .introduce_mode(head, output, &info)
            .ok_or_else(full)??;
        self.send(head, |out| {
            head_v1::ev::enabled(out, head, 1)?;
            head_v1::ev::current_mode(out, head, mode)?;
            head_v1::ev::position(out, head, info.position.0, info.position.1)?;
            head_v1::ev::transform(out, head, 0)?;
            head_v1::ev::scale(out, head, fixed(info.scale))?;
            if version >= SYNC_SINCE {
                head_v1::ev::adaptive_sync(out, head, head_v1::adaptive_sync_state::DISABLED)?;
            }
            Ok(())
        })?;
        Ok(Head {
            output,
            object: head,
            mode,
            info,
        })
    }

    /// A new mode of `head`: the window as it is. `None` if the client holds
    /// too many objects of ours.
    fn introduce_mode(
        &mut self,
        head: u32,
        output: u32,
        info: &OutputInfo,
    ) -> Option<Result<u32, Fault>> {
        let version = self.version_of(head);
        let mode = self.server_object(Iface::ZwlrOutputModeV1, version)?;
        self.resources.set(mode, Data::OutputMode(output));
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

    /// Tells a manager how the monitors changed since it last heard.
    fn retell(&mut self, manager: u32) -> Result<(), Fault> {
        let Data::OutputManager(told) = self.resources.data(manager) else {
            return Ok(());
        };
        let mut told = Told::clone(told);
        if told.serial == self.shared.outputs.serial() {
            return Ok(());
        }
        let now = outputs(self.shared);
        let mut heads = std::mem::take(&mut told.heads);
        for mut head in heads.drain(..) {
            match now.iter().find(|o| o.0 == head.output) {
                Some((_, info)) => {
                    self.change_head(&mut head, info)?;
                    told.heads.push(head);
                }
                None => self.retire_head(&head)?,
            }
        }
        for (output, info) in now {
            if !told.heads.iter().any(|h| h.output == output) {
                told.heads.push(self.introduce_head(manager, output, info)?);
            }
        }
        self.outputs_done(manager, told)
    }

    /// Says of a head what is not as it was.
    fn change_head(&mut self, head: &mut Head, info: &OutputInfo) -> Result<(), Fault> {
        let (before, object) = (head.info.clone(), head.object);
        // Released already by a client quick about it.
        if self.objects.get(object).is_none() {
            return Ok(());
        }
        if (before.window, before.refresh) != (info.window, info.refresh) {
            // A client that releases none keeps its old picture for now.
            let Some(mode) = self.introduce_mode(object, head.output, info) else {
                return Ok(());
            };
            let old = std::mem::replace(&mut head.mode, mode?);
            let mode = head.mode;
            self.send(object, |out| head_v1::ev::current_mode(out, object, mode))?;
            self.retire_mode(old)?;
        }
        if before.position != info.position {
            let (x, y) = info.position;
            self.send(object, |out| head_v1::ev::position(out, object, x, y))?;
        }
        if before.scale != info.scale {
            let scale = fixed(info.scale);
            self.send(object, |out| head_v1::ev::scale(out, object, scale))?;
        }
        head.info = info.clone();
        Ok(())
    }

    /// A monitor went: so do its head and that head's mode.
    fn retire_head(&mut self, head: &Head) -> Result<(), Fault> {
        self.retire_mode(head.mode)?;
        let object = head.object;
        if self.objects.get(object).is_none() {
            return Ok(());
        }
        let version = self.version_of(object);
        self.send(object, |out| head_v1::ev::finished(out, object))?;
        // Older clients cannot say they are done with it: it ends here.
        match version < RELEASE_SINCE {
            true => self.destroy(object),
            false => Ok(()),
        }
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

    /// Whether `mode` is the one some manager of the client has as current of
    /// the head of `output`.
    pub fn current_mode(&self, mode: u32, output: u32) -> bool {
        self.resources.iter().any(|(_, data)| {
            let Data::OutputManager(told) = data else {
                return false;
            };
            let mut heads = told.heads.iter();
            heads.any(|h| h.output == output && h.mode == mode)
        })
    }

    /// Whether a configuration says nothing of a monitor it must: of any at
    /// all, or, made for the monitors as they are, of one of them.
    pub fn left_out(&self, draft: &Draft) -> bool {
        let said = |output| draft.heads.iter().any(|h| h.output == output);
        let mut there = self.shared.outputs.iter();
        match draft.serial == self.shared.outputs.serial() {
            true => there.any(|o| !said(o.global)),
            false => draft.heads.is_empty() && there.next().is_some(),
        }
    }

    /// Answers an `apply` or a `test` of configuration `object`.
    pub fn judge_outputs(&mut self, object: u32, draft: &Draft, apply: bool) -> Result<(), Fault> {
        let stale = draft.serial != self.shared.outputs.serial();
        let disables = draft.heads.iter().any(|h| h.choice == Choice::Disabled);
        let cannot = draft.wrong || disables || self.shared.lock.covered();
        if !stale && !cannot && apply {
            for head in &draft.heads {
                let on = self.shared.outputs.get(head.output).map(|o| &o.info);
                // Tools say what every head is to be: only a change is a
                // choice, which the monitor then keeps as its own.
                if let (Some(info), Some(scale)) = (on, head.scale)
                    && info.scale != scale
                {
                    let monitor = info.number;
                    self.shared.wishes.push(Wish::Scale { monitor, scale });
                }
            }
        }
        self.send(object, |out| match (stale, cannot) {
            (true, _) => configuration::ev::cancelled(out, object),
            (_, true) => configuration::ev::failed(out, object),
            _ => configuration::ev::succeeded(out, object),
        })
    }
}

/// The monitors as clients see them, by registry name.
fn outputs(shared: &Shared) -> Vec<(u32, OutputInfo)> {
    let all = shared.outputs.iter();
    all.map(|o| (o.global, o.info.clone())).collect()
}

impl Server {
    /// The monitors changed: everyone who arranges them hears.
    pub(super) fn tell_managers(&mut self) {
        self.each_client(|cx| {
            cx.each(
                |d| matches!(d, Data::OutputManager(_)),
                |cx, object, _| cx.retell(object),
            )
        });
    }
}
