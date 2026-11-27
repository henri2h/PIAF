//! What the message menu and the selection bar do with messages: copy,
//! share, forward, pin.

use std::collections::HashSet;
use std::sync::Arc;

use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::ruma::events::room::message::{MessageType, RoomMessageEventContent};
use matrix_sdk_ui::timeline::TimelineItem;

use freya::prelude::WritableUtils;

use crate::utils::on_tokio;
use crate::utils::room_preview::{message_body, sender_name};
use crate::utils::timeline_media::{forward_split, media_name};

use super::ui_ctx::RoomUiCtx;

/// A message picked from the timeline.
#[derive(Clone, Debug)]
pub(super) struct Picked {
    pub sender_id: String,
    pub sender: String,
    pub msgtype: MessageType,
}

/// The messages of `ids` found in `messages`, in timeline order.
pub(super) fn picked(messages: &[Arc<TimelineItem>], ids: &[String]) -> Vec<Picked> {
    let ids: HashSet<&str> = ids.iter().map(String::as_str).collect();
    messages
        .iter()
        .filter_map(|item| {
            let event = item.as_event()?;
            if !ids.contains(event.event_id()?.as_str()) {
                return None;
            }
            Some(Picked {
                sender_id: event.sender().to_string(),
                sender: sender_name(event),
                msgtype: event.content().as_message()?.msgtype().clone(),
            })
        })
        .collect()
}

/// A message's text: the body of text messages, a label for the others.
pub(super) fn text_of(msgtype: &MessageType) -> Option<String> {
    match msgtype {
        MessageType::Text(_) | MessageType::Notice(_) => Some(forward_split(msgtype).1.to_string()),
        MessageType::Emote(e) => Some(format!("* {}", e.body)),
        _ => message_body(msgtype),
    }
}

