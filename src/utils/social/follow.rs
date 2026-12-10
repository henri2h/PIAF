//! Following profiles and groups (MSC4501): finding them (directory,
//! preview), following, unfollowing, follow requests on mine.
//! Tokio side; the UI calls through `on_tokio`.

use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk::ruma::{
    OwnedMxcUri, OwnedRoomId, OwnedRoomOrAliasId, OwnedServerName, OwnedUserId, UserId,
};

use super::{SocialKind, ids};
use crate::utils::matrix::CLIENT;

/// Follows a profile or group: joins it, or asks to (`knock`) when its
/// followers are approved. Posts then don't notify (mentions still do).
pub async fn follow(
    room_id: OwnedRoomId,
    via: Vec<OwnedServerName>,
    knock: bool,
) -> Result<(), String> {
    let client = CLIENT.get().ok_or("Not signed in")?;
    let target = OwnedRoomOrAliasId::from(room_id.clone());
    if knock {
        client
            .knock(target, None, via)
            .await
            .map_err(|_| "Couldn't send the request".to_string())?;
        return Ok(());
    }
    let room = client
        .join_room_by_id_or_alias(&target, &via)
        .await
        .map_err(|_| "Couldn't follow".to_string())?;
    let _ = client
        .notification_settings()
        .await
        .set_room_notification_mode(
            room.room_id(),
            RoomNotificationMode::MentionsAndKeywordsOnly,
        )
        .await;
    Ok(())
}

/// People asking to follow `room_id` (knocking): `(user id, name)`.
pub async fn follow_requests(room_id: &str) -> Vec<(OwnedUserId, String)> {
    let Some(room) = crate::utils::matrix::get_room(room_id) else {
        return vec![];
    };
    room.members(matrix_sdk::RoomMemberships::KNOCK)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|m| {
            let name = m
                .display_name()
                .map(str::to_string)
                .unwrap_or_else(|| m.user_id().localpart().to_string());
            (m.user_id().to_owned(), name)
        })
        .collect()
}

/// Accepts (invites) or declines (removes) a follow request.
pub async fn answer_request(room_id: &str, user: &UserId, accept: bool) -> Result<(), String> {
    let room = crate::utils::matrix::get_room(room_id).ok_or("Profile not found")?;
    let result = if accept {
        crate::utils::members::invite(&room, user).await
    } else {
        room.kick_user(user, None).await
    };
    result.map_err(|_| "Couldn't answer the request".to_string())
}

/// A profile or group found in the directory, or previewed before following.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub room_id: String,
    pub name: String,
    pub topic: Option<String>,
    pub avatar: Option<OwnedMxcUri>,
    pub members: u64,
    pub kind: SocialKind,
    /// Following asks first.
    pub knock: bool,
    /// I already asked to follow (knocked).
    pub requested: bool,
}

/// Searches my server's public directory for profiles and groups (all of
/// them with an empty `term`).
pub async fn discover(term: &str) -> Result<Vec<Found>, String> {
    use matrix_sdk::ruma::api::client::directory::get_public_rooms_filtered;
    use matrix_sdk::ruma::directory::{Filter, RoomTypeFilter};
    let client = CLIENT.get().ok_or("Not signed in")?;
    let mut filter = Filter::new();
    filter.generic_search_term = Some(term.trim().to_string()).filter(|t| !t.is_empty());
    filter.room_types = [
        ids::PROFILE,
        ids::GROUP,
        ids::stable::PROFILE,
        ids::stable::GROUP,
    ]
    .into_iter()
    .map(|t| RoomTypeFilter::from(Some(t)))
    .collect();
    let mut request = get_public_rooms_filtered::v3::Request::new();
    request.filter = filter;
    request.limit = Some(50u32.into());
    let response = client
        .public_rooms_filtered(request)
        .await
        .map_err(|_| "Couldn't search the directory".to_string())?;
    Ok(response
        .chunk
        .into_iter()
        .filter_map(|room| {
            let kind = SocialKind::from_room_type(room.room_type.as_ref()?.as_str())?;
            use matrix_sdk::ruma::room::JoinRuleKind;
            Some(Found {
                name: room
                    .name
                    .clone()
                    .unwrap_or_else(|| room.room_id.to_string()),
                room_id: room.room_id.to_string(),
                topic: room.topic,
                avatar: room.avatar_url,
                members: room.num_joined_members.into(),
                kind,
                knock: matches!(
                    room.join_rule,
                    JoinRuleKind::Knock | JoinRuleKind::KnockRestricted
                ),
                requested: false,
            })
        })
        .collect())
}

/// A profile or group I don't follow yet: its name, bio, followers.
pub async fn preview(room_id: &str) -> Option<Found> {
    use matrix_sdk::ruma::room::JoinRuleSummary;
    let client = CLIENT.get()?;
    let target = OwnedRoomOrAliasId::from(OwnedRoomId::try_from(room_id).ok()?);
    let preview = client
        .get_room_preview(&target, via_for(room_id))
        .await
        .ok()?;
    Some(Found {
        room_id: room_id.to_string(),
        name: preview.name.clone().unwrap_or_else(|| room_id.to_string()),
        topic: preview.topic,
        avatar: preview.avatar_url,
        members: preview.num_joined_members,
        kind: SocialKind::from_room_type(preview.room_type.as_ref()?.as_str())?,
        knock: matches!(
            preview.join_rule,
            Some(JoinRuleSummary::Knock | JoinRuleSummary::KnockRestricted(_))
        ),
        requested: preview.state == Some(matrix_sdk::RoomState::Knocked),
    })
}

/// Servers to reach a room through, remembered from where it was found
/// (a profile field) for the page opened next.
static VIA: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, Vec<OwnedServerName>>>,
> = std::sync::LazyLock::new(Default::default);

pub fn remember_via(room_id: &str, via: Vec<OwnedServerName>) {
    if !via.is_empty() {
        VIA.lock().unwrap().insert(room_id.to_string(), via);
    }
}

/// The remembered servers, else the room's own.
pub fn via_for(room_id: &str) -> Vec<OwnedServerName> {
    if let Some(via) = VIA.lock().unwrap().get(room_id) {
        return via.clone();
    }
    OwnedRoomId::try_from(room_id)
        .ok()
        .and_then(|id| id.server_name().map(ToOwned::to_owned))
        .into_iter()
        .collect()
}

/// Stops following (leaves the room).
pub async fn unfollow(room_id: &str) -> Result<(), String> {
    let room = crate::utils::matrix::get_room(room_id).ok_or("Not followed")?;
    room.leave()
        .await
        .map_err(|_| "Couldn't unfollow".to_string())
}
