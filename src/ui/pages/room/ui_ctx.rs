use std::sync::Arc;

use freya::prelude::*;
use matrix_sdk::ruma::events::room::message::MessageType;
use matrix_sdk_ui::timeline::TimelineItem;

use crate::ui::components::UserPopupInfo;
use crate::utils::bookmarks::BookmarkEntry;

/// The message being replied to.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ReplyTo {
    pub event_id: String,
    pub sender: String,
    /// One-line preview (`room_preview::reply_preview`).
    pub body: String,
}

/// Our message being edited.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Editing {
    pub event_id: String,
    pub body: String,
}

/// Overlay/popup state shared by the room page, its rows and its overlays.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct RoomUiCtx {
    pub editing: State<Option<Editing>>,
    pub reply_to: State<Option<ReplyTo>>,
    /// Key of the media item open in the viewer.
    pub image_viewer: State<Option<String>>,
    pub detail_modal: State<Option<Arc<TimelineItem>>>,
    pub action_popup: State<Option<Arc<TimelineItem>>>,
    /// The full emoji picker, reacting to this event.
    pub react_picker: State<Option<String>>,
    /// Event waiting for the user to confirm its deletion.
    pub confirm_delete: State<Option<String>>,
    pub bookmark_picker: State<Option<BookmarkEntry>>,
    pub user_popup: State<Option<UserPopupInfo>>,
    /// A short confirmation shown by a `Snackbar` ("Forwarded to …").
    pub notice: State<Option<String>>,
    /// Selected event ids while in selection mode.
    pub selection: State<Option<Vec<String>>>,
    /// Messages waiting for the forward picker to get a room.
    pub forward: State<Option<Vec<MessageType>>>,
    pub rights: State<RoomRights>,
    /// Bumped to move keyboard focus into the composer (`i`).
    pub compose_focus: State<u64>,
    /// The timeline's scroll.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub scroll: ScrollController,
    /// A thread's page: no thread summaries, no "Reply in thread".
    pub in_thread: bool,
    /// The page's scope: tasks started from its menus and sheets run here,
    /// as a task of the sheet would end when it closes.
    pub scope: ScopeId,
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn use_provide_room_ui_ctx(scroll: ScrollController) -> RoomUiCtx {
    use_provide_conversation_ctx(scroll, false)
}

/// [`RoomUiCtx`] for a room (`in_thread` false) or a thread's page.
pub(super) fn use_provide_conversation_ctx(scroll: ScrollController, in_thread: bool) -> RoomUiCtx {
    let ctx = RoomUiCtx {
        editing: use_state(|| None),
        reply_to: use_state(|| None),
        image_viewer: use_state(|| None),
        detail_modal: use_state(|| None),
        action_popup: use_state(|| None),
        react_picker: use_state(|| None),
        confirm_delete: use_state(|| None),
        bookmark_picker: use_state(|| None),
        user_popup: use_state(|| None),
        notice: use_state(|| None),
        selection: use_state(|| None),
        forward: use_state(|| None),
        rights: use_state(RoomRights::default),
        compose_focus: use_state(|| 0),
        scroll,
        in_thread,
        scope: use_hook(current_scope_id),
    };
    use_provide_context(|| ctx);
    ctx
}

/// What our power level allows in the room, loaded once per page.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(super) struct RoomRights {
    pub can_pin: bool,
    pub can_redact_others: bool,
}

/// Loads `ui.rights` for `room_id` off the UI thread.
pub(super) fn use_load_rights(ui: RoomUiCtx, room_id: &str) {
    let room_id = room_id.to_string();
    use_hook(move || {
        let mut rights = ui.rights;
        spawn(async move {
            let loaded = crate::utils::on_tokio(async move {
                use matrix_sdk::ruma::events::StateEventType;
                let room = crate::utils::matrix::get_room(&room_id)?;
                let me = room.client().user_id()?.to_owned();
                let levels = room.power_levels_or_default().await;
                Some(RoomRights {
                    can_pin: levels.user_can_send_state(&me, StateEventType::RoomPinnedEvents),
                    can_redact_others: levels.user_can_redact_event_of_other(&me),
                })
            })
            .await
            .flatten();
            if let Some(loaded) = loaded {
                rights.set(loaded);
            }
        });
    });
}

pub(super) fn use_room_ui_ctx() -> RoomUiCtx {
    use_consume::<RoomUiCtx>()
}

impl RoomUiCtx {
    /// Starts a reply to `reply_to` and moves focus into the composer.
    pub fn reply(mut self, reply_to: ReplyTo) {
        self.editing.set(None);
        self.reply_to.set(Some(reply_to));
        *self.compose_focus.write() += 1;
    }

    /// Adds or removes `event_id`; leaves selection mode when none is left.
    pub fn toggle_selected(mut self, event_id: &str) {
        let current = self.selection.peek().clone();
        self.selection.set(toggle(current, event_id));
    }
}

/// `selection` with `event_id` toggled; `None` once empty.
pub(super) fn toggle(selection: Option<Vec<String>>, event_id: &str) -> Option<Vec<String>> {
    let mut ids = selection.unwrap_or_default();
    match ids.iter().position(|id| id == event_id) {
        Some(i) => {
            ids.remove(i);
        }
        None => ids.push(event_id.to_string()),
    }
    (!ids.is_empty()).then_some(ids)
}

#[cfg(test)]
mod tests {
    use super::toggle;

    #[test]
    fn toggling_adds_removes_and_exits() {
        let sel = toggle(None, "$a");
        assert_eq!(sel, Some(vec!["$a".to_string()]));
        let sel = toggle(sel, "$b");
        assert_eq!(sel, Some(vec!["$a".to_string(), "$b".to_string()]));
        let sel = toggle(sel, "$a");
        assert_eq!(sel, Some(vec!["$b".to_string()]));
        assert_eq!(toggle(sel, "$b"), None);
    }
}
