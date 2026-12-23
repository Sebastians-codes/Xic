//! `xdg_dialog_v1`: whether a dialog wants to be done with before its parent
//! is used again. Kept with the window; its client sees to it.

use wire::proto::xdg_dialog_v1::Request;

use crate::server::{Cx, Data, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let &Data::Dialog(xdg) = cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not a dialog"));
    };
    // Its toplevel may be gone, and another in that one's place.
    let toplevel = super::xdg_toplevel::toplevel(cx, xdg);
    if let Some(t) = toplevel.filter(|t| t.dialog == Some(id)) {
        let before = t.modal;
        t.modal = matches!(request, Request::SetModal);
        let changed = t.modal != before;
        if matches!(request, Request::Destroy) {
            t.dialog = None;
        }
        if changed {
            super::xdg_toplevel::told_anew(cx, xdg);
        }
    }
    Ok(())
}
