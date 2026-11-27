//! A post as the feed shows it, from a timeline item: an `m.room.message`
//! or an MSC4501 post event (same content), with the social client's own
//! body when the event carries one, and the original of a repost.

use matrix_sdk::ruma::events::room::message::MessageType;
use matrix_sdk::ruma::exports::serde_json::{self, Value};
use matrix_sdk_ui::timeline::{EventTimelineItem, MsgLikeKind, TimelineItemContent};

use super::{ids, is_post_type};

/// What a post shows.
#[derive(Clone, Debug)]
pub struct PostContent {
    /// Its own content (a quote post's commentary; empty text for a plain
    /// repost of a link).
    pub msgtype: MessageType,
    pub repost: Option<Repost>,
}

/// The post a repost or quote post points at.
#[derive(Clone, Debug)]
pub struct Repost {
    pub room_id: String,
    pub event_id: String,
    pub sender: String,
    pub displayname: Option<String>,
    /// The original's content as copied when reposted; `None` when only a
    /// link was sent.
    pub content: Option<MessageType>,
    /// The outer content *is* the original (`content_inline`): nothing of
    /// the reposter's own to show.
    pub inline: bool,
}

impl PostContent {
    /// The post in `item`, if it is one (a message or an MSC4501 post).
    pub fn from_item(item: &EventTimelineItem) -> Option<Self> {
        let TimelineItemContent::MsgLike(msg_like) = item.content() else {
            return None;
        };
        let raw_content = |json: Option<&matrix_sdk::ruma::serde::Raw<_>>| {
            json.and_then(|raw| raw.get_field::<Value>("content").ok().flatten())
        };
        match &msg_like.kind {
            MsgLikeKind::Message(message) => {
                // The SDK resolved edits; the raw event only adds the social
                // fields, from the latest edit's new content when edited.
                let content = match item.latest_edit_json() {
                    Some(edit) => {
                        raw_content(Some(edit)).and_then(|c| c.get("m.new_content").cloned())
                    }
                    None => raw_content(item.original_json()),
                };
                Some(match content {
                    Some(content) => {
                        from_content(&content).unwrap_or_else(|| plain(message.msgtype().clone()))
                    }
                    None => plain(message.msgtype().clone()),
                })
            }
            MsgLikeKind::Other(other) if is_post_type(&other.event_type().to_string()) => {
                from_content(&raw_content(item.original_json())?)
            }
            _ => None,
        }
    }
}

/// Whether `item` shows as a post: a message, an MSC4501 post, or a poll.
pub fn is_post(item: &EventTimelineItem) -> bool {
    let poll = matches!(
        item.content(),
        TimelineItemContent::MsgLike(m) if matches!(m.kind, MsgLikeKind::Poll(_))
    );
    poll || PostContent::from_item(item).is_some()
}

fn plain(msgtype: MessageType) -> PostContent {
    PostContent {
        msgtype,
        repost: None,
    }
}

/// A post from its event `content` (a message's, or an MSC4501 post's: the
/// same schema). `None` if it isn't a valid message content.
pub fn from_content(content: &Value) -> Option<PostContent> {
    let mut content = content.clone();
    let object = content.as_object_mut()?;
    // A social client shows its own body when the event has one.
    for (social, field) in [
        (ids::BODY, "body"),
        (ids::stable::BODY, "body"),
        (ids::FORMATTED_BODY, "formatted_body"),
        (ids::stable::FORMATTED_BODY, "formatted_body"),
    ] {
        if let Some(value) = object.get(social).cloned() {
            object.insert(field.to_string(), value);
        }
    }
    let repost = object
        .get(ids::RELATES_TO)
        .or_else(|| object.get(ids::stable::RELATES_TO))
        .and_then(repost_of);
    let msgtype = serde_json::from_value::<MessageType>(content).ok()?;
    Some(PostContent { msgtype, repost })
}

/// The repost block of a post, if its relation is a repost.
fn repost_of(relates_to: &Value) -> Option<Repost> {
    let rel_type = relates_to.get("rel_type")?.as_str()?;
    if rel_type != ids::REPOST && rel_type != ids::stable::REPOST {
        return None;
    }
    let text = |key: &str| {
        relates_to
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    Some(Repost {
        room_id: text("room_id")?,
        event_id: text("event_id")?,
        sender: text("sender")?,
        displayname: text("displayname"),
        content: relates_to
            .get("content")
            .and_then(|c| serde_json::from_value::<MessageType>(c.clone()).ok()),
        inline: relates_to
            .get("content_inline")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}
