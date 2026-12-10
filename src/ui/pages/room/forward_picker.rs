//! "Forward to…": picks a joined room for `ui.forward`'s messages.

use freya::prelude::*;

use crate::ui::components::{adaptive_sheet, room_picker};
use crate::utils::{room_list, use_app_colors, use_watch};

use super::message_ops;
use super::ui_ctx::use_room_ui_ctx;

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
        let [search, list] = room_picker(
            &rooms.read().rooms,
            query,
            LIST_HEIGHT,
            move |room_id, name| {
                pending.set(None);
                query.set(String::new());
                message_ops::forward(ui, room_id, name, messages.clone());
            },
            c,
        );

        adaptive_sheet(
            c,
            Some("Forward to…"),
            move || {
                pending.set(None);
                query.set(String::new());
            },
            [search, list],
        )
    }
}
