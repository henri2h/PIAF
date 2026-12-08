//! One note: its editor (or the rendered markdown), share, pin, delete.

use freya::prelude::*;

use super::editor::NoteEditor;
use super::here_now::HereNow;
use super::preview::NotePreview;
use super::sharing::SharingBar;
use crate::Route;
use crate::app::navigation::{go_back_or_home, push};
use crate::ui::components::{
    ListItem, TopAppBar, adaptive_sheet, confirm_dialog, loading_state, slot,
};
use crate::utils::notes::{actions, engine};
use crate::utils::{on_tokio, use_app_colors, use_watch};

#[derive(PartialEq)]
pub struct NotePage {
    pub room_id: String,
}

impl Component for NotePage {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let room_id = self.room_id.clone();
        // Menu and dialog tasks run in the page's: those close first.
        let scope = current_scope_id();
        let list = use_watch(engine::receiver());
        let mut note = use_state({
            let room_id = room_id.clone();
            move || engine::open(&room_id)
        });
        // Not known as a note yet (just joined, the sync is behind): again on
        // every list change.
        {
            let room_id = room_id.clone();
            use_side_effect(move || {
                let _ = list.read();
                if note.peek().is_none()
                    && let Some(open) = engine::open(&room_id)
                {
                    note.set(Some(open));
                }
            });
        }
        let preview = use_state(|| false);
        let mut menu_open = use_state(|| false);
        let mut confirm_delete = use_state(|| false);
        let mut deleting = use_state(|| false);

        let summary = list
            .read()
            .notes
            .iter()
            .find(|n| n.room_id == room_id)
            .cloned();
        let pinned = summary.as_ref().is_some_and(|s| s.pinned);
        let shared = summary.as_ref().is_some_and(|s| s.shared);

        let share = {
            let room_id = room_id.clone();
            move || {
                push(Route::RoomInvite {
                    room_id: room_id.clone(),
                })
            }
        };
        // The title is the text's first line, shown large right below.
        let app_bar = TopAppBar::new(if shared { "Shared note" } else { "Note" })
            .action(
                if *preview.read() {
                    freya_icons::lucide::pencil()
                } else {
                    freya_icons::lucide::eye()
                },
                move || {
                    let mut preview = preview;
                    preview.toggle()
                },
            )
            .action(freya_icons::lucide::ellipsis_vertical(), move || {
                let mut menu_open = menu_open;
                menu_open.set(true)
            });

        let open_note = note.read().clone();
        // Over the editor and the preview alike.
        let here_now = open_note.clone().map(|note| HereNow { note });
        let body = match open_note {
            None => loading_state(Some("Opening note…"), c).into_element(),
            Some(open) if *preview.read() => NotePreview { note: open }.into_element(),
            Some(open) => rect()
                .key(&room_id)
                .expanded()
                .child(NoteEditor {
                    note: open,
                    focus_if_empty: true,
                })
                .into_element(),
        };

        let menu = menu_open().then(|| {
            let close = move || menu_open.set(false);
            let toggle_pin = {
                let room_id = room_id.clone();
                move |_| {
                    menu_open.set(false);
                    let done = on_tokio(actions::set_pinned(room_id.clone(), !pinned));
                    spawn_in_scope(
                        async move {
                            if let Some(Err(e)) = done.await {
                                tracing::warn!("notes: can't pin: {e}");
                            }
                        },
                        scope,
                    );
                }
            };
            let share = share.clone();
            adaptive_sheet(
                c,
                Some("Note"),
                close,
                [
                    ListItem::new(if pinned { "Unpin" } else { "Pin to top" })
                        .icon(
                            if pinned {
                                freya_icons::lucide::pin_off()
                            } else {
                                freya_icons::lucide::pin()
                            },
                            c.on_surface_variant,
                        )
                        .on_press(toggle_pin)
                        .into_element(),
                    ListItem::new("Share")
                        .icon(freya_icons::lucide::user_plus(), c.on_surface_variant)
                        .supporting("Invite people to edit it with you")
                        .on_press(move |_| {
                            menu_open.set(false);
                            share()
                        })
                        .into_element(),
                    ListItem::new(if shared { "Leave note" } else { "Delete note" })
                        .icon(freya_icons::lucide::trash_2(), c.error)
                        .destructive()
                        .on_press(move |_| {
                            menu_open.set(false);
                            confirm_delete.set(true);
                        })
                        .into_element(),
                ],
            )
        });

        let confirm = confirm_delete().then(|| {
            let room_id = room_id.clone();
            let (title, message) = if shared {
                (
                    "Leave this note?",
                    "It goes from your devices; the people it is shared with keep it.",
                )
            } else {
                ("Delete this note?", "It is deleted from all your devices.")
            };
            confirm_dialog(
                title,
                message,
                if shared { "Leave" } else { "Delete" },
                move || confirm_delete.set(false),
                move || {
                    confirm_delete.set(false);
                    if *deleting.peek() {
                        return;
                    }
                    deleting.set(true);
                    let done = on_tokio(actions::delete(room_id.clone()));
                    spawn_in_scope(
                        async move {
                            let result = done.await;
                            deleting.set(false);
                            match result {
                                Some(Ok(())) => go_back_or_home(),
                                Some(Err(e)) => tracing::warn!("notes: can't delete: {e}"),
                                None => {}
                            }
                        },
                        scope,
                    );
                },
            )
            .into_element()
        });

        rect()
            .vertical()
            .expanded()
            .content(Content::Flex)
            .background(c.surface)
            .child(app_bar)
            .child(SharingBar {
                note: summary.clone(),
                on_share: EventHandler::new({
                    let share = share.clone();
                    move |_| share()
                }),
            })
            .child(
                rect()
                    .width(Size::fill())
                    .height(Size::flex(1.))
                    .child(body)
                    .maybe_child(here_now),
            )
            .child(slot(menu))
            .child(slot(confirm))
    }
}
