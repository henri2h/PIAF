//! One-line text previews of Matrix events (room list, notifications, reactions feed).

use matrix_sdk::Room;
use matrix_sdk::latest_events::LatestEventValue;
use matrix_sdk::ruma::events::{
    AnySyncMessageLikeEvent, AnySyncTimelineEvent, SyncMessageLikeEvent, room::message::MessageType,
};
use matrix_sdk::ruma::exports::serde_json;
use matrix_sdk::ruma::serde::Raw;

use crate::utils::timeline_media::forward_split;

/// Display name of a timeline event's sender, else their user ID.
pub fn sender_name(event: &matrix_sdk_ui::timeline::EventTimelineItem) -> String {
    match event.sender_profile() {
        matrix_sdk_ui::timeline::TimelineDetails::Ready(profile) => profile
            .display_name
            .clone()
            .unwrap_or_else(|| event.sender().to_string()),
        _ => event.sender().to_string(),
    }
}

/// Text quoted when replying to a message.
pub fn reply_preview(msgtype: &MessageType) -> String {
    message_body(msgtype).unwrap_or_else(|| "[Message]".to_string())
}

/// Preview text for a message, or `None` for types we don't render.
pub fn message_body(msgtype: &MessageType) -> Option<String> {
    Some(match msgtype {
        MessageType::Text(_) | MessageType::Notice(_) => forward_split(msgtype).1.to_string(),
        MessageType::Emote(e) => format!("* {}", e.body),
        MessageType::Image(_) => "📷 Image".to_string(),
        MessageType::File(_) => "📎 File".to_string(),
        MessageType::Audio(a) if a.voice.is_some() => "🎤 Voice message".to_string(),
        MessageType::Audio(_) => "🎵 Audio".to_string(),
        MessageType::Video(_) => "🎬 Video".to_string(),
        MessageType::Location(_) => "📍 Location".to_string(),
        MessageType::VerificationRequest(_) => "🔐 Verification request".to_string(),
        _ => return None,
    })
}

/// `(body, sender_id)` of a timeline event, or `None` if it shouldn't be shown.
pub fn event_preview(raw: &Raw<AnySyncTimelineEvent>) -> Option<(String, String)> {
    use AnySyncMessageLikeEvent::{RoomEncrypted, RoomMessage};
    use SyncMessageLikeEvent::{Original, Redacted};

    const DELETED: &str = "🗑 Message deleted";
    match raw.deserialize() {
        Ok(AnySyncTimelineEvent::MessageLike(ev)) => match ev {
            RoomMessage(Original(msg)) => {
                Some((message_body(&msg.content.msgtype)?, msg.sender.to_string()))
            }
            RoomMessage(Redacted(r)) => Some((DELETED.into(), r.sender.to_string())),
            RoomEncrypted(Original(r)) => {
                Some(("🔐 Encrypted message".into(), r.sender.to_string()))
            }
            RoomEncrypted(Redacted(r)) => Some((DELETED.into(), r.sender.to_string())),
            _ => fallback_preview(raw),
        },
        _ => fallback_preview(raw),
    }
}

/// Labels event types ruma can't (or we don't) deserialize, from raw JSON.
fn fallback_preview(raw: &Raw<AnySyncTimelineEvent>) -> Option<(String, String)> {
    let val = raw.deserialize_as::<serde_json::Value>().ok()?;
    let sender = val.get("sender")?.as_str().filter(|s| !s.is_empty())?;
    let kind = val.get("type")?.as_str()?;
    if let Some(question) = poll_question(&val, kind) {
        return Some((format!("📊 {question}"), sender.to_string()));
    }
    let body = match kind {
        "m.sticker" => "🎉 Sticker",
        "m.call.invite" | "m.call.answer" | "m.call.hangup" => "📞 Call",
        "m.room.member" => "Membership changed",
        "m.poll.start" | "org.matrix.msc3381.poll.start" => "📊 Poll",
        "m.location" | "org.matrix.msc3488.location" => "📍 Location",
        "m.room.tombstone" => "🚪 Room upgraded",
        "m.room.name"
        | "m.room.topic"
        | "m.room.avatar"
        | "m.room.canonical_alias"
        | "m.room.power_levels"
        | "m.room.join_rules"
        | "m.room.guest_access"
        | "m.room.history_visibility"
        | "m.room.server_acl"
        | "m.room.create" => "Room settings updated",
        _ => return None,
    };
    Some((body.to_string(), sender.to_string()))
}

