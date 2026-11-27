//! "Forward to…": picks a joined room for `ui.forward`'s messages.

use freya::prelude::*;

use crate::ui::components::{ListItem, SearchBox, adaptive_sheet, room_avatar_of};
use crate::ui::pages::home::search::find_match;
use crate::utils::{room_list, use_app_colors, use_watch};

use super::message_ops;
use super::ui_ctx::use_room_ui_ctx;

/// Rows shown at most (the list isn't virtual; the search narrows it).
const MAX_ROOMS: usize = 60;
const LIST_HEIGHT: f32 = 380.;

#[derive(PartialEq)]
pub(super) struct ForwardPicker;

impl Component for ForwardPicker {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let ui = use_room_ui_ctx();
        let mut query = use_state(String::new);
        let rooms = use_watch(room_list::receiver());

        let mut pending = ui.forward;
        let Some(messages) = pending.read().clone() else {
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
            let messages = messages.clone();
            let avatar = room_avatar_of(&room_id, &name, 40., c.surface_container);
            rect()
                .key(&room_id)
                .width(Size::fill())
                .child(
                    ListItem::new(name.clone())
                        .leading(avatar)
                        .on_press(move |_| {
                            pending.set(None);
                            query.set(String::new());
                            message_ops::forward(
                                ui,
                                room_id.clone(),
                                name.clone(),
                                messages.clone(),
                            );
                        }),
                )
                .into_element()
        });
        let list = ScrollView::new()
            .width(Size::fill())
            .height(Size::px(LIST_HEIGHT))
            .children(rows);
        let search = rect()
            .width(Size::fill())
            .padding(Gaps::new(0., 16., 8., 16.))
            .child(SearchBox {
                value: query,
                placeholder: "Search rooms…",
                auto_focus: false,
            });

        adaptive_sheet(
            c,
            Some("Forward to…"),
            move || {
                pending.set(None);
                query.set(String::new());
            },
            [search.into_element(), list.into_element()],
        )
    }
}
