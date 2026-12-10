//! A room picker's body for a sheet: a search field over the joined rooms,
//! in the room list's order (forwarding, sharing to PIAF).

use freya::prelude::*;

use super::{ListItem, SearchBox, room_avatar_of};
use crate::ui::pages::home::search::find_match;
use crate::utils::const_values::AppColors;
use crate::utils::room_list::RoomSummary;

/// Rows shown at most (the list isn't virtual; the search narrows it).
const MAX_ROOMS: usize = 60;

/// The search field and the list of `rooms` matching `query`; a tap calls
/// `on_pick(room_id, name)`.
pub fn room_picker(
    rooms: &[RoomSummary],
    query: State<String>,
    list_height: f32,
    on_pick: impl FnMut(String, String) + Clone + 'static,
    c: AppColors,
) -> [Element; 2] {
    let q = query.read().trim().to_string();
    let rows: Vec<Element> = rooms
        .iter()
        .filter(|s| !s.is_invite && (q.is_empty() || find_match(&s.name, &q).is_some()))
        .take(MAX_ROOMS)
        .map(|s| {
            let (room_id, name) = (s.room_id.clone(), s.name.clone());
            let avatar = room_avatar_of(&room_id, &name, 40., c.surface_container);
            let mut on_pick = on_pick.clone();
            rect()
                .key(&room_id)
                .width(Size::fill())
                .child(
                    ListItem::new(name.clone())
                        .leading(avatar)
                        .on_press(move |_| on_pick(room_id.clone(), name.clone())),
                )
                .into_element()
        })
        .collect();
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
        .height(Size::px(list_height))
        .children(rows);
    [search.into_element(), list.into_element()]
}
