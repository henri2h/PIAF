//! A room's settings, for its admins (tokio side, call through `on_tokio`):
//! name, topic, picture, who may join, who reads the history, encryption, the
//! address, and which role each action needs. Every setter needs the matching
//! power level; [`load`] says which ones the user has.

use matrix_sdk::Room;
use matrix_sdk::room::power_levels::RoomPowerLevelChanges;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility;
use matrix_sdk::ruma::events::room::join_rules::JoinRule;
use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk::ruma::{OwnedRoomAliasId, RoomAliasId, UserId};

use crate::utils::matrix::{CLIENT, get_room, my_user_id};

/// Who may join, as the settings offer it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Only people invited.
    Invite,
    /// Anyone may ask; members accept.
    Knock,
    /// Members of a space (set elsewhere: shown, not offered).
    Space,
    /// Anyone with the link or address.
    Public,
}

impl Access {
    pub const OFFERED: [Access; 3] = [Access::Invite, Access::Knock, Access::Public];

    fn of(rule: Option<&JoinRule>) -> Self {
        match rule {
            Some(JoinRule::Public) => Access::Public,
            Some(JoinRule::Knock) => Access::Knock,
            Some(JoinRule::Restricted(_) | JoinRule::KnockRestricted(_)) => Access::Space,
            _ => Access::Invite,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Access::Invite => "Invited people only",
            Access::Knock => "Ask to join",
            Access::Space => "Space members",
            Access::Public => "Anyone",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Access::Invite => "Only people you invite can join.",
            Access::Knock => "Anyone can ask; members with the right to invite let them in.",
            Access::Space => "Members of the room's spaces can join.",
            Access::Public => "Anyone with the link or the address can join.",
        }
    }
}

/// Who can read the messages, as the settings offer it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum History {
    Anyone,
    Members,
    SinceInvited,
    SinceJoined,
}

impl History {
    pub const ALL: [History; 4] = [
        History::Members,
        History::SinceInvited,
        History::SinceJoined,
        History::Anyone,
    ];

    fn of(visibility: HistoryVisibility) -> Self {
        match visibility {
            HistoryVisibility::WorldReadable => History::Anyone,
            HistoryVisibility::Invited => History::SinceInvited,
            HistoryVisibility::Joined => History::SinceJoined,
            _ => History::Members,
        }
    }

    fn visibility(self) -> HistoryVisibility {
        match self {
            History::Anyone => HistoryVisibility::WorldReadable,
            History::Members => HistoryVisibility::Shared,
            History::SinceInvited => HistoryVisibility::Invited,
            History::SinceJoined => HistoryVisibility::Joined,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            History::Anyone => "Anyone",
            History::Members => "Members, all of it",
            History::SinceInvited => "Members, since they were invited",
            History::SinceJoined => "Members, since they joined",
        }
    }
}

/// The level a role stands for.
pub const MEMBER: i64 = 0;
pub const MODERATOR: i64 = 50;
pub const ADMIN: i64 = 100;

/// "Everyone", "Moderators", "Admins" (else the number).
pub fn role_label(level: i64) -> String {
    match level {
        l if l <= MEMBER => "Everyone".to_string(),
        MODERATOR => "Moderators".to_string(),
        ADMIN => "Admins".to_string(),
        l => format!("Level {l}"),
    }
}

/// An action whose required role can be changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    SendMessages,
    Invite,
    ChangeSettings,
    Remove,
    Ban,
    DeleteOthers,
    ChangePermissions,
}

