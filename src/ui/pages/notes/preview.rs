//! A note read as rendered markdown (the app bar's eye button).

use freya::prelude::*;

use crate::utils::notes::engine::OpenNote;
use crate::utils::{use_app_colors, use_watch_tick};

#[derive(PartialEq)]
pub(super) struct NotePreview {
    pub note: OpenNote,
}

impl Component for NotePreview {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        // Re-renders when a collaborator changes it.
        let _ = use_watch_tick(&self.note.remote).read();
        let text = self.note.doc.lock().unwrap().text();
        // The first line is the title, as in the editor (not a paragraph).
        let (title, rest) = text.split_once('\n').unwrap_or((&text, ""));
        let title = title.trim_start_matches('#').trim();
        let body = if text.trim().is_empty() {
            label()
                .text("Nothing written yet")
                .font_size(16.)
                .color(c.on_surface_muted)
                .into_element()
        } else {
            rect()
                .vertical()
                .width(Size::fill())
                .spacing(12.)
                .maybe_child((!title.is_empty()).then(|| {
                    label()
                        .text(title.to_string())
                        .font_size(24.)
                        .font_weight(FontWeight::BOLD)
                        .color(c.on_surface)
                }))
                .maybe_child((!rest.trim().is_empty()).then(|| {
                    MarkdownViewer::new(rest.to_string())
                        .color(c.on_surface)
                        .color_link(c.primary)
                }))
                .into_element()
        };
        ScrollView::new()
            .width(Size::fill())
            .height(Size::fill())
            .child(
                rect()
                    .width(Size::fill())
                    .padding(Gaps::new(20., 20., 80., 20.))
                    .child(body),
            )
    }
}
