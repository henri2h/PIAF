//! The composer's text across mounts, and the "typing" notice.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use freya::prelude::*;
use freya::text_edit::*;
use tokio::sync::mpsc::UnboundedSender;

use super::super::MsgAction;
use super::super::ui_ctx::Editing;
use super::set_text;
use crate::utils::drafts;

/// The draft is saved this long after the last edit.
const DRAFT_DELAY: Duration = Duration::from_millis(500);

/// On mount: the message being edited, else the draft (`drafts::key`), the
/// cursor at the end to continue typing. Then saves the draft a moment after
/// each edit.
/// Returns the generation counter: bumped on every edit and on send, a
/// pending save only runs if still current.
pub(super) fn use_draft(
    editable: UseEditable,
    room_id: &str,
    editing: State<Option<Editing>>,
) -> Arc<AtomicU64> {
    {
        let room_id = room_id.to_string();
        use_hook(move || {
            let text = match editing.peek().clone() {
                Some(edit) => Some(edit.body),
                None => drafts::get(&room_id),
            };
            if let Some(text) = text {
                let end = text.encode_utf16().count();
                set_text(editable, text, end);
            }
        });
    }
    let draft_gen = use_hook(|| Arc::new(AtomicU64::new(0))).clone();

    let is_editing = editing.read().is_some();
    let room_id = room_id.to_string();
    let save_gen = draft_gen.clone();
    use_side_effect(move || {
        if is_editing {
            return;
        }
        let text = editable.editor().read().rope().to_string();
        let room_id = room_id.clone();
        let draft_gen = save_gen.clone();
        let generation = draft_gen.fetch_add(1, Ordering::Relaxed) + 1;
        tokio::task::spawn(async move {
            tokio::time::sleep(DRAFT_DELAY).await;
            if draft_gen.load(Ordering::Relaxed) == generation {
                drafts::set(&room_id, &text);
            }
        });
    });
    draft_gen
}

/// "Typing…" for the others while there is text (the SDK throttles the
/// requests); not for a draft restored on mount.
pub(super) fn use_typing_notice(editable: UseEditable, action_tx: Arc<UnboundedSender<MsgAction>>) {
    let typing_sent = use_hook(|| Rc::new(Cell::new(None::<bool>)));
    use_side_effect(move || {
        let typing = editable.editor().read().rope().len_chars() > 0;
        let before = typing_sent.replace(Some(typing));
        if before.is_some() && (typing || before == Some(true)) {
            let _ = action_tx.send(MsgAction::Typing(typing));
        }
    });
}
