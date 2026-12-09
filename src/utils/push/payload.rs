//! The content of a notification for a pushed event, and read-state lookups.

use matrix_sdk::ruma::exports::serde_json;
use matrix_sdk::{
    Client,
    ruma::{
        EventId, RoomId,
        events::{
            AnySyncMessageLikeEvent, AnySyncTimelineEvent, SyncMessageLikeEvent,
            room::message::MessageType,
        },
    },
};

use crate::utils::matrix::room_of;

pub struct NotifPayload {
    pub room_name: String,
    pub is_dm: bool,
    pub sender_id: String,
    pub sender_display_name: String,
    pub body: String,
    pub is_image: bool,
}

/// What a push for an event should show.
pub enum NotifOutcome {
    Show(NotifPayload),
    /// Nothing to show: not a message (reaction, state…), an edit, or redacted.
    Skip,
    /// The event or room couldn't be loaded; the caller falls back to a
    /// generic notification.
    Unavailable,
}

impl NotifPayload {
    /// JSON handed to the Kotlin `PushReceiver`.
    pub fn to_json(&self, room_id: &str) -> serde_json::Value {
        let hex = |id: &str| {
            let (r, g, b) = crate::utils::id_color(id);
            format!("#{r:02x}{g:02x}{b:02x}")
        };
        serde_json::json!({
            "roomName": self.room_name,
            "isDm": self.is_dm,
            "roomColor": hex(room_id),
            "senderId": self.sender_id,
            "senderName": self.sender_display_name,
            "senderColor": hex(&self.sender_id),
            "body": self.body,
            "isImage": self.is_image,
        })
    }
}

/// Builds the notification content for a pushed room + event.
pub async fn fetch_notification_payload(
    client: &Client,
    room_id_str: &str,
    event_id_str: &str,
) -> NotifOutcome {
    use matrix_sdk::ruma::events::room::message::Relation;

    let Ok(room_id) = RoomId::parse(room_id_str) else {
        return NotifOutcome::Skip;
    };
    // An invite reaches a process without sync before the room is known: a
    // one-room sync brings its invite state.
    if client.get_room(&room_id).is_none() {
        crate::utils::history_prefetch::catch_up(client, room_id_str).await;
    }
    let Some(room) = client.get_room(&room_id) else {
        return NotifOutcome::Unavailable;
    };
    // Its events can't be fetched before joining: the invite says enough.
    if room.state() == matrix_sdk::RoomState::Invited {
        return invite(&room).await;
    }
    // Not an event (the background sync's invite placeholder) once joined.
    let Ok(event_id) = EventId::parse(event_id_str) else {
        return NotifOutcome::Skip;
    };
    let Ok(timeline_event) = room.event(&event_id, None).await else {
        return NotifOutcome::Unavailable;
    };
    let Ok(event) = timeline_event.kind.raw().deserialize() else {
        return NotifOutcome::Unavailable;
    };

    // Still encrypted: the keys haven't arrived (an account in the background
    // doesn't sync them). Better a generic line than no notification.
    if let AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomEncrypted(
        SyncMessageLikeEvent::Original(encrypted),
    )) = &event
    {
        if already_read(client, &room, &event_id, encrypted.origin_server_ts).await {
            return NotifOutcome::Skip;
        }
        return NotifOutcome::Show(
            payload(&room, &encrypted.sender, ENCRYPTED_BODY.to_string(), false).await,
        );
    }
    let AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(
        SyncMessageLikeEvent::Original(msg),
    )) = event
    else {
        // Polls, stickers, calls: labelled from their JSON.
        let Some((body, sender)) = other_event_body(timeline_event.kind.raw()) else {
            return NotifOutcome::Skip;
        };
        if already_read(client, &room, &event_id, event.origin_server_ts()).await {
            return NotifOutcome::Skip;
        }
        return NotifOutcome::Show(payload(&room, &sender, body, false).await);
    };
    // An edit re-sends the whole message: the original was already notified.
    if matches!(msg.content.relates_to, Some(Relation::Replacement(_))) {
        return NotifOutcome::Skip;
    }
    // Unknown msgtypes (server notices…) still have a body.
    let body = crate::utils::room_preview::message_body(&msg.content.msgtype)
        .unwrap_or_else(|| msg.content.msgtype.body().to_string());
    // A reply's quoted fallback repeats the replied message.
    let body = crate::utils::room_search::strip_reply_fallback(&body).to_string();
    if body.trim().is_empty() {
        return NotifOutcome::Skip;
    }
    // Pushes can arrive late: skip what was already read (on any device).
    if already_read(client, &room, &event_id, msg.origin_server_ts).await {
        return NotifOutcome::Skip;
    }

    let is_image = matches!(msg.content.msgtype, MessageType::Image(_));
    NotifOutcome::Show(payload(&room, &msg.sender, body, is_image).await)
}

const ENCRYPTED_BODY: &str = "🔒 Encrypted message";

