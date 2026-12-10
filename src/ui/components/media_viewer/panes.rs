use bytes::Bytes;
use freya::prelude::*;

use super::MediaViewerItem;
use super::gesture::Gesture;
use crate::ui::components::MediaThumbnail;

/// Previous, current and next image side by side, following the gesture.
pub(super) fn strip(
    g: &Gesture,
    items: &[MediaViewerItem],
    idx: usize,
    bytes: Option<Vec<u8>>,
    waiting_next: bool,
) -> Rect {
    let item = &items[idx];
    let (width, height) = (g.viewport.x, g.viewport.y);
    let dismiss = g.dismiss_progress();

    let current = if waiting_next {
        rect()
            .expanded()
            .center()
            .child(CircularLoader::new())
            .into_element()
    } else if let Some(b) = bytes {
        ImageViewer::new((item.key.clone(), Bytes::from(b)))
            .width(Size::fill())
            .height(Size::fill())
            .aspect_ratio(AspectRatio::Min)
            .image_cover(ImageCover::Center)
            .into_element()
    } else {
        // The thumbnail (or blurhash) while the full image loads.
        rect()
            .expanded()
            .child(placeholder(item))
            .child(
                rect()
                    .position(Position::new_absolute().top(0.).left(0.))
                    .width(Size::percent(100.))
                    .height(Size::percent(100.))
                    .center()
                    .child(CircularLoader::new().size(40.)),
            )
            .into_element()
    };
    let shrink = g.scale * (1. - 0.15 * dismiss);
    // Moved by `position`, not `offset_*`: that moves the children, and the
    // scale would then pivot on the unmoved centre.
    let pane = |x: f32, y: f32, child: Element| {
        rect()
            .position(Position::new_absolute().top(y).left(x))
            .width(Size::px(width))
            .height(Size::px(height))
            .child(child)
    };
    rect()
        .expanded()
        .overflow(Overflow::Clip)
        .maybe_child((idx > 0).then(|| pane(g.dx - width, 0., placeholder(&items[idx - 1]))))
        .child(
            pane(g.dx + g.offset.x, g.offset.y + g.dy, current)
                .key(item.key.clone())
                .scale((shrink, shrink)),
        )
        .maybe_child(
            items
                .get(idx + 1)
                .map(|next| pane(g.dx + width, 0., placeholder(next))),
        )
}

/// The thumbnail (or blurhash) of `item`: neighbours, and the current image
/// while it loads. Keyed so it remounts per item.
fn placeholder(item: &MediaViewerItem) -> Element {
    rect()
        .key(format!("{}-ph", item.key))
        .expanded()
        .child(MediaThumbnail {
            item_key: item.key.clone(),
            blurhash: item.blurhash.clone(),
            thumbnail_source: item.thumbnail_source.clone(),
            fallback_source: None,
            thumb_size: None,
        })
        .into_element()
}