/// A poll start's question (stable or MSC3381), from raw JSON.
pub(crate) fn poll_question(val: &serde_json::Value, kind: &str) -> Option<String> {
    let (block, text) = match kind {
        "org.matrix.msc3381.poll.start" => {
            ("org.matrix.msc3381.poll.start", "org.matrix.msc1767.text")
        }
        "m.poll.start" => ("m.poll", "m.text"),
        _ => return None,
    };
    let question = val.get("content")?.get(block)?.get("question")?;
    let text = match question.get(text)? {
        serde_json::Value::String(s) => s.clone(),
        // `m.text`: a list of representations.
        serde_json::Value::Array(reps) => reps.first()?.get("body")?.as_str()?.to_string(),
        _ => return None,
    };
    Some(text.trim().to_string()).filter(|t| !t.is_empty())
}

#[derive(Debug, Clone, PartialEq)]
pub enum SenderPrefix {
    None,
    Me,
    Other(String),
    /// The sentence's subject: "<name> invited you", "<name> joined".
    Actor(String),
    /// "You joined", "You changed your name".
    You,
}

/// A membership change as a sentence: the body follows its subject
/// ("joined", "invited Bob", "changed their name to Bob"), never "Activity".
fn membership_preview(
    raw: &Raw<AnySyncTimelineEvent>,
    my_user_id: Option<&str>,
) -> Option<(String, SenderPrefix)> {
    let val = raw.deserialize_as::<serde_json::Value>().ok()?;
    if val.get("type")?.as_str()? != "m.room.member" {
        return None;
    }
    let sender = val.get("sender")?.as_str()?;
    let target = val.get("state_key")?.as_str()?;
    let content = val.get("content")?;
    let prev = val.get("unsigned").and_then(|u| u.get("prev_content"));
    let field = |c: Option<&serde_json::Value>, key: &str| {
        c.and_then(|c| c.get(key))
            .and_then(|v| v.as_str())
            .map(str::to_string)
    };
    let membership = field(Some(content), "membership")?;
    let prev_membership = field(prev, "membership");
    let me_acting = my_user_id == Some(sender);
    let target_name = if my_user_id == Some(target) {
        "you".to_string()
    } else {
        field(Some(content), "displayname")
            .or_else(|| field(prev, "displayname"))
            .unwrap_or_else(|| localpart(target).to_string())
    };
    let own = sender == target;
    let their = if me_acting { "your" } else { "their" };
    let body = match (membership.as_str(), prev_membership.as_deref()) {
        ("join", Some("join")) => {
            let name = field(Some(content), "displayname");
            let avatar = field(Some(content), "avatar_url");
            if name != field(prev, "displayname") {
                match name {
                    Some(name) => format!("changed {their} name to {name}"),
                    None => format!("removed {their} display name"),
                }
            } else if avatar != field(prev, "avatar_url") {
                format!("changed {their} profile picture")
            } else {
                format!("updated {their} profile")
            }
        }
        ("join", _) => "joined".to_string(),
        ("invite", _) => format!("invited {target_name}"),
        ("knock", _) => "asked to join".to_string(),
        ("ban", _) => format!("banned {target_name}"),
        ("leave", Some("ban")) => format!("unbanned {target_name}"),
        ("leave", Some("invite")) if own => "declined the invitation".to_string(),
        ("leave", Some("invite")) => format!("withdrew {target_name}'s invitation"),
        ("leave", Some("knock")) if !own => format!("declined {target_name}'s request"),
        ("leave", _) if own => "left".to_string(),
        ("leave", _) => format!("removed {target_name}"),
        _ => return None,
    };
    let prefix = if me_acting {
        SenderPrefix::You
    } else {
        SenderPrefix::Actor(sender.to_string())
    };
    Some((body, prefix))
}