/// `(sender, text)` lines joined by newlines, prefixed by their sender when
/// there are several senders.
pub(super) fn copy_text(lines: &[(String, String)]) -> String {
    let first = lines.first().map(|(sender, _)| sender);
    let several = lines.iter().any(|(sender, _)| Some(sender) != first);
    lines
        .iter()
        .map(|(sender, text)| {
            if several {
                format!("{sender}: {text}")
            } else {
                text.clone()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The text copied or shared for `items`.
pub(super) fn items_text(items: &[Picked]) -> String {
    let lines: Vec<(String, String)> = items
        .iter()
        .filter_map(|p| Some((p.sender.clone(), text_of(&p.msgtype)?)))
        .collect();
    copy_text(&lines)
}

/// `(source, file name, mime)` of a media message.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(super) fn media_of(msgtype: &MessageType) -> Option<(MediaSource, String, String)> {
    let (source, body, filename, mime, fallback, default_mime) = match msgtype {
        MessageType::Image(m) => (
            &m.source,
            &m.body,
            m.filename.as_deref(),
            m.info.as_ref().and_then(|i| i.mimetype.clone()),
            "image",
            "image/*",
        ),
        MessageType::Video(m) => (
            &m.source,
            &m.body,
            m.filename.as_deref(),
            m.info.as_ref().and_then(|i| i.mimetype.clone()),
            "video",
            "video/*",
        ),
        MessageType::Audio(m) => (
            &m.source,
            &m.body,
            m.filename.as_deref(),
            m.info.as_ref().and_then(|i| i.mimetype.clone()),
            "audio",
            "audio/*",
        ),
        MessageType::File(m) => (
            &m.source,
            &m.body,
            m.filename.as_deref(),
            m.info.as_ref().and_then(|i| i.mimetype.clone()),
            "file",
            "application/octet-stream",
        ),
        _ => return None,
    };
    Some((
        source.clone(),
        media_name(body, filename, fallback),
        mime.unwrap_or_else(|| default_mime.to_string()),
    ))
}

/// Offers `items` to other apps: their files when they are all media, else
/// their text. Media are downloaded first, by a task of `scope`.
#[cfg(target_os = "android")]
pub(super) fn share(items: Vec<Picked>, scope: freya::prelude::ScopeId) {
    use freya_query::prelude::QueryCapability;

    use crate::utils::queries::{FetchMediaContent, media_source_key};

    let media: Vec<_> = items.iter().filter_map(|p| media_of(&p.msgtype)).collect();
    if media.is_empty() || media.len() != items.len() {
        let text = items_text(&items);
        tokio::task::spawn_blocking(move || crate::android::share::share_text(&text));
        return;
    }
    freya::prelude::spawn_in_scope(
        async move {
            let mut files = Vec::new();
            for (source, name, mime) in media {
                match FetchMediaContent.run(&media_source_key(&source)).await {
                    Ok(bytes) => files.push((name, mime, bytes)),
                    Err(()) => tracing::warn!("share: a file could not be fetched"),
                }
            }
            tokio::task::spawn_blocking(move || match files.len() {
                0 => {}
                1 => {
                    let (name, mime, bytes) = files.remove(0);
                    crate::android::share::share_file(&name, &mime, &bytes);
                }
                _ => crate::android::share::share_files(files),
            });
        },
        scope,
    );
}

/// Sends `messages` to `room_id`, in order, without their relations (reply,
/// thread, edit). Media re-use their uploaded source. Run on tokio.
async fn send_all(room_id: &str, messages: Vec<MessageType>) -> Result<(), ()> {
    let room = crate::utils::matrix::get_room(room_id).ok_or(())?;
    for msgtype in messages {
        if let Err(e) = room.send(RoomMessageEventContent::new(msgtype)).await {
            tracing::warn!("forward failed: {e}");
            return Err(());
        }
    }
    Ok(())
}

/// Forwards `messages` to `room_id` and reports it in `ui.notice`.
pub(super) fn forward(
    ui: RoomUiCtx,
    room_id: String,
    room_name: String,
    messages: Vec<MessageType>,
) {
    let mut notice = ui.notice;
    freya::prelude::spawn_in_scope(
        async move {
            let sent = on_tokio(async move { send_all(&room_id, messages).await }).await;
            notice.set(Some(match sent {
                Some(Ok(())) => format!("Forwarded to {room_name}"),
                _ => "Could not forward the message".to_string(),
            }));
        },
        ui.scope,
    );
}

/// Whether `event_id` is pinned in `room_id`.
pub(super) fn is_pinned(room_id: &str, event_id: &str) -> bool {
    crate::utils::matrix::get_room(room_id)
        .and_then(|room| room.pinned_event_ids())
        .is_some_and(|ids| ids.iter().any(|id| id.as_str() == event_id))
}

/// Pins or unpins `event_id`.
pub(super) fn set_pinned(ui: RoomUiCtx, room_id: String, event_id: String, pin: bool) {
    let mut notice = ui.notice;
    freya::prelude::spawn_in_scope(
        async move {
            let done = on_tokio(async move {
                let room = crate::utils::matrix::get_room(&room_id)?;
                let event_id = matrix_sdk::ruma::OwnedEventId::try_from(event_id).ok()?;
                let result = if pin {
                    room.pin_event(&event_id).await
                } else {
                    room.unpin_event(&event_id).await
                };
                result
                    .inspect_err(|e| tracing::warn!("pin change failed: {e}"))
                    .ok()
            })
            .await
            .flatten();
            notice.set(Some(match (done, pin) {
                (Some(_), true) => "Message pinned".to_string(),
                (Some(_), false) => "Message unpinned".to_string(),
                (None, _) => "Could not change the pinned messages".to_string(),
            }));
        },
        ui.scope,
    );
}

#[cfg(test)]
mod tests {
    use super::copy_text;

    fn line(sender: &str, text: &str) -> (String, String) {
        (sender.to_string(), text.to_string())
    }

    #[test]
    fn one_sender_is_not_prefixed() {
        let lines = [line("Ann", "hi"), line("Ann", "there")];
        assert_eq!(copy_text(&lines), "hi\nthere");
    }

    #[test]
    fn several_senders_are_prefixed() {
        let lines = [line("Ann", "hi"), line("Bob", "hello")];
        assert_eq!(copy_text(&lines), "Ann: hi\nBob: hello");
    }

    #[test]
    fn nothing_copies_nothing() {
        assert_eq!(copy_text(&[]), "");
    }
}
