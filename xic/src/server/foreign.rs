//! `xdg-foreign`: windows that one client exports under a handle, for
//! another to name as the parent of its own, as a portal's dialog does. The
//! handles are randomness from outside, so only who was given one has it.
//! What was set up lasts as long as both sides keep their objects. Pure.

use super::activation::Entropy;
use super::{ClientId, Fault, Server, WindowRef};
use crate::handlers;

/// The most windows one client may have exported at a time, and the most it
/// may have imported.
pub const MOST_FOREIGN: usize = 64;

#[derive(Debug)]
struct Export {
    number: u64,
    handle: String,
    window: WindowRef,
}

#[derive(Debug)]
struct Import {
    number: u64,
    client: ClientId,
    object: u32,
    /// The [`Export`] it is of.
    of: u64,
}

#[derive(Debug, Default)]
pub struct Foreign {
    exports: Vec<Export>,
    imports: Vec<Import>,
    /// How many of both there have ever been: a number is never used again.
    count: u64,
    /// Importers to be told that what they imported is gone.
    orphans: Vec<(ClientId, u32, u64)>,
}

impl Foreign {
    fn next(&mut self) -> u64 {
        self.count += 1;
        self.count
    }

    /// The number and the handle `window` can be imported by; `None` for a
    /// client that has too many. Without randomness the handle is good for
    /// nothing.
    pub fn export(&mut self, window: WindowRef, entropy: Option<Entropy>) -> Option<(u64, String)> {
        let own = |e: &&Export| e.window.client == window.client;
        if self.exports.iter().filter(own).count() >= MOST_FOREIGN {
            return None;
        }
        let number = self.next();
        let Some(entropy) = entropy else {
            return Some((number, "xic-refused".to_owned()));
        };
        let handle = format!("xic-{:032x}", u128::from_be_bytes(entropy));
        self.exports.push(Export {
            number,
            handle: handle.clone(),
            window,
        });
        Some((number, handle))
    }

    /// The number of a new import by `object`; `None` for a client that has
    /// too many. One of an unknown handle is told that it is gone.
    pub fn import(&mut self, client: ClientId, object: u32, handle: &str) -> Option<u64> {
        let held = self.imports.iter().filter(|i| i.client == client).count();
        if held >= MOST_FOREIGN {
            return None;
        }
        let number = self.next();
        match self.exports.iter().find(|e| e.handle == handle) {
            Some(&Export { number: of, .. }) => self.imports.push(Import {
                number,
                client,
                object,
                of,
            }),
            None => self.orphans.push((client, object, number)),
        }
        Some(number)
    }

    /// The window an import stands for, while both sides keep it up.
    pub fn window(&self, import: u64) -> Option<WindowRef> {
        let import = self.imports.iter().find(|i| i.number == import)?;
        let export = self.exports.iter().find(|e| e.number == import.of)?;
        Some(export.window)
    }

    pub fn unexport(&mut self, number: u64) {
        self.end(|e| e.number == number);
    }

    /// A window is no more, and nor is what it was exported as.
    pub fn window_gone(&mut self, window: WindowRef) {
        self.end(|e| e.window == window);
    }

    pub fn forget_import(&mut self, number: u64) {
        self.imports.retain(|i| i.number != number);
        self.orphans.retain(|o| o.2 != number);
    }

    pub(super) fn gone(&mut self, client: ClientId) {
        self.imports.retain(|i| i.client != client);
        self.orphans.retain(|o| o.0 != client);
        self.end(|e| e.window.client == client);
    }

    /// Ends the exports `which` picks and every import of them.
    fn end(&mut self, which: impl Fn(&Export) -> bool) {
        let Foreign {
            exports,
            imports,
            orphans,
            ..
        } = self;
        for export in exports.extract_if(.., |e| which(e)) {
            let of_it = imports.extract_if(.., |i| i.of == export.number);
            orphans.extend(of_it.map(|i| (i.client, i.object, i.number)));
        }
    }
}

impl Server {
    /// Tells importers whose windows have gone.
    pub fn serve_foreign(&mut self) {
        while let Some((client, object, _)) = self.shared.foreign.orphans.pop() {
            self.on_client(client, |cx| -> Result<(), Fault> {
                handlers::foreign::destroyed(cx, object)
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::XdgId;

    fn window(client: u32, xdg: u32) -> WindowRef {
        WindowRef {
            client: ClientId::made(client),
            xdg: XdgId::made(xdg),
        }
    }

    fn told(foreign: &mut Foreign) -> Vec<u32> {
        foreign.orphans.drain(..).map(|o| o.1).collect()
    }

    #[test]
    fn a_handle_stands_for_its_window_until_either_side_ends_it() {
        let mut f = Foreign::default();
        let (number, handle) = f.export(window(1, 1), Some([0xab; 16])).unwrap();
        assert_eq!(handle, format!("xic-{}", "ab".repeat(16)));
        let first = f.import(ClientId::made(2), 7, &handle).unwrap();
        let second = f.import(ClientId::made(2), 8, &handle).unwrap();
        assert_eq!(f.window(first), Some(window(1, 1)));
        f.forget_import(first);
        assert_eq!((f.window(first), told(&mut f)), (None, vec![]));
        f.unexport(number);
        assert_eq!((f.window(second), told(&mut f)), (None, vec![8]));
    }

    #[test]
    fn a_window_or_client_that_goes_takes_only_its_own_along() {
        let mut f = Foreign::default();
        let import = |f: &mut Foreign, client, object, entropy| {
            let (_, handle) = f.export(client, Some([entropy; 16])).unwrap();
            f.import(ClientId::made(9), object, &handle).unwrap()
        };
        import(&mut f, window(1, 1), 11, 1);
        import(&mut f, window(1, 2), 12, 2);
        let kept = import(&mut f, window(2, 1), 21, 3);
        f.window_gone(window(1, 1));
        assert_eq!(told(&mut f), [11]);
        f.gone(ClientId::made(1));
        assert_eq!(told(&mut f), [12]);
        assert_eq!(f.window(kept), Some(window(2, 1)));
        f.gone(ClientId::made(9));
        f.gone(ClientId::made(2));
        assert!(told(&mut f).is_empty() && f.exports.is_empty() && f.imports.is_empty());
    }

    #[test]
    fn unknown_handles_and_those_without_randomness_name_nothing() {
        let mut f = Foreign::default();
        let (_, refused) = f.export(window(1, 1), None).unwrap();
        for (object, handle) in [(5, "xic-guess"), (6, ""), (7, &refused)] {
            let import = f.import(ClientId::made(2), object, handle).unwrap();
            assert_eq!((f.window(import), told(&mut f)), (None, vec![object]));
        }
    }
}