/// The newest verification request seen in each room: `(ts ms, sender)`.
/// The SDK's latest event never picks one, so a DM where someone just asked
/// to verify moved up the list (and counted as unread) with an old preview.
static VERIFICATION_REQUESTS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, (u64, String)>>,
> = std::sync::LazyLock::new(Default::default);

const VERIFICATION_REQUEST: &str = "🔐 Verification request";

/// Records a verification request sent in `room_id` (from the sync).
pub fn note_verification_request(room_id: &str, sender: &str, ts_ms: u64) {
    let mut requests = VERIFICATION_REQUESTS.lock().unwrap();
    if requests.get(room_id).is_some_and(|(ts, _)| *ts >= ts_ms) {
        return;
    }
    requests.insert(room_id.to_string(), (ts_ms, sender.to_string()));
    drop(requests);
    crate::utils::room_list::refresh_room("verification request", room_id);
}

/// The room's newest verification request, if newer than `latest_ts`.
pub fn verification_request_after(room_id: &str, latest_ts: Option<u64>) -> Option<(u64, String)> {
    VERIFICATION_REQUESTS
        .lock()
        .unwrap()
        .get(room_id)
        .filter(|(ts, _)| latest_ts.is_none_or(|latest| *ts > latest))
        .cloned()
}

/// Preview of a room's latest event and who to attribute it to.
pub fn last_message(room: &Room, my_user_id: Option<&str>) -> Option<(String, SenderPrefix)> {
    let latest_ts = room
        .latest_event()
        .timestamp()
        .map(|ts| u64::from(ts.get()));
    if let Some((_, sender)) = verification_request_after(room.room_id().as_str(), latest_ts) {
        let prefix = sender_prefix(room, my_user_id, sender);
        return Some((VERIFICATION_REQUEST.to_string(), prefix));
    }
    let latest = match room.latest_event() {
        LatestEventValue::RemoteInvite { inviter, .. } => {
            return Some(match inviter {
                Some(id) => (
                    "invited you".to_string(),
                    SenderPrefix::Actor(id.to_string()),
                ),
                None => ("You were invited".to_string(), SenderPrefix::None),
            });
        }
        LatestEventValue::Remote(latest) => latest,
        _ => return None,
    };
    if let Some(preview) = membership_preview(latest.raw(), my_user_id) {
        return Some(preview);
    }
    let (body, sender) = event_preview(latest.raw())?;
    Some((body, sender_prefix(room, my_user_id, sender)))
}

fn sender_prefix(room: &Room, my_user_id: Option<&str>, sender: String) -> SenderPrefix {
    if my_user_id == Some(sender.as_str()) {
        SenderPrefix::Me
    } else if room.is_dm() {
        SenderPrefix::None
    } else {
        SenderPrefix::Other(sender)
    }
}

/// Final preview line; `sender_name` is the resolved display name for `Other`.
pub fn preview_text(body: &str, prefix: &SenderPrefix, sender_name: Option<&str>) -> String {
    match prefix {
        SenderPrefix::None => body.to_string(),
        SenderPrefix::Me => format!("You: {body}"),
        SenderPrefix::Other(uid) => {
            format!("{}: {body}", sender_name.unwrap_or_else(|| localpart(uid)))
        }
        SenderPrefix::You => format!("You {body}"),
        SenderPrefix::Actor(uid) => {
            format!("{} {body}", sender_name.unwrap_or_else(|| localpart(uid)))
        }
    }
}