/// The line for a pushed event that isn't an `m.room.message`, and its
/// sender: polls (their question), stickers, incoming calls. `None` for what
/// shouldn't notify (call answers and hang-ups, reactions…).
fn other_event_body(
    raw: &matrix_sdk::ruma::serde::Raw<AnySyncTimelineEvent>,
) -> Option<(String, matrix_sdk::ruma::OwnedUserId)> {
    let val = raw.deserialize_as::<serde_json::Value>().ok()?;
    let sender = val.get("sender")?.as_str()?.try_into().ok()?;
    let kind = val.get("type")?.as_str()?;
    let content = val.get("content");
    let body = match kind {
        "m.poll.start" | "org.matrix.msc3381.poll.start" => {
            match crate::utils::room_preview::poll_question(&val, kind) {
                Some(question) => format!("📊 {question}"),
                None => "📊 Poll".to_string(),
            }
        }
        "m.sticker" => match content.and_then(|c| c.get("body")).and_then(|b| b.as_str()) {
            Some(body) if !body.trim().is_empty() => format!("🎉 Sticker: {}", body.trim()),
            _ => "🎉 Sticker".to_string(),
        },
        "m.call.invite" => "📞 Incoming call".to_string(),
        // MatrixRTC (Element Call) ringing / call started.
        "m.rtc.notification"
        | "org.matrix.msc4075.rtc.notification"
        | "m.call.notify"
        | "org.matrix.msc4075.call.notify" => "📞 Call started".to_string(),
        _ => return None,
    };
    Some((body, sender))
}

async fn payload(
    room: &matrix_sdk::Room,
    sender: &matrix_sdk::ruma::UserId,
    body: String,
    is_image: bool,
) -> NotifPayload {
    let room_name = room
        .display_name()
        .await
        .map(|n| n.to_string())
        .unwrap_or_else(|_| "PIAF".to_string());
    let sender_display_name = crate::utils::matrix::member_name(room, sender).await;
    NotifPayload {
        room_name,
        is_dm: room.is_direct().await.unwrap_or(false),
        sender_id: sender.to_string(),
        sender_display_name,
        body,
        is_image,
    }
}

/// "X invited you to Y" (or, for a DM, "wants to chat"), from the invite's state.
async fn invite(room: &matrix_sdk::Room) -> NotifOutcome {
    let Ok(details) = room.invite_details().await else {
        return NotifOutcome::Unavailable;
    };
    let inviter = details.inviter_id;
    let inviter_name = details
        .inviter
        .and_then(|member| member.display_name().map(str::to_string))
        .unwrap_or_else(|| inviter.localpart().to_string());
    let is_dm = room.is_direct().await.unwrap_or(false);
    let room_name = room
        .display_name()
        .await
        .map(|n| n.to_string())
        .unwrap_or_else(|_| inviter_name.clone());
    let body = if is_dm {
        "Wants to chat with you".to_string()
    } else {
        format!("Invited you to {room_name}")
    };
    NotifOutcome::Show(NotifPayload {
        room_name,
        is_dm,
        sender_id: inviter.to_string(),
        sender_display_name: inviter_name,
        body,
        is_image: false,
    })
}

/// Whether the user's read receipt (public or private) covers `event_id`: on
/// it, or set after it was sent.
async fn already_read(
    client: &Client,
    room: &matrix_sdk::Room,
    event_id: &EventId,
    sent: matrix_sdk::ruma::MilliSecondsSinceUnixEpoch,
) -> bool {
    use matrix_sdk::ruma::events::receipt::{ReceiptThread, ReceiptType};

    let Some(user_id) = client.user_id() else {
        return false;
    };
    for receipt_type in [ReceiptType::Read, ReceiptType::ReadPrivate] {
        let receipt = room
            .load_user_receipt(receipt_type, &ReceiptThread::Unthreaded, user_id)
            .await
            .ok()
            .flatten();
        if let Some((receipt_event_id, receipt)) = receipt
            && (receipt_event_id == event_id || receipt.ts.is_some_and(|ts| ts >= sent))
        {
            return true;
        }
    }
    false
}

/// Fetch the image bytes for an image message event (for notification thumbnail).
pub async fn fetch_event_image(
    client: &Client,
    room_id_str: &str,
    event_id_str: &str,
) -> Option<Vec<u8>> {
    use matrix_sdk::media::{MediaFormat, MediaRequestParameters};

    let room_id = RoomId::parse(room_id_str).ok()?;
    let event_id = EventId::parse(event_id_str).ok()?;
    let room = client.get_room(&room_id)?;
    let timeline_event = room.event(&event_id, None).await.ok()?;

    let source = match timeline_event.kind.raw().deserialize().ok()? {
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(
            SyncMessageLikeEvent::Original(msg),
        )) => match msg.content.msgtype {
            MessageType::Image(img) => img.source,
            _ => return None,
        },
        _ => return None,
    };

    let request = MediaRequestParameters {
        source,
        format: MediaFormat::File,
    };
    client
        .media()
        .get_media_content(&request, true)
        .await
        .ok()
        .map(|b| b.to_vec())
}

/// Returns the subset of `entries` where the user's read receipt post-dates
/// the notification timestamp, i.e. the room was read (on any device) after
/// the notification was shown.
///
/// Each entry is `(room_id, notification_ts_ms)` where `notification_ts_ms`
/// is the millisecond wall-clock time when the notification was displayed.
pub async fn get_read_rooms(client: &Client, entries: Vec<(String, u64)>) -> Vec<String> {
    use matrix_sdk::ruma::events::receipt::{ReceiptThread, ReceiptType};

    let user_id = match client.user_id() {
        Some(id) => id.to_owned(),
        None => return vec![],
    };

    let mut read = Vec::new();
    for (room_id_str, notif_ts_ms) in entries {
        let Some(room) = room_of(client, &room_id_str) else {
            continue;
        };

        let receipt = room
            .load_user_receipt(ReceiptType::Read, &ReceiptThread::Unthreaded, &user_id)
            .await
            .ok()
            .flatten();

        if let Some((_receipt_event_id, receipt)) = receipt {
            if let Some(ts) = receipt.ts {
                let receipt_ms = u64::from(ts.get());
                if receipt_ms >= notif_ts_ms {
                    read.push(room_id_str);
                }
            }
        }
    }
    read
}
