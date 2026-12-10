//! A note someone shared with me: who, Accept / Decline.

use freya::prelude::*;

use crate::ui::components::{ListItem, accept_decline};
use crate::utils::notes::{actions, engine::NoteInvite};
use crate::utils::{on_tokio, use_app_colors};

#[derive(PartialEq)]
pub(super) struct NoteInviteRow {
    pub invite: NoteInvite,
}

impl Component for NoteInviteRow {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let mut busy = use_state(|| false);
        let answer = |accept: bool| {
            let room_id = self.invite.room_id.clone();
            EventHandler::new(move |_| {
                if *busy.peek() {
                    return;
                }
                busy.set(true);
                let done = on_tokio(actions::answer_invite(room_id.clone(), accept));
                spawn(async move {
                    if let Some(Err(e)) = done.await {
                        tracing::warn!("notes: can't answer the invite: {e}");
                    }
                    busy.set(false);
                });
            })
        };
        let who = if self.invite.inviter.is_empty() {
            "Someone".to_string()
        } else {
            self.invite.inviter.clone()
        };
        ListItem::new(format!("{who} shared a note"))
            .icon(freya_icons::lucide::users(), c.primary)
            .supporting("Join to read and edit it together")
            .trailing(accept_decline(answer(false), answer(true), c))
            .into_element()
    }
}
