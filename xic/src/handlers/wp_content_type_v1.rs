//! `wp_content_type_v1`: the kind is kept with the surface. "Game" makes its
//! window one (`server/game.rs`); PLAN.md says what more it could steer.

use wire::proto::wp_content_type_v1::{Request, type_ as kind};

use crate::server::{Cx, Data, Fault, Object};
use crate::surface::Kind;

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let Data::ContentType(surface) = *cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not a content type object"));
    };
    let destroyed = matches!(request, Request::Destroy);
    let shows = match request {
        Request::Destroy => Kind::Unsaid,
        Request::SetContentType { content_type } => match content_type {
            kind::NONE => Kind::Unsaid,
            kind::PHOTO => Kind::Photo,
            kind::VIDEO => Kind::Video,
            kind::GAME => Kind::Game,
            _ => return Err(Fault::invalid_method(id, "no such content type")),
        },
    };
    if let Some(s) = cx.resources.surfaces.get_mut(surface) {
        s.pending.kind = Some(shows);
        s.typed &= !destroyed;
    }
    Ok(())
}
