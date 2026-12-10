//! What creating and editing a profile share: the preview card, its cover
//! (picked, current, or an invitation to add one) and the fields' headings.

use freya::prelude::*;
use matrix_sdk::ruma::OwnedMxcUri;
use matrix_sdk::ruma::events::room::MediaSource;

use super::privacy_badge::privacy_badge;
use crate::ui::components::{Avatar, MediaThumbnail, TextBox, ViewerSource};
use crate::utils::avatars::AvatarSource;
use crate::utils::const_values::AppColors;
use crate::utils::id_color;
use crate::utils::media::{self, AttachSource};
use crate::utils::on_tokio;
use crate::utils::social::profile::Privacy;

/// The cover's preview height (MSC4221 banners are 16:9; cropped here).
pub(super) const COVER_H: f32 = 150.;

/// A picked cover: preview key, type and bytes.
#[derive(Clone, PartialEq)]
pub(super) struct Cover {
    pub key: String,
    pub mime: mime::Mime,
    pub bytes: bytes::Bytes,
}

/// What the cover area shows.
#[derive(Clone, PartialEq)]
pub(super) enum CoverView {
    /// Just picked, not uploaded yet.
    Picked(Cover),
    /// The profile's current cover.
    Current(OwnedMxcUri),
    None,
}

/// A profile's cover picture, filling its frame.
pub(super) fn current_cover(url: OwnedMxcUri) -> Element {
    MediaThumbnail {
        item_key: format!("cover-{url}"),
        blurhash: None,
        thumbnail_source: Some(ViewerSource::Remote(MediaSource::Plain(url))),
        fallback_source: None,
        thumb_size: Some((960, 540)),
    }
    .into_element()
}

/// The profile as it will look: cover (editable), picture, name (or a
/// placeholder while empty), my user id and who can follow.
pub(super) fn preview_card(
    cover: State<CoverView>,
    avatar: AvatarSource,
    name: &str,
    privacy: Option<Privacy>,
    c: AppColors,
) -> Element {
    let me = crate::utils::matrix::my_user_id().unwrap_or_default();
    let name = match name.trim() {
        "" => "Your name",
        name => name,
    };
    rect()
        .vertical()
        .width(Size::fill())
        .corner_radius(20.)
        .overflow(Overflow::Clip)
        .background(c.surface_container)
        .child(cover_area(cover.read().clone(), cover, c))
        .child(
            rect()
                .horizontal()
                .width(Size::fill())
                .content(Content::Flex)
                .cross_align(Alignment::Center)
                .padding(Gaps::new(14., 16., 16., 16.))
                .spacing(14.)
                .child(Avatar {
                    size: 64.,
                    source: Some(avatar),
                    name: name.to_string(),
                    color: id_color(&me),
                })
                .child(
                    rect()
                        .vertical()
                        .width(Size::flex(1.))
                        .spacing(2.)
                        .child(
                            label()
                                .width(Size::fill())
                                .text(name.to_string())
                                .max_lines(1)
                                .text_overflow(TextOverflow::Ellipsis)
                                .font_size(18.)
                                .font_weight(FontWeight::SEMI_BOLD)
                                .color(c.on_surface),
                        )
                        .child(label().text(me).font_size(13.).color(c.on_surface_muted))
                        .maybe_child(privacy.map(|p| privacy_badge(p, c))),
                ),
        )
        .into_element()
}

/// Opens the photo picker; a picked picture lands in `cover`.
pub(super) fn pick_cover(mut cover: State<CoverView>) {
    let picked = on_tokio(media::pick_attachment(AttachSource::Gallery));
    spawn(async move {
        if let Some(Some(file)) = picked.await
            && file.mime.type_() == mime::IMAGE
        {
            cover.set(CoverView::Picked(Cover {
                key: crate::utils::unique_key("picked-cover"),
                mime: file.mime,
                bytes: file.bytes.into(),
            }));
        }
    });
}

/// The cover: a tap picks one; with a cover, Change / Remove on top of it.
pub(super) fn cover_area(view: CoverView, mut state: State<CoverView>, c: AppColors) -> Element {
    let frame = rect()
        .width(Size::fill())
        .height(Size::px(COVER_H))
        .on_press(move |_| pick_cover(state));
    let picture = match &view {
        CoverView::Picked(cover) => Some(
            ImageViewer::new((cover.key.clone(), cover.bytes.clone()))
                .width(Size::fill())
                .height(Size::fill())
                .aspect_ratio(AspectRatio::Max)
                .image_cover(ImageCover::Center)
                .into_element(),
        ),
        CoverView::Current(url) => Some(current_cover(url.clone())),
        CoverView::None => None,
    };
    let Some(picture) = picture else {
        return frame
            .background(c.primary_container)
            .center()
            .child(
                rect()
                    .vertical()
                    .cross_align(Alignment::Center)
                    .spacing(6.)
                    .child(
                        SvgViewer::new(freya_icons::lucide::image_plus())
                            .width(Size::px(28.))
                            .height(Size::px(28.))
                            .color(c.on_primary_container),
                    )
                    .child(
                        label()
                            .text("Add a cover picture")
                            .font_size(14.)
                            .font_weight(FontWeight::MEDIUM)
                            .color(c.on_primary_container),
                    ),
            )
            .into_element();
    };
    let pill = |icon: bytes::Bytes, text: &'static str| {
        rect()
            .horizontal()
            .cross_align(Alignment::Center)
            .spacing(6.)
            .padding(Gaps::new(6., 12., 6., 10.))
            .corner_radius(16.)
            .background((0u8, 0u8, 0u8, 150u8))
            .child(
                SvgViewer::new(icon)
                    .width(Size::px(15.))
                    .height(Size::px(15.))
                    .color((255u8, 255u8, 255u8)),
            )
            .child(
                label()
                    .text(text)
                    .font_size(13.)
                    .font_weight(FontWeight::MEDIUM)
                    .color((255u8, 255u8, 255u8)),
            )
    };
    frame
        .child(picture)
        .child(
            rect()
                .position(Position::new_absolute().top(10.).right(10.))
                .layer(1)
                .horizontal()
                .spacing(8.)
                .child(pill(freya_icons::lucide::image(), "Change").on_press(
                    move |e: Event<PressEventData>| {
                        e.stop_propagation();
                        pick_cover(state);
                    },
                ))
                .child(pill(freya_icons::lucide::trash_2(), "Remove").on_press(
                    move |e: Event<PressEventData>| {
                        e.stop_propagation();
                        state.set(CoverView::None);
                    },
                )),
        )
        .into_element()
}

pub(super) fn heading(text: &'static str, c: AppColors) -> Element {
    label()
        .text(text)
        .font_size(13.)
        .font_weight(FontWeight::MEDIUM)
        .color(c.primary)
        .into_element()
}

pub(super) fn field(title: &'static str, input: TextBox, c: AppColors) -> Element {
    rect()
        .vertical()
        .width(Size::fill())
        .spacing(6.)
        .child(heading(title, c))
        .child(input)
        .into_element()
}
