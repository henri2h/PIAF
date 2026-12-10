use freya::prelude::*;

use super::members_avatar::MembersAvatar;
use super::{Avatar, StackedAvatar};
use crate::utils::avatars::AvatarSource;
use crate::utils::id_color;
use crate::utils::room_list::{HeroAvatar, RoomLook};

/// A room's avatar: a DM shows the other user, a room with a picture shows
/// it, a group without one two members stacked (heroes, else members with a
/// picture). Never one member alone: a group would look like a DM.
/// `border_color`: the surface behind, for the ring between stacked circles.
pub fn room_avatar(
    look: &RoomLook,
    room_id: &str,
    name: &str,
    size: f32,
    border_color: (u8, u8, u8),
) -> Element {
    let own = || {
        Avatar {
            size,
            source: Some(AvatarSource::Room(room_id.to_string())),
            name: name.to_string(),
            color: id_color(room_id),
        }
        .into_element()
    };
    if look.is_dm || look.has_avatar {
        return own();
    }
    let members = || {
        MembersAvatar {
            room_id: room_id.to_string(),
            name: name.to_string(),
            size,
            border_color,
        }
        .into_element()
    };
    let Some(heroes) = &look.heroes else {
        return members();
    };
    let hero = |h: &HeroAvatar| {
        (
            h.name.clone(),
            id_color(&h.user_id),
            Some(AvatarSource::Mxc(h.mxc.clone())),
        )
    };
    match &heroes.with_avatar[..] {
        [h1, h2, ..] => stacked(hero(h1), hero(h2), size, border_color),
        [h] => stacked(hero(h), room_initial(room_id, name), size, border_color),
        // Named rooms get no heroes from the server.
        [] if heroes.total == 0 => members(),
        [] => own(),
    }
}

/// [`room_avatar`] of a room looked up by ID.
pub fn room_avatar_of(room_id: &str, name: &str, size: f32, border_color: (u8, u8, u8)) -> Element {
    match crate::utils::matrix::get_room(room_id) {
        Some(room) => room_avatar(&RoomLook::of(&room), room_id, name, size, border_color),
        None => Avatar {
            size,
            source: Some(AvatarSource::Room(room_id.to_string())),
            name: name.to_string(),
            color: id_color(room_id),
        }
        .into_element(),
    }
}

/// A circle of a [`StackedAvatar`]: name, colour, picture.
pub(super) type Circle = (String, (u8, u8, u8), Option<AvatarSource>);

/// The room's initial, the second circle when only one member has a picture.
pub(super) fn room_initial(room_id: &str, name: &str) -> Circle {
    (name.to_string(), id_color(room_id), None)
}

pub(super) fn stacked(a: Circle, b: Circle, size: f32, border_color: (u8, u8, u8)) -> Element {
    StackedAvatar {
        size,
        name1: a.0,
        color1: a.1,
        source1: a.2,
        name2: b.0,
        color2: b.1,
        source2: b.2,
        border_color,
    }
    .into_element()
}