impl Permission {
    pub const ALL: [Permission; 7] = [
        Permission::SendMessages,
        Permission::Invite,
        Permission::Remove,
        Permission::Ban,
        Permission::DeleteOthers,
        Permission::ChangeSettings,
        Permission::ChangePermissions,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Permission::SendMessages => "Send messages",
            Permission::Invite => "Invite people",
            Permission::ChangeSettings => "Change the name, picture and topic",
            Permission::Remove => "Remove people",
            Permission::Ban => "Ban people",
            Permission::DeleteOthers => "Delete others' messages",
            Permission::ChangePermissions => "Change permissions",
        }
    }

    fn level(self, levels: &RoomPowerLevels) -> i64 {
        let state = |t: StateEventType| {
            levels
                .events
                .get(&t.to_string().into())
                .copied()
                .unwrap_or(levels.state_default)
        };
        i64::from(match self {
            Permission::SendMessages => levels.events_default,
            Permission::Invite => levels.invite,
            Permission::ChangeSettings => state(StateEventType::RoomName),
            Permission::Remove => levels.kick,
            Permission::Ban => levels.ban,
            Permission::DeleteOthers => levels.redact,
            Permission::ChangePermissions => state(StateEventType::RoomPowerLevels),
        })
    }

    fn change(self, level: i64) -> RoomPowerLevelChanges {
        let mut changes = RoomPowerLevelChanges::default();
        match self {
            Permission::SendMessages => changes.events_default = Some(level),
            Permission::Invite => changes.invite = Some(level),
            Permission::ChangeSettings => {
                changes.room_name = Some(level);
                changes.room_avatar = Some(level);
                changes.room_topic = Some(level);
            }
            Permission::Remove => changes.kick = Some(level),
            Permission::Ban => changes.ban = Some(level),
            Permission::DeleteOthers => changes.redact = Some(level),
            // No field for it: see `set_permission`.
            Permission::ChangePermissions => {}
        }
        changes
    }
}

/// What the settings show, and what the user may change.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Admin {
    pub name: String,
    pub topic: String,
    pub avatar_url: Option<String>,
    pub access: Option<Access>,
    pub history: Option<History>,
    pub encrypted: bool,
    pub alias: Option<String>,
    /// Asks the server: `None` until [`in_directory`] answered.
    pub in_directory: Option<bool>,
    /// `(permission, level)`, in [`Permission::ALL`] order.
    pub permissions: Vec<(Permission, i64)>,
    pub can_name: bool,
    pub can_topic: bool,
    pub can_avatar: bool,
    pub can_access: bool,
    pub can_history: bool,
    pub can_encrypt: bool,
    pub can_alias: bool,
    pub can_permissions: bool,
}

impl Admin {
    pub fn can_edit(&self) -> bool {
        self.can_name || self.can_topic || self.can_avatar
    }

    pub fn can_any_setting(&self) -> bool {
        self.can_access
            || self.can_history
            || self.can_encrypt
            || self.can_alias
            || self.can_permissions
    }
}

fn room(room_id: &str) -> anyhow::Result<Room> {
    get_room(room_id).ok_or_else(|| anyhow::anyhow!("Room not found"))
}

pub async fn load(room_id: String) -> anyhow::Result<Admin> {
    let room = room(&room_id)?;
    let me = my_user_id().ok_or_else(|| anyhow::anyhow!("Not signed in"))?;
    let me = UserId::parse(me)?;
    let levels = room.power_levels().await?;
    let can = |t: StateEventType| levels.user_can_send_state(&me, t);
    let can_permissions = can(StateEventType::RoomPowerLevels);
    Ok(Admin {
        name: room.name().unwrap_or_default(),
        topic: room.topic().unwrap_or_default(),
        avatar_url: room.avatar_url().map(|u| u.to_string()),
        access: Some(Access::of(room.join_rule().as_ref())),
        history: Some(History::of(room.history_visibility_or_default())),
        encrypted: room.latest_encryption_state().await?.is_encrypted(),
        alias: room.canonical_alias().map(|a| a.to_string()),
        in_directory: None,
        permissions: Permission::ALL
            .iter()
            .map(|p| (*p, p.level(&levels)))
            .collect(),
        can_name: can(StateEventType::RoomName),
        can_topic: can(StateEventType::RoomTopic),
        can_avatar: can(StateEventType::RoomAvatar),
        can_access: can(StateEventType::RoomJoinRules),
        can_history: can(StateEventType::RoomHistoryVisibility),
        can_encrypt: can(StateEventType::RoomEncryption),
        can_alias: can(StateEventType::RoomCanonicalAlias),
        can_permissions,
    })
}

/// Whether the room is listed in the server's public room directory.
pub async fn in_directory(room_id: String) -> anyhow::Result<bool> {
    use matrix_sdk::ruma::api::client::room::Visibility;
    let visibility = room(&room_id)?
        .privacy_settings()
        .get_room_visibility()
        .await?;
    Ok(visibility == Visibility::Public)
}

