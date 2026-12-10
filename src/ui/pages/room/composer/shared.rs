//! Content shared from other apps to this room (`utils::share_intent`): the
//! text joins the composer's, files open the attachment preview one by one.

use freya::prelude::*;
use freya::text_edit::*;

use super::preview::PendingAttachment;
use super::set_text;
use crate::utils::{share_intent, use_watch_tick};

/// Called after `use_draft` (which loads the draft on mount): the shared text
/// goes after it. Threads take nothing: shares go to the room itself.
pub(super) fn use_shared_content(
    room_id: &str,
    in_thread: bool,
    editable: UseEditable,
    mut pending: State<Option<PendingAttachment>>,
) {
    let delivered = use_watch_tick(&share_intent::delivered());
    let tick = *delivered.read();
    // The next file once the preview is closed (sent or cancelled).
    let preview_free = pending.read().is_none();
    let room_id = room_id.to_string();
    use_side_effect_with_deps(&(tick, preview_free), move |&(_, free)| {
        if in_thread {
            return;
        }
        if let Some(text) = share_intent::take_text(&room_id) {
            let current = editable.editor().peek().rope().to_string();
            let text = if current.trim().is_empty() {
                text
            } else {
                format!("{}\n{text}", current.trim_end())
            };
            let end = text.encode_utf16().count();
            set_text(editable, text, end);
        }
        if free && let Some(file) = share_intent::take_file(&room_id) {
            pending.set(Some(PendingAttachment::new(file)));
        }
    });
}
