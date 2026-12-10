//! Under a thread root's bubble: "3 replies · Ann: latest message". A tap
//! opens the thread.

use std::collections::HashMap;
use std::sync::Arc;

use freya::prelude::*;
use matrix_sdk_ui::timeline::{
    EmbeddedEvent, MsgLikeKind, ThreadSummary, TimelineDetails, TimelineItemContent,
};

use super::PressGuard;
use crate::ui::components::HoverableExt;
use crate::utils::const_values::AppColors;
use crate::utils::matrix::my_user_id;
use crate::utils::room_preview::reply_preview;

const ICON: f32 = 14.;
const PREVIEW_MAX_W: f32 = 220.;

/// Latest replies the timeline task fetched for summaries without one
/// (`TimelineState::thread_latest`), provided by the room page.
#[derive(Clone, Copy)]
pub(in crate::ui::pages::room) struct ThreadLatestCtx(
    pub State<HashMap<String, Arc<EmbeddedEvent>>>,
);

/// "1 reply", "3 replies".
pub(super) fn replies_label(n: u32) -> String {
    if n == 1 {
        "1 reply".to_string()
    } else {
        format!("{n} replies")
    }
}

/// "Ann: the message", on one line.
pub(super) fn latest_label(sender: &str, preview: &str) -> String {
    let preview = preview.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{sender}: {preview}")
}

/// Who wrote `event` ("You" for us) and a one-line preview of it.
fn latest_parts(event: &EmbeddedEvent) -> (String, String) {
    let sender = if my_user_id().as_deref() == Some(event.sender.as_str()) {
        "You".to_string()
    } else {
        match &event.sender_profile {
            TimelineDetails::Ready(p) => p.display_name.clone(),
            _ => None,
        }
        .unwrap_or_else(|| event.sender.localpart().to_string())
    };
    let preview = match &event.content {
        TimelineItemContent::MsgLike(m) => match &m.kind {
            MsgLikeKind::Message(msg) => reply_preview(msg.msgtype()),
            MsgLikeKind::Redacted => "Message deleted".to_string(),
            MsgLikeKind::UnableToDecrypt(_) => "Encrypted message".to_string(),
            MsgLikeKind::Sticker(_) => "Sticker".to_string(),
            MsgLikeKind::Poll(_) => "Poll".to_string(),
            _ => "Message".to_string(),
        },
        _ => "Message".to_string(),
    };
    (sender, preview)
}

/// The summary line of the thread rooted at `root_id`; `None` when it has
/// no replies left (all deleted).
pub(super) fn thread_summary(
    room_id: &str,
    root_id: &str,
    summary: &ThreadSummary,
    guard: PressGuard,
    c: AppColors,
) -> Option<Element> {
    if summary.num_replies == 0 {
        return None;
    }
    let latest = match &summary.latest_event {
        TimelineDetails::Ready(event) => Some(latest_parts(event)),
        // Fetched by the timeline task when the SDK couldn't load it.
        _ => try_consume_context::<ThreadLatestCtx>()
            .and_then(|ctx| ctx.0.read().get(root_id).map(|event| latest_parts(event))),
    };
    let (room_id, root_id) = (room_id.to_string(), root_id.to_string());
    let line = rect()
        .horizontal()
        .cross_align(Alignment::Center)
        .spacing(6.)
        .margin(Gaps::new(2., 0., 2., 0.))
        .padding(Gaps::new(4., 10., 4., 10.))
        .corner_radius(12.)
        .border(Border::new().fill(c.outline_variant).width(1.))
        .child(
            SvgViewer::new(freya_icons::lucide::messages_square())
                .color(c.primary)
                .width(Size::px(ICON))
                .height(Size::px(ICON)),
        )
        .child(
            label()
                .text(replies_label(summary.num_replies))
                .font_size(12.)
                .font_weight(FontWeight::BOLD)
                .color(c.primary),
        )
        .maybe_child(latest.map(|(sender, preview)| {
            label()
                .max_width(Size::px(PREVIEW_MAX_W))
                .text(latest_label(&sender, &preview))
                .max_lines(1)
                .text_overflow(TextOverflow::Ellipsis)
                .font_size(12.)
                .color(c.on_surface_muted)
        }))
        .on_press(move |e: Event<PressEventData>| {
            e.stop_propagation();
            if guard.allows() {
                crate::app::navigation::open_thread(room_id.clone(), root_id.clone());
            }
        })
        .hoverable(Size::auto(), Size::auto(), 12.);
    // Keyed: the reactions row before it comes and goes.
    Some(rect().key("thread-summary").child(line).into_element())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_replies() {
        assert_eq!(replies_label(1), "1 reply");
        assert_eq!(replies_label(0), "0 replies");
        assert_eq!(replies_label(12), "12 replies");
    }

    #[test]
    fn latest_reply_is_one_line() {
        assert_eq!(latest_label("Ann", "hi\nthere  you"), "Ann: hi there you");
        assert_eq!(latest_label("You", "📷 Image"), "You: 📷 Image");
    }
}
