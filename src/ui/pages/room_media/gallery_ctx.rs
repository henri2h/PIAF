use freya::prelude::*;

use super::selection::Selection;
use super::use_room_media::RoomMedia;
use crate::utils::timeline_media::{MediaEntry, MediaKind};
use std::sync::Arc;

/// State the gallery's parts share: the page's bar, the grid and its cells.
#[derive(Clone, Copy)]
pub(super) struct GalleryCtx {
    pub media: RoomMedia,
    pub selection: State<Selection>,
    /// The date picker is open (asked by the app bar or a date header).
    pub jump_open: State<bool>,
    /// Ctrl / Shift held (desktop clicks).
    pub ctrl: State<bool>,
    pub shift: State<bool>,
    /// Two fingers are down: lifts aren't taps.
    pub pinching: State<bool>,
    pub scroll: ScrollController,
    /// (own, others') messages can be redacted by us.
    pub rights: State<(bool, bool)>,
    /// A short result shown in a `Snackbar`.
    pub message: State<Option<String>>,
}

pub(super) fn use_provide_gallery_ctx(
    room_id: &str,
    media: RoomMedia,
    scroll: ScrollController,
) -> GalleryCtx {
    let ctx = GalleryCtx {
        media,
        selection: use_state(Selection::default),
        jump_open: use_state(|| false),
        ctrl: use_state(|| false),
        shift: use_state(|| false),
        pinching: use_state(|| false),
        scroll,
        rights: use_state(|| (false, false)),
        message: use_state(|| None),
    };
    let room_id = room_id.to_string();
    use_hook(move || {
        let mut rights = ctx.rights;
        spawn(async move { rights.set(super::actions::redaction_rights(&room_id).await) });
    });
    use_provide_context(|| ctx);
    ctx
}

pub(super) fn use_gallery_ctx() -> GalleryCtx {
    use_consume::<GalleryCtx>()
}

impl GalleryCtx {
    pub fn selecting(&self) -> bool {
        !self.selection.read().is_empty()
    }

    /// Entries of `kind`, newest first.
    pub fn visible(&self, kind: MediaKind) -> Vec<Arc<MediaEntry>> {
        self.media
            .entries
            .read()
            .iter()
            .filter(|e| e.kind() == kind)
            .cloned()
            .collect()
    }

    /// Whether we may delete the message behind `entry`.
    pub fn can_delete(&self, entry: &MediaEntry) -> bool {
        let (own, others) = *self.rights.read();
        entry.event_id.is_some()
            && if crate::utils::matrix::my_user_id().as_deref() == Some(entry.sender_id.as_str()) {
                own
            } else {
                others
            }
    }
}
