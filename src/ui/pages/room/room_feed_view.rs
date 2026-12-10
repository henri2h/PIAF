//! A room's live timeline and composer outside the room page: a social
//! profile or group shows its posts as cards, written with the same
//! composer as a chat (text, images, voice, polls).

use std::rc::Rc;
use std::sync::Arc;

use freya::prelude::*;
use matrix_sdk_ui::timeline::TimelineItem;

use super::timeline_task::TimelineMode;
use super::ui_ctx::{RoomUiCtx, use_load_rights, use_provide_conversation_ctx};
use super::use_room_timeline::{RoomTimeline, use_room_timeline};

#[derive(Clone)]
pub(crate) struct RoomFeedView {
    timeline: RoomTimeline,
    ui: RoomUiCtx,
}

/// Starts `room_id`'s live timeline (synced while mounted) and provides the
/// context its composer needs.
pub(crate) fn use_room_feed_view(room_id: &str) -> RoomFeedView {
    use_hook(|| crate::utils::sync::subscribe_room(room_id).map(Rc::new));
    let timeline = use_room_timeline(room_id, TimelineMode::Live);
    let scroll = use_scroll_controller(ScrollConfig::default);
    let ui = use_provide_conversation_ctx(scroll, false);
    use_load_rights(ui, room_id);
    RoomFeedView { timeline, ui }
}

impl RoomFeedView {
    /// The loaded items, oldest first.
    pub fn items(&self) -> State<Vec<Arc<TimelineItem>>> {
        self.timeline.state.messages
    }

    pub fn loading(&self) -> bool {
        *self.timeline.state.loading.read() || *self.timeline.state.paginating.read()
    }

    pub fn at_start(&self) -> bool {
        *self.timeline.state.at_start.read()
    }

    /// Older history (skipped while a page loads or at the start).
    pub fn load_older(&self) {
        self.timeline.request_page();
    }

    /// The composer, sending to this room.
    pub fn composer(&self, room_id: &str) -> Element {
        super::composer(self.ui, room_id, None, &self.timeline, "Write a post").into_element()
    }
}
