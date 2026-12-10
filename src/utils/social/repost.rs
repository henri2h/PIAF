//! Reposting a post to my profile (MSC4501): a copy of its content, inline,
//! with a repost relation to the original, and a 🔁 reaction on it.
//! Tokio side; the UI calls through `on_tokio`.

use matrix_sdk::ruma::OwnedEventId;
use matrix_sdk::ruma::exports::serde_json::{Value, json};

use super::ids;
use super::profile::{Privacy, my_profile_room};

/// Whether a post of `room_id` may be reposted: only public ones, since a
/// repost copies the post to my profile's followers.
pub fn can_repost(room_id: &str) -> bool {
    crate::utils::matrix::get_room(room_id)
        .is_some_and(|room| Privacy::of(&room) == Privacy::Public)
}

pub async fn repost(room_id: String, event_id: String) -> Result<(), String> {
    let room = crate::utils::matrix::get_room(&room_id).ok_or("Post not found")?;
    if Privacy::of(&room) != Privacy::Public {
        return Err("Only public posts can be reposted".into());
    }
    let mine = my_profile_room()
        .await
        .ok_or("Create your profile to repost")?;
    let event_id = OwnedEventId::try_from(event_id).map_err(|_| "Post not found")?;
    let event = room
        .load_or_fetch_event(&event_id, None)
        .await
        .map_err(|_| "Couldn't load the post")?;
    let raw = event.raw();
    let sender: String = raw
        .get_field("sender")
        .ok()
        .flatten()
        .ok_or("Couldn't load the post")?;
    let mut content: Value = raw
        .get_field("content")
        .ok()
        .flatten()
        .ok_or("Couldn't load the post")?;
    let object = content.as_object_mut().ok_or("Couldn't load the post")?;
    // Not the original's thread, edit or own repost relation.
    for key in [
        "m.relates_to",
        "m.new_content",
        "m.mentions",
        ids::RELATES_TO,
        ids::stable::RELATES_TO,
    ] {
        object.remove(key);
    }
    let displayname = match matrix_sdk::ruma::OwnedUserId::try_from(sender.as_str()) {
        Ok(user) => room
            .get_member_no_sync(&user)
            .await
            .ok()
            .flatten()
            .and_then(|m| m.display_name().map(str::to_string)),
        Err(_) => None,
    };
    let original = Value::Object(object.clone());
    object.insert(
        ids::RELATES_TO.to_string(),
        json!({
            "rel_type": ids::REPOST,
            "room_id": room_id,
            "event_id": event_id.as_str(),
            "sender": sender,
            "displayname": displayname,
            "content": original,
            "content_inline": true,
        }),
    );
    mine.send_raw("m.room.message", content)
        .await
        .map_err(|e| {
            tracing::warn!("repost failed: {e}");
            "Couldn't repost".to_string()
        })?;
    // The original counts its reposts.
    let reaction = json!({
        "m.relates_to": {
            "rel_type": "m.annotation",
            "event_id": event_id.as_str(),
            "key": ids::REPOST_REACTION,
        }
    });
    if let Err(e) = room.send_raw("m.reaction", reaction).await {
        tracing::warn!("repost reaction failed: {e}");
    }
    Ok(())
}
