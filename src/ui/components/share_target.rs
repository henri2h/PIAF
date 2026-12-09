//! "Share to…": the room picker for content other apps shared to us
//! (`utils::share_intent`). The picked room opens with the text in its
//! composer and the files in the attachment preview.

use freya::prelude::*;

use crate::app::navigation::{Back, navigate_to_room, use_back_handler};
use crate::ui::components::{ListItem, SearchBox, adaptive_sheet, room_avatar_of};
use crate::ui::pages::home::search::find_match;
use crate::utils::{room_list, share_intent, use_app_colors, use_watch};

/// Rows shown at most (the list isn't virtual; the search narrows it).
const MAX_ROOMS: usize = 60;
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

        let q = query.read().trim().to_string();
        // The room list's order: sections, then recency.
        let snapshot = rooms.read().rooms.clone();
        let shown: Vec<(String, String)> = snapshot
            .iter()
            .filter(|s| !s.is_invite && (q.is_empty() || find_match(&s.name, &q).is_some()))
            .take(MAX_ROOMS)
            .map(|s| (s.room_id.clone(), s.name.clone()))
            .collect();

        let rows = shown.into_iter().map(move |(room_id, name)| {
            let avatar = room_avatar_of(&room_id, &name, 40., c.surface_container);
            rect()
                .key(&room_id)
                .width(Size::fill())
                .child(ListItem::new(name).leading(avatar).on_press(move |_| {
                    query.set(String::new());
                    share_intent::deliver_to(&room_id);
                    navigate_to_room(room_id.clone());
                }))
                .into_element()
        });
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
        let search = rect()
            .width(Size::fill())
            .padding(Gaps::new(0., 16., 8., 16.))
            .child(SearchBox {
                value: query,
                placeholder: "Search rooms…",
                auto_focus: false,
            });
        let list = ScrollView::new()
            .width(Size::fill())
            .height(Size::px(LIST_HEIGHT))
            .children(rows);

        adaptive_sheet(
            c,
            Some("Share to…"),
            move || {
                query.set(String::new());
                share_intent::cancel();
            },
            [
                what.into_element(),
                search.into_element(),
                list.into_element(),
            ],
        )
    }
}
