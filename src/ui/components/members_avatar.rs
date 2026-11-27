use std::time::Duration;

use freya::prelude::*;
use freya_query::prelude::*;

use super::Avatar;
use super::room_avatar::{room_initial, stacked};
use crate::utils::avatars::AvatarSource;
use crate::utils::id_color;
use crate::utils::queries::FetchAvatarMembers;

/// Avatar of a group with neither a picture nor heroes (servers only send
/// heroes for rooms without a name): two members with a picture stacked (one
/// with the room's initial), else the room's initial.
#[derive(PartialEq)]
pub(super) struct MembersAvatar {
    pub room_id: String,
    pub name: String,
    pub size: f32,
    /// Surface behind the row, for the ring between stacked circles.
    pub border_color: (u8, u8, u8),
}

impl Component for MembersAvatar {
    fn render(&self) -> impl IntoElement {
        let members = use_query(
            Query::new(self.room_id.clone(), FetchAvatarMembers)
                .stale_time(Duration::from_secs(600)),
        );
        let members = members.read().state().ok().cloned().unwrap_or_default();
        let size = self.size;
        let source = |avatar: &str| Some(AvatarSource::Mxc(avatar.to_string()));
        let circle = |m: &crate::utils::avatars::MemberWithAvatar| {
            (m.name.clone(), id_color(&m.user_id), source(&m.avatar))
        };
        match &members[..] {
            [m1, m2, ..] => stacked(circle(m1), circle(m2), size, self.border_color),
            [m] => stacked(
                circle(m),
                room_initial(&self.room_id, &self.name),
                size,
                self.border_color,
            ),
            [] => Avatar {
                size,
                source: None,
                name: self.name.clone(),
                color: id_color(&self.room_id),
            }
            .into_element(),
        }
    }
}
