//! Displays the shell switches off while the user is away
//! (`zwlr_output_power_v1`). Whatever the user does lights them all, here and
//! not in the shell: with the shell gone, nobody is to sit before a dark
//! screen. Which are dark is with the outputs; making them so is the loop's.

use wire::proto::zwlr_output_power_v1::{ev, mode};

use super::{Cx, Fault, Server};

/// More than any program needs.
const MOST: usize = 64;

/// A `zwlr_output_power_v1`.
#[derive(Debug)]
pub struct Control {
    object: u32,
    /// The registry name of its output.
    output: u32,
    /// Whether it was last told that the display is lit.
    lit: bool,
}

impl Cx<'_> {
    /// A control of the output of registry name `output`, if there is one.
    pub fn add_power_control(&mut self, object: u32, output: Option<u32>) -> Result<(), Fault> {
        if self.resources.power_controls.len() >= MOST {
            return Err(Fault::implementation(object, "too many power controls"));
        }
        let found = output.and_then(|global| self.shared.outputs.get(global));
        let Some((output, lit)) = found.map(|o| (o.global, !o.dark)) else {
            return self.send(object, |out| ev::failed(out, object));
        };
        let control = Control {
            object,
            output,
            lit,
        };
        self.resources.power_controls.push(control);
        self.tell_power_mode(object, lit)
    }

    pub fn remove_power_control(&mut self, object: u32) {
        self.resources.power_controls.retain(|c| c.object != object);
    }

    /// Switches the display `object` controls. One whose display is gone
    /// does nothing any more.
    pub fn switch_display(&mut self, object: u32, lit: bool) {
        let mut all = self.resources.power_controls.iter();
        if let Some(control) = all.find(|c| c.object == object) {
            self.shared.outputs.switch(control.output, !lit);
        }
    }

    fn tell_power_mode(&mut self, object: u32, lit: bool) -> Result<(), Fault> {
        let mode = if lit { mode::ON } else { mode::OFF };
        self.send(object, |out| ev::mode(out, object, mode))
    }

    fn tell_power(&mut self) -> Result<(), Fault> {
        let mut at = 0;
        while let Some(control) = self.resources.power_controls.get_mut(at) {
            let object = control.object;
            let Some(output) = self.shared.outputs.get(control.output) else {
                self.resources.power_controls.remove(at);
                self.send(object, |out| ev::failed(out, object))?;
                continue;
            };
            at += 1;
            let lit = !output.dark;
            if std::mem::replace(&mut control.lit, lit) != lit {
                self.tell_power_mode(object, lit)?;
            }
        }
        Ok(())
    }
}

impl Server {
    /// Tells of displays switched since the last call.
    pub fn tell_power(&mut self) {
        if std::mem::take(&mut self.shared.outputs.switched) {
            self.each_client(|cx| cx.tell_power());
        }
    }

    /// Whether the display of monitor `number` is to be dark.
    pub fn dark(&self, number: u32) -> bool {
        let mut all = self.shared.outputs.iter();
        all.any(|o| o.dark && o.info.number == number)
    }

    /// The display of monitor `number` cannot be switched off, after all.
    pub fn stays_lit(&mut self, number: u32) {
        let outputs = &mut self.shared.outputs;
        let found = outputs.iter().find(|o| o.info.number == number);
        if let Some(global) = found.map(|o| o.global) {
            outputs.switch(global, false);
        }
    }

    /// Monitor `number` shows nothing at all: nothing of a lock's is seen
    /// there either.
    pub fn lock_dark(&mut self, monitor: u32) {
        self.shared.lock.dark(monitor);
    }
}
