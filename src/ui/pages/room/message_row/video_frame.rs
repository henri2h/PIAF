use std::time::Duration;

use freya::prelude::*;
use freya_query::prelude::*;
use matrix_sdk::ruma::events::room::MediaSource;

use crate::ui::components::{MediaThumbnail, ViewerSource};
use crate::utils::media::media_source_key;
use crate::utils::queries::FetchVideoFrame;

/// The first frame of a video sent without a thumbnail (bridges), read from
/// the stream on Android (`media::video_frame`); dark until it arrives, or if
/// it can't be read.
pub(super) struct VideoFrame {
    pub item_key: String,
    pub source: MediaSource,
}

impl PartialEq for VideoFrame {
    fn eq(&self, other: &Self) -> bool {
        self.item_key == other.item_key
            && media_source_key(&self.source) == media_source_key(&other.source)
    }
}

impl Component for VideoFrame {
    fn render(&self) -> impl IntoElement {
        let frame = use_query(
            Query::new(media_source_key(&self.source), FetchVideoFrame)
                .stale_time(Duration::from_secs(24 * 3600)),
        );
        let bytes = frame.read().state().ok().cloned();
        let placeholder = rect()
            .width(Size::fill())
            .height(Size::fill())
            .background((24u8, 24u8, 28u8));
        match bytes {
            // Keyed: `MediaThumbnail` reads its source once, on mount.
            Some(bytes) => rect()
                .key("frame")
                .width(Size::fill())
                .height(Size::fill())
                .child(MediaThumbnail {
                    item_key: format!("{}-frame", self.item_key),
                    blurhash: None,
                    thumbnail_source: Some(ViewerSource::Bytes(bytes)),
                    fallback_source: None,
                    thumb_size: None,
                })
                .into_element(),
            None => placeholder.key("placeholder").into_element(),
        }
    }
}
