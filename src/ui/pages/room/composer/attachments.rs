//! Attachments: the Android picker sheet, picking into the preview, and the
//! banner of a file being sent.

use freya::prelude::*;

use super::preview::PendingAttachment;
use crate::ui::components::{ListItem, bottom_sheet};
use crate::utils::const_values::AppColors;
use crate::utils::media::{self, AttachSource};
use crate::utils::on_tokio;

/// Picks a file from `source` into `pending`, for the preview. The picker
/// runs on tokio; the result lands in the composer's `scope`.
pub(super) fn pick_into(
    source: AttachSource,
    mut pending: State<Option<PendingAttachment>>,
    scope: ScopeId,
) {
    let picked = on_tokio(media::pick_attachment(source));
    spawn_in_scope(
        async move {
            let Some(file) = picked.await.flatten() else {
                tracing::info!(?source, "attachment: nothing picked");
                return;
            };
            tracing::info!(?source, size = file.bytes.len(), "attachment picked");
            pending.set(Some(PendingAttachment::new(file)));
        },
        scope,
    );
}

/// Android: Photos & videos / Camera / File, and Poll.
pub(super) fn attach_sheet(
    mut open: State<bool>,
    pending: State<Option<PendingAttachment>>,
    mut poll_open: State<bool>,
    scope: ScopeId,
    c: AppColors,
) -> Element {
    let leading = |icon: Bytes| {
        rect()
            .width(Size::px(40.))
            .height(Size::px(40.))
            .corner_radius(20.)
            .center()
            .background(c.primary_container)
            .child(
                SvgViewer::new(icon)
                    .width(Size::px(20.))
                    .height(Size::px(20.))
                    .color(c.on_primary_container),
            )
    };
    let option = |icon: Bytes, text: &'static str, source: AttachSource| {
        ListItem::new(text)
            .leading(
                rect()
                    .width(Size::px(40.))
                    .height(Size::px(40.))
                    .corner_radius(20.)
                    .center()
                    .background(c.primary_container)
                    .child(
                        SvgViewer::new(icon)
                            .width(Size::px(20.))
                            .height(Size::px(20.))
                            .color(c.on_primary_container),
                    ),
            )
            .on_press(move |_| {
                open.set(false);
                pick_into(source, pending, scope);
            })
    };
    bottom_sheet(c, move || open.set(false))
        .title("Attach")
        .child(option(
            freya_icons::lucide::image(),
            "Photos & videos",
            AttachSource::Gallery,
        ))
        .child(option(
            freya_icons::lucide::camera(),
            "Camera",
            AttachSource::Camera,
        ))
        .child(option(
            freya_icons::lucide::file(),
            "File",
            AttachSource::File,
        ))
        .child(
            ListItem::new("Poll")
                .leading(leading(freya_icons::lucide::chart_bar()))
                .on_press(move |_| {
                    open.set(false);
                    poll_open.set(true);
                }),
        )
        .into_element()
}

/// "Sending…" while an attachment is handed to the send queue.
pub(super) fn sending_banner(sending: bool, c: AppColors) -> Option<Element> {
    sending.then(|| {
        rect()
            .horizontal()
            .width(Size::fill())
            .padding(Gaps::new(4., 12., 0., 12.))
            .cross_align(Alignment::Center)
            .spacing(8.)
            .child(CircularLoader::new().size(16.))
            .child(
                label()
                    .text("Sending…")
                    .font_size(12.)
                    .color(c.on_surface_muted),
            )
            .into_element()
    })
}
