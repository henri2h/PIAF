//! A note's version history (the note menu): one version per editing
//! session, rebuilt from the room's snapshots and updates
//! (`notes::history`). A version opens read only; "Restore" makes it the
//! note's text again, as an edit of ours (synced, and undoable).

use freya::prelude::*;
use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;

use crate::app::navigation::{Back, use_back_handler};
use crate::ui::components::{IconButton, ListItem, adaptive_sheet, dialog_button, loading_state};
use crate::utils::notes::engine::OpenNote;
use crate::utils::notes::history::{self, History, Version};
use crate::utils::time::format_full_timestamp;
use crate::utils::{on_tokio, use_app_colors};

/// The list's and a version's height before they scroll.
const BODY_H: f32 = 420.;
const ROW_H: f32 = 64.;

#[derive(PartialEq)]
pub(super) struct VersionHistory {
    pub note: OpenNote,
    pub on_close: EventHandler<()>,
}

fn when(version: &Version) -> String {
    if version.ts == 0 {
        return "Unknown date".to_string();
    }
    format_full_timestamp(MilliSecondsSinceUnixEpoch(
        version.ts.try_into().unwrap_or_default(),
    ))
}

fn who(version: &Version) -> String {
    match version.authors.as_slice() {
        [] => "Earlier edits".to_string(),
        [one] => format!("Edited by {one}"),
        [first, rest @ ..] => format!("Edited by {first} and {} more", rest.len()),
    }
}

impl Component for VersionHistory {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let mut history: State<Option<Result<History, String>>> = use_state(|| None);
        // A version shown (index), else the list.
        let mut selected: State<Option<usize>> = use_state(|| None);
        use_hook({
            let room_id = self.note.room.room_id().to_string();
            move || {
                let done = on_tokio(history::load(room_id));
                spawn(async move {
                    let result = done.await.unwrap_or_else(|| Err("failed".to_string()));
                    if let Err(e) = &result {
                        tracing::warn!("notes: can't read the history: {e}");
                    }
                    history.set(Some(result));
                });
            }
        });
        // Back: from a version to the list, then closes.
        {
            let on_close = self.on_close.clone();
            use_back_handler(move |back| {
                if back == Back::Handle {
                    if selected.peek().is_some() {
                        let mut selected = selected;
                        selected.set(None);
                    } else {
                        on_close.call(());
                    }
                }
                true
            });
        }

        let loaded = history.read().clone();
        let shown = *selected.read();
        let body = match (loaded, shown) {
            (None, _) => rect()
                .width(Size::fill())
                .height(Size::px(200.))
                .child(loading_state(Some("Reading the note's history…"), c))
                .into_element(),
            (Some(Err(_)), _) => label()
                .margin(Gaps::new(8., 20., 24., 20.))
                .text("The history can't be read right now. Try again later.")
                .font_size(15.)
                .color(c.on_surface_variant)
                .into_element(),
            (Some(Ok(history)), Some(index)) if index < history.versions.len() => {
                let version = history.versions[index].clone();
                let current = index == 0;
                let note = self.note.clone();
                let on_close = self.on_close.clone();
                let restore = (!current).then(|| {
                    dialog_button(
                        "Restore",
                        Some(c.primary),
                        c.on_primary,
                        EventHandler::new({
                            let text = version.text.clone();
                            move |_| {
                                note.restore(&text);
                                on_close.call(());
                            }
                        }),
                    )
                });
                rect()
                    .vertical()
                    .width(Size::fill())
                    .padding(Gaps::new(0., 16., 12., 16.))
                    .spacing(10.)
                    .child(
                        rect()
                            .horizontal()
                            .width(Size::fill())
                            .content(Content::Flex)
                            .cross_align(Alignment::Center)
                            .spacing(8.)
                            .child(
                                IconButton::new(
                                    freya_icons::lucide::arrow_left(),
                                    c.on_surface_variant,
                                    move |_| selected.set(None),
                                )
                                .tooltip("All versions")
                                .size(40., 20.),
                            )
                            .child(
                                rect()
                                    .vertical()
                                    .width(Size::flex(1.))
                                    .child(
                                        label()
                                            .text(when(&version))
                                            .font_size(15.)
                                            .font_weight(FontWeight::MEDIUM)
                                            .color(c.on_surface),
                                    )
                                    .child(
                                        label()
                                            .text(if current {
                                                "The note now".to_string()
                                            } else {
                                                who(&version)
                                            })
                                            .font_size(13.)
                                            .color(c.on_surface_variant),
                                    ),
                            ),
                    )
                    .child(
                        rect()
                            .width(Size::fill())
                            .corner_radius(12.)
                            .background(c.surface_container)
                            .child(
                                ScrollView::new()
                                    .width(Size::fill())
                                    .height(Size::px(BODY_H - 120.))
                                    .child(
                                        rect().width(Size::fill()).padding(16.).child(
                                            MarkdownViewer::new(
                                                if version.text.trim().is_empty() {
                                                    "*Empty*".to_string()
                                                } else {
                                                    version.text.clone()
                                                },
                                            )
                                            .color(c.on_surface)
                                            .color_link(c.primary),
                                        ),
                                    ),
                            ),
                    )
                    .child(
                        rect()
                            .horizontal()
                            .width(Size::fill())
                            .content(Content::Flex)
                            .cross_align(Alignment::Center)
                            .spacing(8.)
                            .child(
                                label()
                                    .width(Size::flex(1.))
                                    .text(if current {
                                        ""
                                    } else {
                                        "Restoring keeps this history: undo takes it back."
                                    })
                                    .font_size(12.)
                                    .color(c.on_surface_muted),
                            )
                            .maybe_child(restore),
                    )
                    .into_element()
            }
            (Some(Ok(history)), _) => {
                let count = history.versions.len();
                let rows = history.versions.iter().enumerate().map(|(i, version)| {
                    ListItem::new(when(version))
                        .supporting(if i == 0 {
                            format!("Current · {}", who(version))
                        } else {
                            who(version)
                        })
                        .chevron()
                        .on_press(move |_| selected.set(Some(i)))
                        .into_element()
                });
                let footer = (!history.complete).then(|| {
                    label()
                        .margin(Gaps::new(8., 20., 0., 20.))
                        .text("Older versions are too far back to rebuild.")
                        .font_size(12.)
                        .color(c.on_surface_muted)
                });
                rect()
                    .vertical()
                    .width(Size::fill())
                    .padding(Gaps::new(0., 0., 16., 0.))
                    .child(
                        ScrollView::new()
                            .width(Size::fill())
                            .height(Size::px((count as f32 * ROW_H).clamp(ROW_H, BODY_H)))
                            .child(rect().vertical().width(Size::fill()).children(rows)),
                    )
                    .maybe_child(footer)
                    .into_element()
            }
        };
        let on_close = self.on_close.clone();
        adaptive_sheet(
            c,
            Some("Version history"),
            move || on_close.call(()),
            [body],
        )
    }
}
