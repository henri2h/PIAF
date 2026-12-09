//! Finding and joining rooms and spaces one isn't in (tokio side, call
//! through `on_tokio`): an address or link typed or pasted, a server's
//! public directory (mine or another, over federation), a space's rooms;
//! and creating a space.

use std::sync::Mutex;

use matrix_sdk::ruma::exports::serde_json;

use matrix_sdk::RoomState;
use matrix_sdk::ruma::matrix_uri::MatrixId;
use matrix_sdk::ruma::room::JoinRuleKind;
use matrix_sdk::ruma::{
    MatrixToUri, MatrixUri, OwnedMxcUri, OwnedRoomId, OwnedRoomOrAliasId, OwnedServerName,
};

use crate::utils::matrix::CLIENT;

/// A room or space that can be joined.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub room_id: String,
    pub name: String,
    pub topic: Option<String>,
    pub avatar: Option<OwnedMxcUri>,
    pub alias: Option<String>,
    pub members: u64,
    pub is_space: bool,
    /// Joining asks first.
    pub knock: bool,
    pub via: Vec<OwnedServerName>,
}

impl Listed {
    /// "12 members · #room:server".
    pub fn subtitle(&self) -> String {
        let members = match self.members {
            1 => "1 member".to_string(),
            n => format!("{n} members"),
        };
        match &self.alias {
            Some(alias) => format!("{members} · {alias}"),
            None => members,
        }
    }
}

/// What a typed address or link points at: `#alias:server`, `!id:server`,
/// a matrix.to link or a `matrix:` URI (an event link: its room).
pub fn parse_address(input: &str) -> Option<(OwnedRoomOrAliasId, Vec<OwnedServerName>)> {
    let input = input.trim();
    let from_id = |id: &MatrixId, via: &[OwnedServerName]| -> Option<_> {
        let target = match id {
            MatrixId::Room(id) => OwnedRoomOrAliasId::from(id.clone()),
            MatrixId::RoomAlias(alias) => OwnedRoomOrAliasId::from(alias.clone()),
            MatrixId::Event(room, _) => room.clone(),
            _ => return None,
        };
        Some((target, via.to_vec()))
    };
    if input.starts_with("https://matrix.to/") || input.starts_with("http://matrix.to/") {
        let uri = MatrixToUri::parse(input).ok()?;
        return from_id(uri.id(), uri.via());
    }
    if input.starts_with("matrix:") {
        let uri = MatrixUri::parse(input).ok()?;
        return from_id(uri.id(), uri.via());
    }
    if (input.starts_with('#') || input.starts_with('!')) && input.contains(':') {
        let target = OwnedRoomOrAliasId::try_from(input).ok()?;
        // A room ID alone needs a server to ask: its own.
        let via = target
            .server_name()
            .map(|s| vec![s.to_owned()])
            .unwrap_or_default();
        return Some((target, via));
    }
    None
}

/// The server's public rooms and spaces matching `term` (all of them with an
/// empty one), without social profiles and groups (the Feed lists those).
/// My homeserver's name ("example.org").
pub fn my_server() -> Option<String> {
    CLIENT
        .get()
        .and_then(|c| c.user_id())
        .map(|u| u.server_name().to_string())
}

/// A server name as typed ("https://Example.org/" → "example.org"); `None`
/// when it isn't one.
pub fn parse_server(input: &str) -> Option<String> {
    let s = input.trim();
    let s = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(s);
    let s = s.trim_end_matches('/').to_lowercase();
    // A name with a dot (or a port / IP): not a bare word typed by mistake.
    let plausible = s.contains('.') || s.contains(':');
    (plausible && matrix_sdk::ruma::ServerName::parse(&s).is_ok()).then_some(s)
}

/// Servers whose directory was browsed (not mine), newest first, mirrored
/// to the account's `directory_servers.json`; `None` until read.
static SERVERS: Mutex<Option<Vec<String>>> = Mutex::new(None);
const MAX_SERVERS: usize = 6;

fn servers_file() -> Option<std::path::PathBuf> {
    crate::utils::matrix::account_dir().map(|d| d.join("directory_servers.json"))
}

fn with_servers<T>(f: impl FnOnce(&mut Vec<String>) -> T) -> T {
    let mut servers = SERVERS.lock().unwrap();
    let list = servers.get_or_insert_with(|| {
        servers_file()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    });
    f(list)
}

/// Other servers browsed before, newest first.
pub fn recent_servers() -> Vec<String> {
    with_servers(|list| list.clone())
}

/// Puts `server` first among the recent ones (run on tokio: saves).
fn remember_server(server: &str) {
    with_servers(|list| {
        list.retain(|s| s != server);
        list.insert(0, server.to_string());
        list.truncate(MAX_SERVERS);
        if let (Some(path), Ok(json)) = (servers_file(), serde_json::to_string(list)) {
            tokio::spawn(async move {
                let _ = tokio::fs::write(path, json).await;
            });
        }
    });
}

