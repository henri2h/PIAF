use freya::prelude::*;
use freya_query::prelude::{Query, use_query};
use matrix_sdk::ruma::events::room::MediaSource;

use crate::ui::components::{MediaThumbnail, ViewerSource};
use crate::utils::const_values::AppColors;
use crate::utils::url_preview::FetchUrlPreview;

use super::PressGuard;

const CARD_W: f32 = 240.;
const THUMB: f32 = 64.;

/// A link's preview under the message text; nothing until (or unless) the
/// homeserver returns one.
pub(super) struct LinkPreview {
    pub url: String,
    pub is_me: bool,
    pub guard: PressGuard,
    pub colors: AppColors,
}

impl PartialEq for LinkPreview {
    fn eq(&self, other: &Self) -> bool {
        self.url == other.url && self.is_me == other.is_me && self.colors == other.colors
    }
}

impl Component for LinkPreview {
    fn render(&self) -> impl IntoElement {
        let query = use_query(
            Query::new(self.url.clone(), FetchUrlPreview)
                .stale_time(std::time::Duration::from_secs(24 * 3600)),
        );
        let preview = query.read().state().ok().cloned().flatten();
        let Some(preview) = preview else {
            return rect().into_element();
        };
        let c = self.colors;
        let (text, muted) = if self.is_me {
            (c.bubble_me_text, c.timestamp_me)
        } else {
            (c.bubble_other_text, c.on_surface_muted)
        };
        let url = self.url.clone();
        let guard = self.guard;

        let thumb = preview.image.clone().map(|mxc| {
            rect()
                .width(Size::px(THUMB))
                .height(Size::px(THUMB))
                .corner_radius(6.)
                .overflow(Overflow::Clip)
                .child(MediaThumbnail {
                    item_key: format!("preview:{mxc}"),
                    blurhash: None,
                    thumbnail_source: None,
                    fallback_source: Some(ViewerSource::Remote(MediaSource::Plain(mxc))),
                    thumb_size: Some((128, 128)),
                })
        });
        let lines = |s: String, size: f32, color, bold: bool, max: usize| {
            let l = label()
                .text(s)
                .font_size(size)
                .color(color)
                .max_lines(max)
                .text_overflow(TextOverflow::Ellipsis);
            if bold {
                l.font_weight(FontWeight::BOLD)
            } else {
                l
            }
        };
        let bar = if self.is_me { text } else { c.primary };

        rect()
            .key("link_preview")
            .horizontal()
            .width(Size::px(CARD_W))
            .content(Content::Flex)
            .spacing(8.)
            .on_press(move |_| {
                if guard.allows() {
                    Platform::get().open_url(url.clone());
                }
            })
            .child(
                rect()
                    .width(Size::px(3.))
                    .height(Size::fill())
                    .corner_radius(2.)
                    .background(bar),
            )
            .child(
                rect()
                    .vertical()
                    .width(Size::flex(1.))
                    .spacing(2.)
                    .maybe_child(preview.site_name.map(|s| lines(s, 12., muted, false, 1)))
                    .maybe_child(preview.title.map(|s| lines(s, 14., text, true, 2)))
                    .maybe_child(preview.description.map(|s| lines(s, 13., muted, false, 2)))
                    .maybe_child(thumb.map(|t| rect().padding(Gaps::new(4., 0., 0., 0.)).child(t))),
            )
            .into_element()
    }
}
