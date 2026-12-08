//! Note rooms: create, delete, share, pin, answer an invite. Tokio side
//! (call through `on_tokio`).

use anyhow::{Context, Result};
use matrix_sdk::Room;
use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk::ruma::api::client::room::create_room;
use matrix_sdk::ruma::exports::serde_json::{Value, json};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedRoomId, UserId};

use super::{engine, ids};
use crate::utils::matrix::CLIENT;

fn raw<T>(value: Value) -> Raw<T> {
    Raw::from_json_string(value.to_string()).expect("valid JSON")
}

fn client() -> Result<matrix_sdk::Client> {
    CLIENT.get().cloned().context("not signed in")
}

fn room(room_id: &str) -> Result<Room> {
    crate::utils::matrix::get_room(room_id).context("note not found")
}

/// The room for a new note: private, encrypted, history shared with
/// collaborators added later (they get a snapshot when they join, since
/// older keys aren't theirs).
fn note_request() -> create_room::v3::Request {
    let mut request = create_room::v3::Request::new();
    request.preset = Some(create_room::v3::RoomPreset::PrivateChat);
    request.creation_content = Some(raw(json!({ "type": ids::NOTE })));
    let state = |event_type: &str, content: Value| {
        raw(json!({ "type": event_type, "state_key": "", "content": content }))
    };
    request.initial_state = vec![
        state(
            "m.room.encryption",
            json!({ "algorithm": "m.megolm.v1.aes-sha2" }),
        ),
        state(
            "m.room.history_visibility",
            json!({ "history_visibility": "shared" }),
        ),
    ];
    request
}

/// Every edit is an event: a note never notifies or counts as unread.
async fn mute(room: &Room) {
    let settings = room.client().notification_settings().await;
    if let Err(e) = settings
        .set_room_notification_mode(room.room_id(), RoomNotificationMode::Mute)
        .await
    {
        tracing::warn!("notes: can't mute {}: {e}", room.room_id());
    }
}

/// Creates an empty note; returns its room id.
pub async fn create() -> Result<String> {
    let client = client()?;
    let room = client.create_room(note_request()).await?;
    mute(&room).await;
    // Its type arrives with the room's state: wait for it (the page opens a
    // note only once it is known as one).
    for _ in 0..100 {
        if super::is_note(&room) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    engine::refresh();
    Ok(room.room_id().to_string())
}

/// Leaves and forgets the note (others it was shared with keep it).
pub async fn delete(room_id: String) -> Result<()> {
    let client = client()?;
    let room = room(&room_id)?;
    room.leave().await?;
    if let Err(e) = room.forget().await {
        tracing::warn!("notes: can't forget {room_id}: {e}");
    }
    let id: OwnedRoomId = room_id.as_str().try_into()?;
    engine::forget_cache(&client, &id).await;
    engine::refresh();
    Ok(())
}

pub async fn share(room_id: String, users: Vec<String>) -> Result<()> {
    let room = room(&room_id)?;
    for user in users {
        let user = UserId::parse(&user)?;
        crate::utils::members::invite(&room, &user).await?;
    }
    engine::refresh();
    Ok(())
}

pub async fn set_pinned(room_id: String, pinned: bool) -> Result<()> {
    room(&room_id)?.set_is_favourite(pinned, None).await?;
    engine::refresh();
    Ok(())
}

/// Accepts (joins, muted) or declines a shared note.
pub async fn answer_invite(room_id: String, accept: bool) -> Result<()> {
    let room = room(&room_id)?;
    if accept {
        room.join().await?;
        mute(&room).await;
    } else {
        room.leave().await?;
    }
    engine::refresh();
    Ok(())
}
