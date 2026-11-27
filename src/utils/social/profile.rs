//! Profiles (MSC4501): creating and editing mine, their cover, owner and
//! privacy, finding someone's. Following them: `follow`.
//! Tokio side; the UI calls through `on_tokio`.

use matrix_sdk::Room;
use matrix_sdk::ruma::api::MatrixVersion;
use matrix_sdk::ruma::api::client::room::{Visibility, create_room};
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::exports::serde_json::{Value, json};
use matrix_sdk::ruma::profile::{ProfileFieldName, ProfileFieldValue};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedMxcUri, OwnedRoomId, OwnedServerName, OwnedUserId, UserId};

use super::{SocialKind, ids};
use crate::utils::matrix::CLIENT;

/// A profile about to be created.
#[derive(Clone, Debug)]
pub struct NewProfile {
    pub name: String,
    pub bio: String,
    pub avatar: Option<OwnedMxcUri>,
    /// Anyone can follow (join); else followers ask (knock) and are approved.
    pub public: bool,
    /// The cover picture, already uploaded.
    pub banner: Option<OwnedMxcUri>,
}

/// Power levels a new room gets from the server for these events; the
/// override replaces the whole `events` map, so they are restated.
const DEFAULT_EVENT_LEVELS: [(&str, i64); 8] = [
    ("m.room.name", 50),
    ("m.room.avatar", 50),
    ("m.room.topic", 50),
    ("m.room.canonical_alias", 50),
    ("m.room.power_levels", 100),
    ("m.room.history_visibility", 100),
    ("m.room.encryption", 100),
    ("m.room.tombstone", 100),
];

/// The request creating `me`'s profile room: typed, owned (the owner field
/// needs admin power, so moderators can't reassign it), public or approved
/// followers only (then encrypted).
pub fn profile_request(me: &UserId, profile: &NewProfile) -> create_room::v3::Request {
    let mut request = create_room::v3::Request::new();
    request.name = Some(profile.name.trim().to_string()).filter(|n| !n.is_empty());
    request.topic = Some(profile.bio.trim().to_string()).filter(|b| !b.is_empty());
    request.preset = Some(if profile.public {
        create_room::v3::RoomPreset::PublicChat
    } else {
        create_room::v3::RoomPreset::PrivateChat
    });
    request.visibility = if profile.public {
        Visibility::Public
    } else {
        Visibility::Private
    };
    request.creation_content = Some(raw(json!({ "type": ids::PROFILE })));
    let mut levels: serde_json_map::Map = DEFAULT_EVENT_LEVELS
        .iter()
        .map(|(event, level)| (event.to_string(), json!(level)))
        .collect();
    levels.insert(ids::PROFILE_USER_ID.to_string(), json!(100));
    request.power_level_content_override = Some(raw(json!({ "events": levels })));

    let state = |event_type: &str, content: Value| {
        raw(json!({ "type": event_type, "state_key": "", "content": content }))
    };
    let mut initial = vec![
        state(ids::PROFILE_USER_ID, json!({ "user_id": me })),
        state(
            "m.room.history_visibility",
            json!({ "history_visibility": "shared" }),
        ),
    ];
    if !profile.public {
        initial.push(state("m.room.join_rules", json!({ "join_rule": "knock" })));
        initial.push(state(
            "m.room.encryption",
            json!({ "algorithm": "m.megolm.v1.aes-sha2" }),
        ));
    }
    if let Some(avatar) = &profile.avatar {
        initial.push(state("m.room.avatar", json!({ "url": avatar })));
    }
    if let Some(banner) = &profile.banner {
        initial.push(state(ids::BANNER, json!({ "url": banner })));
    }
    request.initial_state = initial;
    request
}

mod serde_json_map {
    pub type Map = matrix_sdk::ruma::exports::serde_json::Map<String, super::Value>;
}

fn raw<T>(value: Value) -> Raw<T> {
    Raw::from_json_string(value.to_string()).expect("valid JSON")
}

/// Creates my profile room, with `cover` (mime, bytes) uploaded as its
/// banner. Returns it and whether it could be linked from my Matrix profile
/// (the server must support custom profile fields).
pub async fn create_profile(
    profile: NewProfile,
    cover: Option<(mime::Mime, Vec<u8>)>,
) -> Result<(OwnedRoomId, bool), String> {
    let client = CLIENT.get().ok_or("Not signed in")?;
    let me = client.user_id().ok_or("Not signed in")?.to_owned();
    let mut profile = profile;
    if let Some((mime, bytes)) = cover {
        let uploaded = client
            .media()
            .upload(&mime, bytes, None)
            .await
            .map_err(|_| "Couldn't upload the cover".to_string())?;
        profile.banner = Some(uploaded.content_uri);
    }
    if profile.avatar.is_none() {
        profile.avatar = client.account().get_avatar_url().await.ok().flatten();
    }
    let room = client
        .create_room(profile_request(&me, &profile))
        .await
        .map_err(|e| {
            tracing::warn!("profile: create failed: {e}");
            "Couldn't create your profile".to_string()
        })?;
    let room_id = room.room_id().to_owned();
    let linked = link_profile(client, &room_id).await;
    Ok((room_id, linked))
}

