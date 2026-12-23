//! `xdg_wm_dialog_v1`: windows that say they are dialogs of another.

use wire::proto::Iface;
use wire::proto::xdg_wm_dialog_v1::{Request, error};

use crate::server::{Cx, Data, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::GetXdgDialog { id: new, toplevel } => {
            let &Data::Toplevel(xdg) = cx.resources.data(toplevel) else {
                return Err(Fault::invalid_object(id, "not a toplevel"));
            };
            let taken = super::xdg_toplevel::toplevel(cx, xdg).is_some_and(|t| t.dialog.is_some());
            if taken {
                let why = "the toplevel has a dialog object";
                return Err(Fault::protocol(id, error::ALREADY_USED, why));
            }
            cx.create(new, Iface::XdgDialogV1, object.version)?;
            cx.resources.set(new, Data::Dialog(xdg));
            if let Some(t) = super::xdg_toplevel::toplevel(cx, xdg) {
                t.dialog = Some(new);
            }
            Ok(())
        }
    }
}
