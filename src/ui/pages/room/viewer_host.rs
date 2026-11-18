use freya::prelude::*;

use super::use_room_timeline::RoomTimeline;
use crate::ui::components::{MediaViewer, MediaViewerItem};
use crate::utils::timeline_media;

use super::VIEWER_LAYER;

/// The media viewer over the room. Its own component, mounted only while the
/// viewer is open: it alone follows the timeline's messages for the images,
/// so `RoomView` doesn't re-render on every timeline update.
#[derive(PartialEq)]
pub(super) struct ViewerHost {
    pub timeline: RoomTimeline,
    pub selected_key: State<Option<String>>,
}

impl Component for ViewerHost {
    fn render(&self) -> impl IntoElement {
        let messages = self.timeline.state.messages;
        // Rebuilt (and the viewer re-rendered) only when the images change.
        let items = use_memo(move || {
            let entries: Vec<_> = messages
                .read()
                .iter()
                .flat_map(|item| timeline_media::entries(item))
                .collect();
            MediaViewerItem::from_entries(entries)
        });
        let handle = self.timeline.clone();
        rect()
            .position(Position::new_absolute().top(0.).left(0.))
            .layer(VIEWER_LAYER)
            // Not `expanded()`: that is the space the siblings leave, none here.
            .width(Size::percent(100.))
            .height(Size::percent(100.))
            .child(MediaViewer {
                items: items.read().clone(),
                selected_key: self.selected_key,
                // Through `request_page`: skips while a page runs or at the start.
                on_load_more: Some(std::rc::Rc::new(move || handle.request_page())),
                on_show_in_chat: None,
            })
    }
}
