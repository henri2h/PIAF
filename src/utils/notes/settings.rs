//! A note's people and what each may do, and facts about its room. Tokio
//! side (call through `on_tokio`).
//!
//! Roles are power levels: an editor may send the note's update and
//! snapshot events, a viewer sits one level below that (so the default
//! stays "can edit": people invited later edit unless made viewers), an
//! owner is at the admin level and manages the others.

use anyhow::{Context, Result};
use matrix_sdk::deserialized_responses::SyncOrStrippedState;
use matrix_sdk::ruma::events::room::create::RoomCreateEventContent;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::events::room::power_levels::{RoomPowerLevels, UserPowerLevel};
use matrix_sdk::ruma::events::{MessageLikeEventType, StateEventType, SyncStateEvent};
use matrix_sdk::ruma::{Int, MilliSecondsSinceUnixEpoch, OwnedUserId, UserId};
use matrix_sdk::{Room, RoomMemberships};

use super::ids;
use crate::utils::matrix::{CLIENT, get_room};

/// The admin level: owners.
const OWNER_LEVEL: i64 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Owner,
    Editor,
    Viewer,
}

impl Role {
    pub fn label(self) -> &'static str {
        match self {
            Role::Owner => "Owner",
            Role::Editor => "Can edit",
            Role::Viewer => "Can view",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Role::Owner => "Edits, and manages who has access",
            Role::Editor => "Reads and edits the note",
            Role::Viewer => "Reads it, can't change it",
        }
    }

    fn of(levels: &RoomPowerLevels, user: &UserId) -> Self {
        if levels.for_user(user) >= UserPowerLevel::Int(Int::from(OWNER_LEVEL as i32)) {
            Role::Owner
        } else if levels.user_can_send_message(user, MessageLikeEventType::from(ids::UPDATE)) {
            Role::Editor
        } else {
            Role::Viewer
        }
    }
}

/// Someone in a note, or invited to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub user_id: String,
    pub name: String,
    pub role: Role,
    /// Invited, not joined yet.
    pub invited: bool,
    pub is_me: bool,
    /// The roles I may give them (none: they can't be changed by me).
    pub roles: Vec<Role>,
    /// I may take them out of the note (or take back the invite).
    pub removable: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteInfo {
    /// Me first, then owners, editors, viewers, each by name.
    pub people: Vec<Person>,
    pub can_invite: bool,
    /// When the note was made (ms) and by whom.
    pub created: Option<(u64, String)>,
    pub encrypted: bool,
    pub version: Option<String>,
}

impl NoteInfo {
    pub fn my_role(&self) -> Option<Role> {
        self.people.iter().find(|p| p.is_me).map(|p| p.role)
    }
}

fn note(room_id: &str) -> Result<Room> {
    get_room(room_id).context("note not found")
}

fn me() -> Result<OwnedUserId> {
    CLIENT
        .get()
        .and_then(|c| c.user_id())
        .map(ToOwned::to_owned)
        .context("not signed in")
}

pub async fn load(room_id: &str) -> Result<NoteInfo> {
    let room = note(room_id)?;
    let me = me()?;
    let levels = room.power_levels().await?;
    let can_manage = levels.user_can_send_state(&me, StateEventType::RoomPowerLevels);
    let i_own = Role::of(&levels, &me) == Role::Owner;

    let members = room
        .members(RoomMemberships::JOIN | RoomMemberships::INVITE)
        .await?;
    let mut people: Vec<Person> = members
        .iter()
        .map(|m| {
            let user = m.user_id();
            let is_me = user == me;
            let changeable =
                can_manage && !is_me && levels.user_can_change_user_power_level(&me, user);
            let roles = if changeable {
                let mut roles = vec![Role::Editor, Role::Viewer];
                if i_own {
                    roles.insert(0, Role::Owner);
                }
                roles
            } else {
                Vec::new()
            };
            Person {
                user_id: user.to_string(),
                name: m
                    .display_name()
                    .map(ToString::to_string)
                    .unwrap_or_else(|| user.localpart().to_string()),
                role: Role::of(&levels, user),
                invited: *m.membership() == MembershipState::Invite,
                is_me,
                roles,
                removable: !is_me && levels.user_can_kick_user(&me, user),
            }
        })
        .collect();
    let rank = |role: Role| match role {
        Role::Owner => 0,
        Role::Editor => 1,
        Role::Viewer => 2,
    };
    people.sort_by(|a, b| {
        (!a.is_me, rank(a.role), a.name.to_lowercase()).cmp(&(
            !b.is_me,
            rank(b.role),
            b.name.to_lowercase(),
        ))
    });

    let created = match room
        .get_state_event_static::<RoomCreateEventContent>()
        .await
        .ok()
        .flatten()
        .and_then(|raw| raw.deserialize().ok())
    {
        Some(SyncOrStrippedState::Sync(SyncStateEvent::Original(event))) => Some((
            u64::from(event.origin_server_ts.0),
            crate::utils::matrix::member_name(&room, &event.sender).await,
        )),
        _ => None,
    };

    Ok(NoteInfo {
        people,
        can_invite: levels.user_can_invite(&me),
        created,
        encrypted: room.latest_encryption_state().await?.is_encrypted(),
        version: room.version().map(|v| v.as_str().to_string()),
    })
}

/// Gives `user` `role`: a power level change (one state event).
pub async fn set_role(room_id: &str, user: &str, role: Role) -> Result<()> {
    let room = note(room_id)?;
    let user = UserId::parse(user)?;
    let levels = room.power_levels().await?;
    let edit = i64::from(levels.for_message(MessageLikeEventType::from(ids::UPDATE)));
    let default = i64::from(levels.users_default);
    let level = match role {
        Role::Owner => OWNER_LEVEL,
        Role::Editor => edit.max(default),
        Role::Viewer => edit - 1,
    };
    room.update_power_levels(vec![(&user, Int::new(level).context("level")?)])
        .await?;
    Ok(())
}

/// Takes `user` out of the note, or takes back their invite.
pub async fn remove(room_id: &str, user: &str) -> Result<()> {
    let room = note(room_id)?;
    room.kick_user(&UserId::parse(user)?, None).await?;
    Ok(())
}

/// Whether I may change the note's text (a viewer can't).
pub async fn can_edit(room: &Room) -> bool {
    let Ok(me) = me() else { return false };
    room.power_levels().await.is_ok_and(|levels| {
        levels.user_can_send_message(&me, MessageLikeEventType::from(ids::UPDATE))
    })
}

/// [`can_edit`] for the UI.
pub async fn can_edit_note(room_id: &str) -> bool {
    match get_room(room_id) {
        Some(room) => can_edit(&room).await,
        None => true,
    }
}

/// A timestamp for [`crate::utils::format_full_timestamp`].
pub fn created_at(ms: u64) -> MilliSecondsSinceUnixEpoch {
    MilliSecondsSinceUnixEpoch(matrix_sdk::ruma::UInt::new(ms).unwrap_or_default())
}