/// Saves what changed of name, topic and picture (`Some(None)`: removed).
pub async fn save_profile(
    room_id: String,
    name: Option<String>,
    topic: Option<String>,
    avatar: Option<Option<(mime::Mime, Vec<u8>)>>,
) -> anyhow::Result<()> {
    let room = room(&room_id)?;
    if let Some(name) = name {
        room.set_name(name.trim().to_string()).await?;
    }
    if let Some(topic) = topic {
        room.set_room_topic(topic.trim()).await?;
    }
    match avatar {
        Some(Some((mime, bytes))) => {
            room.upload_avatar(&mime, bytes, None).await?;
        }
        Some(None) => {
            room.remove_avatar().await?;
        }
        None => {}
    }
    Ok(())
}

pub async fn set_access(room_id: String, access: Access) -> anyhow::Result<()> {
    let rule = match access {
        Access::Invite => JoinRule::Invite,
        Access::Knock => JoinRule::Knock,
        Access::Public => JoinRule::Public,
        Access::Space => anyhow::bail!("Set from a space"),
    };
    room(&room_id)?
        .privacy_settings()
        .update_join_rule(rule)
        .await?;
    Ok(())
}

pub async fn set_history(room_id: String, history: History) -> anyhow::Result<()> {
    room(&room_id)?
        .privacy_settings()
        .update_room_history_visibility(history.visibility())
        .await?;
    Ok(())
}

/// Encryption can't be turned off again.
pub async fn enable_encryption(room_id: String) -> anyhow::Result<()> {
    room(&room_id)?.enable_encryption().await?;
    Ok(())
}

/// `#localpart:server` from what was typed ("team", "#team", "#team:server").
pub fn full_alias(typed: &str) -> Option<OwnedRoomAliasId> {
    let typed = typed.trim().trim_start_matches('#');
    if typed.is_empty() {
        return None;
    }
    let full = if typed.contains(':') {
        format!("#{typed}")
    } else {
        let server = CLIENT.get()?.user_id()?.server_name().to_string();
        format!("#{typed}:{server}")
    };
    RoomAliasId::parse(full).ok()
}

/// Creates the address (when free) and makes it the room's main one.
pub async fn set_alias(room_id: String, typed: String) -> anyhow::Result<()> {
    let alias = full_alias(&typed).ok_or_else(|| anyhow::anyhow!("Not a valid address"))?;
    let room = room(&room_id)?;
    let client = CLIENT
        .get()
        .ok_or_else(|| anyhow::anyhow!("Not signed in"))?;
    match client.resolve_room_alias(&alias).await {
        Ok(found) if found.room_id != room.room_id() => {
            anyhow::bail!("{alias} is already taken")
        }
        Ok(_) => {}
        Err(_) => client.create_room_alias(&alias, room.room_id()).await?,
    }
    let mut alt = room.alt_aliases();
    alt.retain(|a| *a != alias);
    if let Some(old) = room.canonical_alias().filter(|old| *old != alias) {
        alt.push(old);
    }
    room.privacy_settings()
        .update_canonical_alias(Some(alias), alt)
        .await?;
    Ok(())
}

/// Lists the room in (or removes it from) the server's public room directory.
pub async fn set_in_directory(room_id: String, listed: bool) -> anyhow::Result<()> {
    use matrix_sdk::ruma::api::client::room::Visibility;
    let visibility = if listed {
        Visibility::Public
    } else {
        Visibility::Private
    };
    room(&room_id)?
        .privacy_settings()
        .update_room_visibility(visibility)
        .await?;
    Ok(())
}

pub async fn set_permission(
    room_id: String,
    permission: Permission,
    level: i64,
) -> anyhow::Result<()> {
    let room = room(&room_id)?;
    if permission != Permission::ChangePermissions {
        room.apply_power_level_changes(permission.change(level))
            .await?;
        return Ok(());
    }
    use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevelsEventContent;
    let mut levels = room.power_levels().await?;
    levels.events.insert(
        StateEventType::RoomPowerLevels.to_string().into(),
        matrix_sdk::ruma::Int::new(level).unwrap_or_default(),
    );
    room.send_state_event(RoomPowerLevelsEventContent::try_from(levels)?)
        .await?;
    Ok(())
}
