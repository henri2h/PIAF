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

    let (Ok(room_id), Ok(event_id)) = (RoomId::parse(room_id_str), EventId::parse(event_id_str))
    else {
        return NotifOutcome::Skip;
    };
    let Some(room) = client.get_room(&room_id) else {
        return NotifOutcome::Unavailable;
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
        return NotifOutcome::Skip;
    };
    // An edit re-sends the whole message: the original was already notified.
    if matches!(msg.content.relates_to, Some(Relation::Replacement(_))) {
        return NotifOutcome::Skip;
    }
    let Some(body) = crate::utils::room_preview::message_body(&msg.content.msgtype) else {
        return NotifOutcome::Skip;
    };
    // Pushes can arrive late: skip what was already read (on any device).
    if already_read(client, &room, &event_id, msg.origin_server_ts).await {
        return NotifOutcome::Skip;
    }

    let is_image = matches!(msg.content.msgtype, MessageType::Image(_));
    NotifOutcome::Show(payload(&room, &msg.sender, body, is_image).await)
}

const ENCRYPTED_BODY: &str = "🔒 Encrypted message";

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
