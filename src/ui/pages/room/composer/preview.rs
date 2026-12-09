//! An attachment picked or pasted, shown before it is sent: the image (or a
//! file card), a caption, Cancel / Send.

use freya::prelude::*;

use crate::app::navigation::use_back_handler;
use crate::ui::components::{ListItem, SearchField, TextKind, adaptive_sheet, dialog_button};
use crate::utils::media::{self, PickedFile, format_file_size};
use crate::utils::{on_tokio, use_app_colors};

/// The attachment waiting for Send.
#[derive(Clone)]
pub(super) struct PendingAttachment {
    /// Caches the preview image: a second paste must not show the first.
    pub key: String,
    pub name: String,
    pub mime: mime::Mime,
    pub bytes: bytes::Bytes,
}

impl PartialEq for PendingAttachment {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl PendingAttachment {
    pub fn new(file: PickedFile) -> Self {
        Self {
            key: crate::utils::unique_key("pending-attachment"),
            name: file.file_name,
            mime: file.mime,
            bytes: file.bytes.into(),
        }
    }

    fn is_image(&self) -> bool {
        self.mime.type_() == mime::IMAGE
    }
}

#[derive(PartialEq)]
pub(super) struct AttachmentPreview {
    pub room_id: String,
    pub thread_root: Option<String>,
    pub pending: State<Option<PendingAttachment>>,
    /// "Sending…" in the composer until the send queue took it.
    pub sending: State<bool>,
    /// The composer's: the send outlives this sheet.
    pub scope: ScopeId,
    pub timeline_scroll: ScrollController,
}

impl Component for AttachmentPreview {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let mut pending = self.pending;
        let caption = use_state(String::new);
        let dismiss = use_state(|| false);
        use_back_handler(move |back| {
            if back == crate::app::navigation::Back::Handle {
                let mut pending = pending;
                pending.set(None);
            }
            true
        });

        let Some(file) = pending.read().clone() else {
            return rect().into_element();
        };

        let room_id = self.room_id.clone();
        let thread_root = self.thread_root.clone();
        let (mut sending, scope, mut timeline_scroll) =
            (self.sending, self.scope, self.timeline_scroll);
        let send = move || {
            let Some(file) = pending.peek().clone() else {
                return;
            };
            pending.set(None);
            sending.set(true);
            // The local echo lands at the end: show it.
            timeline_scroll.scroll_to(ScrollPosition::End, Direction::Vertical);
            let (room_id, thread_root) = (room_id.clone(), thread_root.clone());
            let caption = Some(caption.peek().clone());
            let done = on_tokio(async move {
                media::send_attachment(
                    &room_id,
                    thread_root.as_deref(),
                    &file.name,
                    &file.mime,
                    file.bytes.to_vec(),
                    caption,
                    None,
                )
                .await;
            });
            spawn_in_scope(
                async move {
                    done.await;
                    sending.set(false);
                },
                scope,
            );
        };

        let preview = if file.is_image() {
            rect()
                .width(Size::fill())
                .height(Size::px(280.))
                .corner_radius(12.)
                .overflow(Overflow::Clip)
                .background(c.surface_container)
                .center()
                .child(
                    ImageViewer::new((file.key.clone(), file.bytes.clone()))
                        .width(Size::fill())
                        .height(Size::fill())
                        .aspect_ratio(AspectRatio::Min)
                        .image_cover(ImageCover::Center),
                )
                .into_element()
        } else {
            rect()
                .width(Size::fill())
                .corner_radius(12.)
                .background(c.surface_container)
                .child(
                    ListItem::new(file.name.clone())
                        .icon(freya_icons::lucide::file(), c.primary)
                        .supporting(format_file_size(file.bytes.len() as u64)),
                )
                .into_element()
        };

        let field = if cfg!(target_os = "android") {
            let mut send = send.clone();
            rect()
                .horizontal()
                .width(Size::fill())
                .height(Size::px(44.))
                .content(Content::Flex)
                .cross_align(Alignment::Center)
                .corner_radius(8.)
                .background(c.surface_container)
                .padding(Gaps::new(0., 2., 0., 12.))
                .child(SearchField {
                    value: caption,
                    placeholder: "Add a caption",
                    kind: TextKind::Plain,
                    wrap: false,
                    on_submit: EventHandler::new(move |_: String| send()),
                    dismiss,
                    auto_focus: false,
                    font_size: 16.,
                    a11y_id: None,
                    next: false,
                })
                .into_element()
        } else {
            let mut send = send.clone();
            Input::new(caption)
                .placeholder("Add a caption")
                .width(Size::fill())
                .auto_focus(true)
                .on_submit(move |_| send())
                .into_element()
        };

        let mut send_button = send;
        let buttons = rect()
            .horizontal()
            .width(Size::fill())
            .main_align(Alignment::End)
            .spacing(8.)
            .child(dialog_button(
                "Cancel",
                None,
                c.primary,
                EventHandler::new(move |_| pending.set(None)),
            ))
            .child(dialog_button(
                "Send",
                Some(c.primary),
                c.on_primary,
                EventHandler::new(move |_| send_button()),
            ));

        let body = rect()
            .vertical()
            .width(Size::fill())
            .padding(Gaps::new(4., 16., 12., 16.))
            .spacing(12.)
            .child(preview)
            .child(field)
            .child(buttons)
            .into_element();

        let title = match file.mime.type_() {
            mime::IMAGE => "Send image",
            mime::VIDEO => "Send video",
            _ => "Send file",
        };
        adaptive_sheet(c, Some(title), move || pending.set(None), [body])
    }
}
