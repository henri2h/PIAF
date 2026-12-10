//! Notes (Android tab, desktop home bar): end-to-end encrypted notes that
//! sync across devices and can be shared to edit together. Built by
//! `utils::notes`; a note opens `Route::NotePage`.

mod editor;
mod format_bar;
mod here_now;
mod history;
mod invite_row;
mod note_page;
mod note_row;
mod preview;
mod settings;
mod sharing;
mod slash_menu;
mod table_card;
mod table_sheet;

pub use note_page::NotePage;

use freya::prelude::*;
use freya_router::prelude::use_route;

use crate::Route;
use crate::app::navigation::push;
use crate::ui::components::{
    FAB_CLEARANCE, SearchBox, TopAppBar, dialog_button, empty_state, fab, loading_state, slot,
};
use crate::utils::notes::{actions, engine};
use crate::utils::{on_tokio, use_app_colors, use_watch};
use invite_row::NoteInviteRow;
use note_row::{NoteRow, ROW_H};

/// Rows of the list: invites first, then the notes.
#[derive(Clone)]
enum Row {
    Invite(engine::NoteInvite),
    Note(engine::NoteSummary),
}

#[derive(PartialEq)]
pub struct NotesPage;

impl Component for NotesPage {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        use_hook(engine::start);
        let snapshot = use_watch(engine::receiver());
        let query = use_state(String::new);
        let creating = use_state(|| false);
        let scroll = crate::utils::use_remembered_scroll("notes").scroll;
        let route = use_route::<Route>();
        let selected = match route {
            Route::NotePage { room_id } => Some(room_id),
            _ => None,
        };
        let is_creating = *creating.read();

        // The page's: the button pressed (FAB, empty state) goes away while
        // the note is created, and a task of its own would go with it.
        let scope = current_scope_id();
        let new_note = move || {
            let mut creating = creating;
            if *creating.peek() {
                return;
            }
            creating.set(true);
            let done = on_tokio(actions::create());
            spawn_in_scope(
                async move {
                    let result = done.await;
                    creating.set(false);
                    match result {
                        Some(Ok(room_id)) => push(Route::NotePage { room_id }),
                        Some(Err(e)) => tracing::warn!("notes: can't create a note: {e}"),
                        None => {}
                    }
                },
                scope,
            );
        };

        let list = snapshot.read().clone();
        let q = query.read().trim().to_lowercase();
        // The whole text of each note; a match below the title shows where
        // it is instead of the preview.
        let found = engine::search(&q);
        let rows: Vec<Row> = list
            .invites
            .iter()
            .cloned()
            .map(Row::Invite)
            .chain(list.notes.iter().filter_map(|n| {
                if q.is_empty() || n.title.to_lowercase().contains(&q) {
                    return Some(Row::Note(n.clone()));
                }
                let snippet = found.get(&n.room_id)?;
                Some(Row::Note(engine::NoteSummary {
                    preview: snippet.clone(),
                    ..n.clone()
                }))
            }))
            .collect();

        let body = if !list.ready {
            loading_state(None, c).into_element()
        } else if list.notes.is_empty() && list.invites.is_empty() {
            empty_state(
                freya_icons::lucide::notebook_pen(),
                "No notes yet",
                Some(
                    "Notes are end-to-end encrypted and sync across your devices. Share one to write it together.",
                ),
                c,
            )
            .child(if is_creating {
                rect()
                    .horizontal()
                    .cross_align(Alignment::Center)
                    .spacing(10.)
                    .child(CircularLoader::new().size(20.))
                    .child(
                        label()
                            .text("Creating note…")
                            .font_size(14.)
                            .color(c.on_surface_muted),
                    )
                    .into_element()
            } else {
                dialog_button(
                    "New note",
                    Some(c.primary),
                    c.on_primary,
                    EventHandler::new(move |_| new_note()),
                )
                .into_element()
            })
            .into_element()
        } else if rows.is_empty() {
            empty_state(freya_icons::lucide::search(), "No matching notes", None, c).into_element()
        } else {
            let rows_len = rows.len();
            let list_key = (list.version, q.clone(), selected.clone());
            VirtualScrollView::new_with_data(list_key, move |item, _| {
                let Some(row) = rows.get(item.index) else {
                    // Room for the last row to scroll clear of the button.
                    return rect().key("end").into_element();
                };
                match row {
                    Row::Invite(invite) => rect()
                        .key(format!("invite-{}", invite.room_id))
                        .width(Size::fill())
                        .height(Size::px(ROW_H))
                        .center()
                        .child(NoteInviteRow {
                            invite: invite.clone(),
                        })
                        .into_element(),
                    Row::Note(note) => rect()
                        .key(&note.room_id)
                        .width(Size::fill())
                        .child(NoteRow {
                            selected: selected.as_deref() == Some(note.room_id.as_str()),
                            note: note.clone(),
                        })
                        .into_element(),
                }
            })
            .length(rows_len + 1)
            .item_size(ItemSize::Dynamic(Callback::new(move |i: usize| {
                if i < rows_len { ROW_H } else { FAB_CLEARANCE }
            })))
            .height(Size::fill())
            .scroll_controller(scroll)
            .into_element()
        };

        let mut app_bar = TopAppBar::new("Notes");
        // A tab on Android; desktop opens it from the home bar, so it goes back.
        if cfg!(target_os = "android") {
            app_bar.on_back = None;
        }
        let search = (list.notes.len() > 1).then(|| {
            rect()
                .width(Size::fill())
                .padding(Gaps::new(0., 16., 8., 16.))
                .child(SearchBox {
                    value: query,
                    placeholder: "Search in notes",
                    auto_focus: false,
                })
                .into_element()
        });
        let show_fab = list.ready && !(list.notes.is_empty() && list.invites.is_empty());

        rect()
            .vertical()
            .expanded()
            .content(Content::Flex)
            .background(c.surface)
            .child(app_bar)
            .child(slot(search))
            .child(
                rect()
                    .width(Size::fill())
                    .height(Size::flex(1.))
                    .child(body),
            )
            .maybe_child(show_fab.then(|| {
                fab(
                    freya_icons::lucide::plus(),
                    if is_creating {
                        "Creating note…"
                    } else {
                        "New note"
                    },
                    c,
                    1.,
                    is_creating,
                    new_note,
                )
            }))
    }
}
