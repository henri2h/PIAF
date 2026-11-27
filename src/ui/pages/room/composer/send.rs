//! Sending the composer's content: a message, an edit, a reply.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use freya::prelude::*;
use freya::text_edit::*;
use tokio::sync::mpsc::UnboundedSender;

use super::super::MsgAction;
use super::super::outgoing::{Draft, Mention};
use super::super::ui_ctx::{Editing, ReplyTo};
use super::set_text;
use crate::utils::drafts;
use crate::utils::ime_edit::{Composing, finish_composition};

pub(super) struct Sender {
    pub editable: UseEditable,
    pub preedit: Composing,
    /// `drafts::key` of the room or thread.
    pub draft_key: String,
    pub draft_gen: Arc<AtomicU64>,
    pub action_tx: Arc<UnboundedSender<MsgAction>>,
    pub editing: State<Option<Editing>>,
    pub reply_to: State<Option<ReplyTo>>,
    pub mentions: State<Vec<Mention>>,
    pub timeline_scroll: ScrollController,
}

impl Sender {
    /// The send action: not a hook, a closure over the composer's state.
    pub fn into_handler(self) -> impl FnMut() + Clone + 'static {
        let Sender {
            editable,
            preedit,
            draft_key,
            draft_gen,
            action_tx,
            mut editing,
            mut reply_to,
            mut mentions,
            mut timeline_scroll,
        } = self;
        move || {
            finish_composition(&preedit);
            let text = editable
                .editor()
                .peek()
                .rope()
                .to_string()
                .trim()
                .to_string();
            if text.is_empty() {
                return;
            }
            let draft = Draft {
                text,
                mentions: mentions.peek().clone(),
            };
            let edit = editing.peek().clone();
            let reply = reply_to.peek().clone();
            let action = if let Some(edit) = edit {
                editing.set(None);
                MsgAction::Edit {
                    event_id: edit.event_id,
                    draft,
                }
            } else if let Some(reply) = reply {
                reply_to.set(None);
                MsgAction::Reply {
                    reply_event_id: reply.event_id,
                    draft,
                }
            } else {
                MsgAction::Send { draft }
            };
            // An edit leaves the draft of the normal composer alone.
            if !matches!(action, MsgAction::Edit { .. }) {
                draft_gen.fetch_add(1, Ordering::Relaxed);
                drafts::clear(&draft_key);
                // The local echo lands at the end: show it.
                timeline_scroll.scroll_to(ScrollPosition::End, Direction::Vertical);
            }
            let _ = action_tx.send(action);
            set_text(editable, String::new(), 0);
            mentions.set(vec![]);
        }
    }
}
