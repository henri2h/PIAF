//! Room members as shown in member lists, and inviting.

use matrix_sdk::Room;
use matrix_sdk::RoomMemberships;
use matrix_sdk::ruma::UserId;
use matrix_sdk::ruma::api::client::membership::invite_user::{
    self,
    v3::{InvitationRecipient, InviteUserId},
};
use matrix_sdk::ruma::events::room::power_levels::UserPowerLevel;

use crate::utils::avatars::AvatarSource;

/// Power level from which a member is shown (and acts) as an admin.
pub const ADMIN_LEVEL: i64 = 50;

#[derive(Clone, Debug, PartialEq)]
pub struct MemberItem {
    pub user_id: String,
    pub display_name: String,
    pub power_level: i64,
}

impl MemberItem {
    pub fn is_admin(&self) -> bool {
        self.power_level >= ADMIN_LEVEL
    }

    pub fn avatar(&self, room_id: &str) -> AvatarSource {
        AvatarSource::member(room_id, &self.user_id)
    }

    /// Matches a search query (name or user ID, case-insensitive).
    pub fn matches(&self, query: &str) -> bool {
        let query = query.to_lowercase();
        self.display_name.to_lowercase().contains(&query)
            || self.user_id.to_lowercase().contains(&query)
    }
}

/// Invites `user` to `room`: always use this, never `Room::invite_user_by_id`
/// alone. That first shares the room's key history with them (the client's
/// `with_enable_share_history_on_invite`), which needs this session
/// cross-signed: from an unverified one it fails before the invite is even
/// sent. Then the invite goes without the history: they read from their join
/// on (a note sends them a snapshot when they join). The server's own refusals
/// (`Http` errors) are returned as they are.
pub async fn invite(room: &Room, user: &UserId) -> matrix_sdk::Result<()> {
    match room.invite_user_by_id(user).await {
        Err(e) if !matches!(e, matrix_sdk::Error::Http(_)) => {
            tracing::warn!("invite: room history not shared ({e}), inviting without it");
            let recipient = InvitationRecipient::UserId(InviteUserId::new(user.to_owned()));
            room.client()
                .send(invite_user::v3::Request::new(
                    room.room_id().to_owned(),
                    recipient,
                ))
                .await?;
            Ok(())
        }
        result => result,
    }
}

/// Joined members, admins first, then by name. Loads the member list from the
/// server if needed: run on tokio.
pub async fn joined(room: &Room) -> Vec<MemberItem> {
    let mut members: Vec<MemberItem> = room
        .members(RoomMemberships::JOIN)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|m| MemberItem {
            user_id: m.user_id().to_string(),
            display_name: m
                .display_name()
                .map(|s| s.to_string())
                .unwrap_or_else(|| m.user_id().to_string()),
            power_level: match m.power_level() {
                UserPowerLevel::Int(level) => i64::from(level),
                _ => i64::MAX,
            },
        })
        .collect();
    members.sort_by(|a, b| {
        b.power_level
            .cmp(&a.power_level)
            .then(a.display_name.cmp(&b.display_name))
    });
    members
}
