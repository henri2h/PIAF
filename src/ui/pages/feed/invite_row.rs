//! An invitation to follow a profile or group: who and where, Accept / Decline.

use freya::prelude::*;

use crate::ui::components::{ListItem, accept_decline, room_avatar_of};
use crate::utils::{on_tokio, use_app_colors};

#[derive(PartialEq)]
pub(super) struct InviteRow {
    pub room_id: String,
}

impl Component for InviteRow {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let mut busy = use_state(|| false);
        let room = crate::utils::matrix::get_room(&self.room_id);
        let name = room
            .as_ref()
            .and_then(|r| r.cached_display_name().map(|n| n.to_string()))
            .unwrap_or_else(|| self.room_id.clone());
        let answer = |accept: bool| {
            let room_id = self.room_id.clone();
            EventHandler::new(move |_| {
                if *busy.peek() {
                    return;
                }
                busy.set(true);
                let room_id = room_id.clone();
                let done = on_tokio(async move {
                    let room = crate::utils::matrix::get_room(&room_id)?;
                    if accept {
                        room.join().await.ok()
                    } else {
                        room.leave().await.ok()
                    }
                });
                spawn(async move {
                    let _ = done.await;
                    busy.set(false);
                });
            })
        };
        ListItem::new(name.clone())
            .leading(room_avatar_of(&self.room_id, &name, 40., c.surface))
            .supporting("Invites you to follow")
            .trailing(accept_decline(answer(false), answer(true), c))
            .into_element()
    }
}
