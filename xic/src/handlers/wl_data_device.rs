//! `wl_data_device`: setting the selection. A drag is refused at once.

use wire::proto::wl_data_device::{Request, error};
use wire::proto::wl_data_source;

use crate::server::{Clipboard, Cx, Data, Fault, Object, Selection};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::SetSelection { source, serial } => {
            let source = source.map(|s| match cx.resources.data(s) {
                Data::Source(_) => Ok(Selection {
                    client: cx.client,
                    source: s,
                }),
                _ => Err(Fault::protocol(id, error::ROLE, "not a data source")),
            });
            let source = source.transpose()?;
            // Only whoever the user is typing in may take the clipboard; a
            // refused source is told it holds nothing.
            if !cx.may_select(serial) {
                return match source {
                    Some(refused) => {
                        let source = refused.source;
                        cx.send(source, |out| wl_data_source::ev::cancelled(out, source))
                    }
                    None => Ok(()),
                };
            }
            let replaced = std::mem::replace(&mut cx.shared.selection, source);
            let replaced = replaced.filter(|&old| Some(old) != source);
            cx.shared.clipboard.push(Clipboard::Changed { replaced });
            Ok(())
        }
        Request::StartDrag { source, .. } => match source {
            Some(source) if matches!(cx.resources.data(source), Data::Source(_)) => {
                cx.send(source, |out| wl_data_source::ev::cancelled(out, source))
            }
            _ => Ok(()),
        },
        Request::Release => Ok(()),
    }
}