/// `@alice:example.org` -> `alice`.
pub fn localpart(user_id: &str) -> &str {
    let s = user_id.trim_start_matches('@');
    s.split(':').next().unwrap_or(s)
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_verification_request_shows_until_a_newer_message() {
        // Recorded directly: `note_verification_request` also refreshes the
        // room list, which needs the app running.
        VERIFICATION_REQUESTS
            .lock()
            .unwrap()
            .insert("!dm:x".into(), (2_000, "@ann:x".into()));
        assert_eq!(
            verification_request_after("!dm:x", Some(1_000)),
            Some((2_000, "@ann:x".into()))
        );
        assert_eq!(
            verification_request_after("!dm:x", None).map(|r| r.0),
            Some(2_000)
        );
        assert_eq!(verification_request_after("!dm:x", Some(3_000)), None);
        assert_eq!(verification_request_after("!other:x", None), None);
    }

    use super::*;
    use serde_json::json;

    fn raw(v: serde_json::Value) -> Raw<AnySyncTimelineEvent> {
        Raw::from_json_string(v.to_string()).unwrap()
    }

    fn event(ty: &str, content: serde_json::Value) -> Raw<AnySyncTimelineEvent> {
        raw(json!({
            "type": ty,
            "event_id": "$ev",
            "sender": "@bob:example.org",
            "origin_server_ts": 1,
            "content": content,
        }))
    }

    fn msg(content: serde_json::Value) -> Option<(String, String)> {
        event_preview(&event("m.room.message", content))
    }

    #[test]
    fn text_message() {
        let got = msg(json!({ "msgtype": "m.text", "body": "hi" }));
        assert_eq!(got, Some(("hi".into(), "@bob:example.org".into())));
    }

    #[test]
    fn emote_and_media_labels() {
        let emote = msg(json!({ "msgtype": "m.emote", "body": "waves" }));
        assert_eq!(emote.unwrap().0, "* waves");
        let image = msg(json!({ "msgtype": "m.image", "body": "a.png", "url": "mxc://x/y" }));
        assert_eq!(image.unwrap().0, "📷 Image");
    }

    #[test]
    fn unknown_msgtype_hidden() {
        assert_eq!(
            msg(json!({ "msgtype": "org.example.custom", "body": "x" })),
            None
        );
    }

    #[test]
    fn encrypted_message() {
        let got = event_preview(&event(
            "m.room.encrypted",
            json!({
                "algorithm": "m.megolm.v1.aes-sha2",
                "ciphertext": "c",
                "device_id": "D",
                "sender_key": "k",
                "session_id": "s",
            }),
        ));
        assert_eq!(got.unwrap().0, "🔐 Encrypted message");
    }

    #[test]
    fn fallback_types() {
        let sticker = event_preview(&event("m.sticker", json!({})));
        assert_eq!(sticker.unwrap().0, "🎉 Sticker");
        let rename = event_preview(&raw(json!({
            "type": "m.room.name",
            "state_key": "",
            "event_id": "$ev",
            "sender": "@bob:example.org",
            "origin_server_ts": 1,
            "content": { "name": "New" },
        })));
        assert_eq!(rename.unwrap().0, "Room settings updated");
    }

    #[test]
    fn reactions_and_unknown_hidden() {
        let reaction = event(
            "m.reaction",
            json!({ "m.relates_to": { "rel_type": "m.annotation", "event_id": "$x", "key": "👍" } }),
        );
        assert_eq!(event_preview(&reaction), None);
        assert_eq!(event_preview(&event("org.example.thing", json!({}))), None);
    }

    #[test]
    fn preview_text_prefixes() {
        assert_eq!(preview_text("hi", &SenderPrefix::None, None), "hi");
        assert_eq!(preview_text("hi", &SenderPrefix::Me, None), "You: hi");
        let other = SenderPrefix::Other("@bob:example.org".into());
        assert_eq!(preview_text("hi", &other, None), "bob: hi");
        assert_eq!(preview_text("hi", &other, Some("Bob")), "Bob: hi");
        let inviter = SenderPrefix::Actor("@bob:example.org".into());
        assert_eq!(
            preview_text("invited you", &inviter, None),
            "bob invited you"
        );
        assert_eq!(
            preview_text("invited you", &inviter, Some("Bob")),
            "Bob invited you"
        );
    }

    #[test]
    fn localpart_strips_sigil_and_server() {
        assert_eq!(localpart("@alice:example.org"), "alice");
        assert_eq!(localpart("alice"), "alice");
    }
}
