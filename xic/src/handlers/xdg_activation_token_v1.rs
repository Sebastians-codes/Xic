//! `xdg_activation_token_v1`: a token is granted to whoever the user is
//! typing in and names input it was sent; others get one that does nothing.

use wire::proto::xdg_activation_token_v1::{self, Request, error};

use crate::server::{Cx, Data, Fault, Object, REFUSED};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request<'_>) -> Result<(), Fault> {
    let &Data::Token(mut asked) = cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not an activation token"));
    };
    if matches!(request, Request::Destroy) {
        return Ok(());
    }
    if asked.used {
        return Err(Fault::protocol(
            id,
            error::ALREADY_USED,
            "already committed",
        ));
    }
    match request {
        Request::SetSerial { serial, .. } => asked.serial = Some(serial),
        Request::Commit => {
            asked.used = true;
            let may = asked.serial.is_some_and(|s| cx.may_select(s));
            let token = may.then(|| cx.shared.tokens.grant(cx.shared.now));
            let token = token.flatten().unwrap_or_else(|| REFUSED.to_owned());
            cx.send(id, |out| xdg_activation_token_v1::ev::done(out, id, &token))?;
        }
        Request::Destroy | Request::SetAppId { .. } | Request::SetSurface { .. } => {}
    }
    cx.resources.set(id, Data::Token(asked));
    Ok(())
}