/// Forgets a recent server.
pub fn forget_server(server: &str) {
    with_servers(|list| {
        list.retain(|s| s != server);
        if let (Some(path), Ok(json)) = (servers_file(), serde_json::to_string(list)) {
            let _ = std::fs::write(path, json);
        }
    });
}

/// The public rooms of `server`'s directory (mine when `None`) matching
/// `term`. Another server's is read through mine, over federation; its
/// rooms are then joined through it.
pub async fn search(term: &str, server: Option<String>) -> Result<Vec<Listed>, String> {
    use matrix_sdk::ruma::api::client::directory::get_public_rooms_filtered;
    use matrix_sdk::ruma::directory::Filter;
    let client = CLIENT.get().ok_or("Not signed in")?;
    let mut filter = Filter::new();
    filter.generic_search_term = Some(term.trim().to_string()).filter(|t| !t.is_empty());
    let mut request = get_public_rooms_filtered::v3::Request::new();
    request.filter = filter;
    request.limit = Some(50u32.into());
    let other: Option<OwnedServerName> = match &server {
        Some(name) => Some(
            OwnedServerName::try_from(name.as_str())
                .map_err(|_| format!("“{name}” isn't a server name"))?,
        ),
        None => None,
    };
    request.server = other.clone();
    let response = client.public_rooms_filtered(request).await.map_err(|e| {
        tracing::debug!("directory search: {e}");
        match &server {
            Some(name) => format!("Couldn't read {name}'s directory"),
            None => "Couldn't search the directory".to_string(),
        }
    })?;
    if let Some(name) = &server {
        remember_server(name);
    }
    let mine = client.user_id().map(|u| u.server_name().to_owned());
    let server = other.or(mine);
    Ok(response
        .chunk
        .into_iter()
        .filter(|room| {
            let kind = room.room_type.as_ref().map(|t| t.to_string());
            kind.is_none_or(|k| {
                crate::utils::social::SocialKind::from_room_type(&k).is_none()
                    && k != crate::utils::notes::ids::NOTE
            })
        })
        .map(|room| Listed {
            name: room
                .name
                .clone()
                .or_else(|| room.canonical_alias.as_ref().map(|a| a.to_string()))
                .unwrap_or_else(|| room.room_id.to_string()),
            room_id: room.room_id.to_string(),
            topic: room.topic,
            avatar: room.avatar_url,
            alias: room.canonical_alias.map(|a| a.to_string()),
            members: room.num_joined_members.into(),
            is_space: room
                .room_type
                .is_some_and(|t| t == matrix_sdk::ruma::room::RoomType::Space),
            knock: matches!(
                room.join_rule,
                JoinRuleKind::Knock | JoinRuleKind::KnockRestricted
            ),
            via: server.iter().cloned().collect(),
        })
        .collect())
}

/// What a room address points at, before joining: shown as the result.
pub async fn preview(
    target: OwnedRoomOrAliasId,
    via: Vec<OwnedServerName>,
) -> Result<Listed, String> {
    use matrix_sdk::ruma::room::JoinRuleSummary;
    let client = CLIENT.get().ok_or("Not signed in")?;
    let preview = client
        .get_room_preview(&target, via.clone())
        .await
        .map_err(|_| "No room found at this address".to_string())?;
    Ok(Listed {
        room_id: preview.room_id.to_string(),
        name: preview
            .name
            .clone()
            .or_else(|| preview.canonical_alias.as_ref().map(|a| a.to_string()))
            .unwrap_or_else(|| target.to_string()),
        topic: preview.topic,
        avatar: preview.avatar_url,
        alias: preview.canonical_alias.map(|a| a.to_string()),
        members: preview.num_joined_members,
        is_space: preview
            .room_type
            .is_some_and(|t| t == matrix_sdk::ruma::room::RoomType::Space),
        knock: matches!(
            preview.join_rule,
            Some(JoinRuleSummary::Knock | JoinRuleSummary::KnockRestricted(_))
        ),
        via,
    })
}

/// Whether a room is one I already joined.
pub fn is_joined(room_id: &str) -> bool {
    crate::utils::matrix::get_room(room_id).is_some_and(|r| r.state() == RoomState::Joined)
}

#[derive(Debug, PartialEq)]
pub enum Joined {
    Room(String),
    /// Asked to join (knocked): members let you in.
    Requested,
}