/// Points my Matrix profile at `room_id` (MSC4501's profile field), when the
/// server supports custom profile fields.
async fn link_profile(client: &matrix_sdk::Client, room_id: &OwnedRoomId) -> bool {
    // Custom profile fields: Matrix 1.16, or MSC4133 before it.
    let supported = client.supported_versions().await.is_ok_and(|v| {
        v.versions.contains(&MatrixVersion::V1_16)
            || v.features
                .iter()
                .any(|f| f.as_str().starts_with("uk.tcpip.msc4133"))
    });
    if !supported {
        return false;
    }
    let via = room_id
        .server_name()
        .map(|s| vec![s.to_string()])
        .unwrap_or_default();
    let Ok(value) =
        ProfileFieldValue::new(ids::PROFILE_ROOM, json!({ "room_id": room_id, "via": via }))
    else {
        return false;
    };
    match client.account().set_profile_field(value).await {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!("profile: linking failed: {e}");
            false
        }
    }
}

/// The cover when editing a profile.
#[derive(Clone, Debug)]
pub enum CoverEdit {
    Keep,
    Remove,
    /// A new picture: its type and bytes, uploaded on save.
    Set(mime::Mime, Vec<u8>),
}

/// What saving an edit changes: only what differs (each is a state event).
#[derive(Debug, Default, PartialEq)]
pub struct EditPlan {
    pub name: Option<String>,
    pub bio: Option<String>,
}

/// The changes from `old` to the form's `name` and `bio` (trimmed); a
/// profile needs a name.
pub fn edit_plan(
    old_name: &str,
    old_bio: &str,
    name: &str,
    bio: &str,
) -> Result<EditPlan, &'static str> {
    let (name, bio) = (name.trim(), bio.trim());
    if name.is_empty() {
        return Err("Give your profile a name");
    }
    Ok(EditPlan {
        name: (name != old_name.trim()).then(|| name.to_string()),
        bio: (bio != old_bio.trim()).then(|| bio.to_string()),
    })
}

/// Saves a profile's name, bio and cover (only what changed).
pub async fn update_profile(
    room_id: &str,
    name: &str,
    bio: &str,
    cover: CoverEdit,
) -> Result<(), String> {
    let room = crate::utils::matrix::get_room(room_id).ok_or("Profile not found")?;
    let plan = edit_plan(
        &room.name().unwrap_or_default(),
        &room.topic().unwrap_or_default(),
        name,
        bio,
    )?;
    if let Some(name) = plan.name {
        room.set_name(name)
            .await
            .map_err(|_| "Couldn't change the name".to_string())?;
    }
    if let Some(bio) = plan.bio {
        room.set_room_topic(&bio)
            .await
            .map_err(|_| "Couldn't change the bio".to_string())?;
    }
    let banner = match cover {
        CoverEdit::Keep => None,
        // An empty banner: no cover.
        CoverEdit::Remove => Some(json!({})),
        CoverEdit::Set(mime, bytes) => {
            let client = CLIENT.get().ok_or("Not signed in")?;
            let uploaded = client
                .media()
                .upload(&mime, bytes, None)
                .await
                .map_err(|_| "Couldn't upload the cover".to_string())?;
            Some(json!({
                "url": uploaded.content_uri,
                "info": { "mimetype": mime.essence_str() },
            }))
        }
    };
    if let Some(content) = banner {
        room.send_state_event_raw(ids::BANNER, "", content.clone())
            .await
            .map_err(|_| "Couldn't change the cover".to_string())?;
        // Shown at once: sync doesn't bring this state back.
        let url = content
            .get("url")
            .and_then(Value::as_str)
            .map(OwnedMxcUri::from);
        BANNERS
            .lock()
            .unwrap()
            .insert(room.room_id().to_owned(), url);
    }
    Ok(())
}

/// A state event's content (empty state key): the local store first, which
/// only holds what sliding sync asks for (not custom types), else the server.
async fn state_content(room: &Room, event_type: &str) -> Option<Value> {
    use matrix_sdk::deserialized_responses::RawAnySyncOrStrippedState;
    let local = room
        .get_state_event(StateEventType::from(event_type), "")
        .await
        .ok()
        .flatten()
        .and_then(|raw| {
            let event: Value = match raw {
                RawAnySyncOrStrippedState::Sync(r) => r.deserialize_as().ok()?,
                RawAnySyncOrStrippedState::Stripped(r) => r.deserialize_as().ok()?,
            };
            event.get("content").cloned()
        });
    if local.is_some() {
        return local;
    }
    use matrix_sdk::ruma::api::client::state::get_state_event_for_key;
    let request = get_state_event_for_key::v3::Request::new(
        room.room_id().to_owned(),
        StateEventType::from(event_type),
        String::new(),
    );
    let response = room.client().send(request).await.ok()?;
    matrix_sdk::ruma::exports::serde_json::from_str(response.event_or_content.get()).ok()
}

