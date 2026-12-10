//! A note in the list: title, preview, last change, pin; a shared note leads
//! with its people's faces and names.

use freya::prelude::*;

use super::sharing::{people_avatar, with_label};
use crate::Route;
use crate::app::navigation::push;
use crate::ui::components::{ListItem, row_time};
use crate::utils::notes::engine::NoteSummary;
use crate::utils::use_app_colors;

/// A row's height (the list is virtual).
pub(super) const ROW_H: f32 = 72.;

#[derive(PartialEq)]
pub(super) struct NoteRow {
    pub note: NoteSummary,
    /// Wide desktop: the note open on the right.
    pub selected: bool,
}

impl Component for NoteRow {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let note = &self.note;
        let title = if !note.loaded {
            "Loading…".to_string()
        } else if note.title.is_empty() {
            "Untitled".to_string()
        } else {
            note.title.clone()
        };
        // Shared: whose it is with leads the line, the text follows.
        let supporting = match (note.shared, note.preview.is_empty()) {
            (true, true) => format!("Shared with {}", with_label(note)),
            (true, false) => format!("With {} · {}", with_label(note), note.preview),
            (false, true) => "No text".to_string(),
            (false, false) => note.preview.clone(),
        };
        let trailing = rect()
            .vertical()
            .cross_align(Alignment::End)
            .spacing(6.)
            .maybe_child((note.updated_ts > 0).then(|| row_time(note.updated_ts, c)))
            .maybe_child(note.pinned.then(|| {
                SvgViewer::new(freya_icons::lucide::pin())
                    .color(c.on_surface_variant)
                    .width(Size::px(14.))
                    .height(Size::px(14.))
            }));
        let room_id = note.room_id.clone();
        let row_bg = if self.selected {
            c.surface_container
        } else {
            c.surface
        };
        rect()
            .width(Size::fill())
            .height(Size::px(ROW_H))
            .maybe(self.selected, |r| r.background(c.surface_container))
            .child(
                if note.shared {
                    ListItem::new(title).leading(people_avatar(note, 40., row_bg, c))
                } else {
                    // Round, the avatars' size: titles line up either way.
                    ListItem::new(title).leading(
                        rect()
                            .center()
                            .width(Size::px(40.))
                            .height(Size::px(40.))
                            .corner_radius(20.)
                            // Unlike the selected row's background.
                            .background(if self.selected {
                                c.surface
                            } else {
                                c.surface_container
                            })
                            .child(
                                SvgViewer::new(freya_icons::lucide::notebook_pen())
                                    .color(c.on_surface_variant)
                                    .width(Size::px(20.))
                                    .height(Size::px(20.)),
                            ),
                    )
                }
                .supporting(supporting)
                .trailing(trailing)
                .height(Size::fill())
                .on_press(move |_| {
                    push(Route::NotePage {
                        room_id: room_id.clone(),
                    })
                }),
            )
    }
}