/// Joins `room` (or asks to, when it takes requests).
pub async fn join(room: Listed) -> Result<Joined, String> {
    let client = CLIENT.get().ok_or("Not signed in")?;
    let target = OwnedRoomOrAliasId::from(
        OwnedRoomId::try_from(room.room_id.as_str()).map_err(|_| "Not a room".to_string())?,
    );
    if room.knock {
        client
            .knock(target, None, room.via)
            .await
            .map_err(|_| "Couldn't send the request".to_string())?;
        return Ok(Joined::Requested);
    }
    let joined = client
        .join_room_by_id_or_alias(&target, &room.via)
        .await
        .map_err(|e| {
            tracing::info!("join failed: {e}");
            "Couldn't join: it may be invite only".to_string()
        })?;
    Ok(Joined::Room(joined.room_id().to_string()))
}

/// The rooms and sub-spaces of `space_id` I haven't joined (the server's
/// space hierarchy: one level, a few pages).
pub async fn space_children(space_id: &str) -> Result<Vec<Listed>, String> {
    use matrix_sdk::ruma::api::client::space::get_hierarchy;
    use matrix_sdk::ruma::room::JoinRuleSummary;
    let client = CLIENT.get().ok_or("Not signed in")?;
    let space = OwnedRoomId::try_from(space_id).map_err(|_| "Not a space".to_string())?;
    let mut found = Vec::new();
    let mut via_of = std::collections::HashMap::<OwnedRoomId, Vec<OwnedServerName>>::new();
    let mut from = None;
    for _ in 0..5 {
        let mut request = get_hierarchy::v1::Request::new(space.clone());
        request.from = from.take();
        request.max_depth = Some(1u32.into());
        request.limit = Some(50u32.into());
        let response = client.send(request).await.map_err(|e| {
            tracing::warn!("space hierarchy: {e}");
            "Couldn't load the space's rooms".to_string()
        })?;
        for chunk in response.rooms {
            for child in &chunk.children_state {
                if let Ok(child) = child.deserialize() {
                    via_of.insert(child.state_key, child.content.via);
                }
            }
            found.push(chunk.summary);
        }
        match response.next_batch {
            Some(next) => from = Some(next),
            None => break,
        }
    }
    tracing::debug!(rooms = found.len(), "space hierarchy");
    Ok(found
        .into_iter()
        .filter(|room| room.room_id != space && !is_joined(room.room_id.as_str()))
        .map(|room| {
            let via = via_of.remove(&room.room_id).unwrap_or_else(|| {
                space
                    .server_name()
                    .map(|s| vec![s.to_owned()])
                    .unwrap_or_default()
            });
            Listed {
                name: room
                    .name
                    .clone()
                    .or_else(|| room.canonical_alias.as_ref().map(|a| a.to_string()))
                    .unwrap_or_else(|| room.room_id.to_string()),
                room_id: room.room_id.to_string(),
                topic: room.topic,
                avatar: room.avatar_url,
                alias: room.canonical_alias.map(|a| a.to_string()),
                members: room.num_joined_members.into(),
                is_space: room
                    .room_type
                    .is_some_and(|t| t == matrix_sdk::ruma::room::RoomType::Space),
                knock: matches!(
                    room.join_rule,
                    JoinRuleSummary::Knock | JoinRuleSummary::KnockRestricted(_)
                ),
                via,
            }
        })
        .collect())
}

/// Creates a space: public (anyone can join, listed in the directory) or
/// private (invite only). Only admins add rooms to it.
pub async fn create_space(name: String, topic: String, public: bool) -> Result<String, String> {
    use matrix_sdk::ruma::api::client::room::{Visibility, create_room};
    use matrix_sdk::ruma::room::RoomType;
    use matrix_sdk::ruma::serde::Raw;
    let client = CLIENT.get().ok_or("Not signed in")?;
    let mut creation = create_room::v3::CreationContent::new();
    creation.room_type = Some(RoomType::Space);
    let mut request = create_room::v3::Request::new();
    request.name = Some(name.trim().to_string());
    request.topic = Some(topic.trim().to_string()).filter(|t| !t.is_empty());
    request.creation_content = Raw::new(&creation).ok();
    if public {
        request.preset = Some(create_room::v3::RoomPreset::PublicChat);
        request.visibility = Visibility::Public;
    } else {
        request.preset = Some(create_room::v3::RoomPreset::PrivateChat);
    }
    // Members don't post in a space: its "messages" are its rooms.
    request.power_level_content_override =
        Raw::from_json_string(r#"{"events_default":100}"#.to_string()).ok();
    let room = client
        .create_room(request)
        .await
        .map_err(|e| format!("Couldn't create the space: {e}"))?;
    Ok(room.room_id().to_string())
}

/// After joining from a link or the directory: what opens.
pub fn joined_space(room_id: &str) -> bool {
    crate::utils::matrix::get_room(room_id).is_some_and(|r| r.is_space())
}