/// Covers already looked up (`None`: none), and the ones just saved.
static BANNERS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<OwnedRoomId, Option<OwnedMxcUri>>>,
> = std::sync::LazyLock::new(Default::default);

/// A room's cover picture (MSC4221 banner), if it has one.
pub async fn banner_of(room: &Room) -> Option<OwnedMxcUri> {
    if let Some(known) = BANNERS.lock().unwrap().get(room.room_id()) {
        return known.clone();
    }
    let mut banner = None;
    for event_type in [ids::BANNER, ids::BANNER_STABLE] {
        if let Some(content) = state_content(room, event_type).await {
            // An empty one: the cover was removed.
            banner = content
                .get("url")
                .and_then(Value::as_str)
                .map(OwnedMxcUri::from);
            break;
        }
    }
    BANNERS
        .lock()
        .unwrap()
        .insert(room.room_id().to_owned(), banner.clone());
    banner
}

/// Who can see a profile: shown on it, its preview and in search results.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Privacy {
    /// Anyone can follow; posts are not encrypted.
    Public,
    /// Followers are approved.
    Private,
    /// Followers are approved and posts are end-to-end encrypted.
    PrivateEncrypted,
}

impl Privacy {
    pub fn of(room: &Room) -> Self {
        use matrix_sdk::ruma::events::room::join_rules::JoinRule;
        let open = matches!(room.join_rule(), Some(JoinRule::Public));
        let encrypted = room.encryption_state().is_encrypted();
        match (open, encrypted) {
            (true, _) => Self::Public,
            (false, true) => Self::PrivateEncrypted,
            (false, false) => Self::Private,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Public => "Public",
            Self::Private => "Private",
            Self::PrivateEncrypted => "Private · End-to-end encrypted",
        }
    }
}

/// Owner fields already read: the field isn't in the store, each lookup is a request.
static OWNERS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<OwnedRoomId, OwnedUserId>>,
> = std::sync::LazyLock::new(Default::default);

/// The user a profile room belongs to: its owner field, else its creator.
pub async fn owner_of(room: &Room) -> Option<OwnedUserId> {
    if let Some(owner) = OWNERS.lock().unwrap().get(room.room_id()) {
        return Some(owner.clone());
    }
    let owner = state_content(room, ids::PROFILE_USER_ID)
        .await
        .and_then(|content| UserId::parse(content.get("user_id")?.as_str()?).ok());
    if let Some(owner) = &owner {
        OWNERS
            .lock()
            .unwrap()
            .insert(room.room_id().to_owned(), owner.clone());
    }
    owner.or_else(|| room.creators()?.into_iter().next())
}

/// My own profile room, among the joined ones.
pub async fn my_profile_room() -> Option<Room> {
    let client = CLIENT.get()?;
    let me = client.user_id()?.to_owned();
    let mut profiles: Vec<Room> = client
        .joined_rooms()
        .into_iter()
        .filter(|room| SocialKind::of(room) == Some(SocialKind::Profile))
        .collect();
    // Mine is almost always one I created: those are asked first.
    profiles.sort_by_key(|room| !room.creators().is_some_and(|c| c.contains(&me)));
    for room in profiles {
        if owner_of(&room).await.as_deref() == Some(&*me) {
            return Some(room);
        }
    }
    None
}

/// Where `user`'s profile room is, from their Matrix profile.
pub async fn profile_room_of(user: &UserId) -> Option<(OwnedRoomId, Vec<OwnedServerName>)> {
    let client = CLIENT.get()?;
    for key in [ids::PROFILE_ROOM, ids::stable::PROFILE_ROOM] {
        let Ok(Some(value)) = client
            .account()
            .fetch_profile_field_of(user.to_owned(), ProfileFieldName::from(key))
            .await
        else {
            continue;
        };
        if let Some(found) = parse_profile_room(&value.value()) {
            return Some(found);
        }
    }
    None
}

/// `{ room_id, via }` of a profile field.
pub fn parse_profile_room(value: &Value) -> Option<(OwnedRoomId, Vec<OwnedServerName>)> {
    let room_id = OwnedRoomId::try_from(value.get("room_id")?.as_str()?).ok()?;
    let via = value
        .get("via")
        .and_then(Value::as_array)
        .map(|servers| {
            servers
                .iter()
                .filter_map(|s| OwnedServerName::try_from(s.as_str()?).ok())
                .collect()
        })
        .unwrap_or_default();
    Some((room_id, via))
}
