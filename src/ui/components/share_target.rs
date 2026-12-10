//! "Share to…": the room picker for content other apps shared to us
//! (`utils::share_intent`). The picked room opens with the text in its
//! composer and the files in the attachment preview.

use freya::prelude::*;

use crate::app::navigation::{Back, navigate_to_room, use_back_handler};
use crate::ui::components::{adaptive_sheet, room_picker};
use crate::utils::{room_list, share_intent, use_app_colors, use_watch};

const LIST_HEIGHT: f32 = 420.;

/// Mounted by the Android layout; `ready`: past the welcome / login pages.
#[derive(PartialEq)]
pub struct ShareTarget {
    pub ready: bool,
}

impl Component for ShareTarget {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let mut query = use_state(String::new);
        let rooms = use_watch(room_list::receiver());
        let incoming = use_watch(&share_intent::incoming());
        let shown = self.ready && incoming.read().is_some();
        use_back_handler(move |back| {
            if !shown {
                return false;
            }
            if back == Back::Handle {
                share_intent::cancel();
            }
            true
        });

        let summary = incoming
            .read()
            .as_ref()
            .map(|shared| shared.lock().unwrap().summary());
        let (true, Some(summary)) = (self.ready, summary) else {
            return rect().into_element();
        };

        let [search, list] = room_picker(
            &rooms.read().rooms,
            query,
            LIST_HEIGHT,
            move |room_id, _| {
                query.set(String::new());
                share_intent::deliver_to(&room_id);
                navigate_to_room(room_id);
            },
            c,
        );
        let what = label()
            .text(summary)
            .font_size(14.)
            .color(c.on_surface_variant)
            .max_lines(2)
            .text_overflow(TextOverflow::Ellipsis);
        let what = rect()
            .width(Size::fill())
            .padding(Gaps::new(0., 20., 12., 20.))
            .child(what);

        adaptive_sheet(
            c,
            Some("Share to…"),
            move || {
                query.set(String::new());
                share_intent::cancel();
            },
            [what.into_element(), search, list],
        )
    }
}
