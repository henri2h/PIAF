use freya::prelude::*;
use freya_router::prelude::use_route;

use super::Route;
use super::state::ACTIVE_ROOM_RX;
use crate::ui::pages::{
    room::RoomPage, room_invite::RoomInvite, room_members::RoomMembers, room_search::RoomSearch,
    room_settings::RoomSettings, thread::ThreadPage,
};
use crate::utils::{use_app_colors, use_watch};

/// Right panel in wide mode: a room sub-page from the route, else the active room.
#[derive(PartialEq)]
pub struct ActiveRoomPanel;

impl Component for ActiveRoomPanel {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let active_room = use_watch(ACTIVE_ROOM_RX.get().expect("not initialized"));

        let route = use_route::<Route>();

        match route {
            Route::RoomSettings { room_id } => {
                return rect()
                    .key(format!("settings-{room_id}"))
                    .expanded()
                    .child(RoomSettings { room_id })
                    .into_element();
            }
            Route::RoomEditPage { room_id } => {
                return rect()
                    .key(format!("edit-{room_id}"))
                    .expanded()
                    .child(crate::ui::pages::room_settings::RoomEditPage { room_id })
                    .into_element();
            }
            Route::RoomMembers { room_id } => {
                return rect()
                    .key(format!("members-{room_id}"))
                    .expanded()
                    .child(RoomMembers { room_id })
                    .into_element();
            }
            Route::RoomInvite { room_id } => {
                return rect()
                    .key(format!("invite-{room_id}"))
                    .expanded()
                    .child(RoomInvite { room_id })
                    .into_element();
            }
            // In place of its room; back returns to the room's route.
            Route::ThreadPage {
                room_id,
                thread_root,
            } => {
                return rect()
                    .key(format!("thread-{room_id}-{thread_root}"))
                    .expanded()
                    .background(c.surface)
                    .child(ThreadPage {
                        room_id,
                        thread_root,
                    })
                    .into_element();
            }
            Route::RoomSearch { room_id } => {
                return rect()
                    .key(format!("search-{room_id}"))
                    .expanded()
                    .child(RoomSearch { room_id })
                    .into_element();
            }
            _ => {}
        }

        let room_id = match route {
            Route::RoomPage { room_id } => Some(room_id),
            _ => active_room.read().clone(),
        };

        if let Some(room_id) = room_id {
            rect()
                .key(room_id.clone())
                .expanded()
                .background(c.surface)
                .child(RoomPage { room_id })
                .into_element()
        } else {
            rect()
                .expanded()
                .background(c.surface)
                .center()
                .child(
                    label()
                        .text("Select a conversation")
                        .color(c.on_surface_muted),
                )
                .into_element()
        }
    }
}
