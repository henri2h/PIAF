use std::sync::Arc;
use std::time::Duration;

use freya::prelude::*;

use super::gallery_ctx::use_gallery_ctx;
use crate::ui::components::{MediaThumbnail, ViewerSource, use_fade};
use crate::utils::haptics::{self, Haptic};
use crate::utils::timeline_media::{MediaContent, MediaEntry, MediaKind};
use crate::utils::use_app_colors;

const LONG_PRESS_DELAY: Duration = Duration::from_millis(350);

/// Grid cell: image thumbnail; on hover, a scrim with sender and time. A
/// long press (touch) or Ctrl / Shift press (mouse) selects it; while
/// anything is selected a press toggles it.
pub(super) struct MediaThumb {
    pub entry: Arc<MediaEntry>,
    pub cell_size: f32,
    pub selected_key: State<Option<String>>,
    pub selected: bool,
    /// Something is selected: cells show their check circle.
    pub selecting: bool,
}

/// By identity: entries are immutable once extracted.
impl PartialEq for MediaThumb {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.entry, &other.entry)
            && self.cell_size == other.cell_size
            && self.selected_key == other.selected_key
            && self.selected == other.selected
            && self.selecting == other.selecting
    }
}

impl Component for MediaThumb {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let ctx = use_gallery_ctx();
        let mut selected_key = self.selected_key;
        let mut hovered = use_state(|| false);
        let mut press_gen = use_state(|| 0u64);
        // The long press fired: its lift isn't a tap.
        let mut long_pressed = use_state(|| false);
        let scrim = use_fade(*hovered.read(), 120);
        let check = use_fade(self.selected, 120);
        let MediaContent::Image {
            source,
            blurhash,
            thumbnail_source,
            ..
        } = &self.entry.content
        else {
            return rect();
        };
        let key = self.entry.key.clone();
        let press_key = key.clone();
        let touch_key = key.clone();

        rect()
            .width(Size::fill())
            .height(Size::px(self.cell_size))
            .overflow(Overflow::Clip)
            .on_pointer_enter(move |_| hovered.set(true))
            .on_pointer_leave(move |_| hovered.set(false))
            .on_touch_start(move |_| {
                long_pressed.set(false);
                let this = *press_gen.peek() + 1;
                press_gen.set(this);
                let (scroll, key) = (ctx.scroll, touch_key.clone());
                // Changes once the grid takes over this touch or sees it end.
                let touch = scroll.touch_generation();
                spawn(async move {
                    timer(LONG_PRESS_DELAY).await;
                    if *press_gen.peek() == this
                        && scroll.touch_generation() == touch
                        && !*ctx.pinching.peek()
                    {
                        long_pressed.set(true);
                        haptics::play(Haptic::HeavyClick);
                        let mut selection = ctx.selection;
                        selection.write().toggle(&key);
                    }
                });
            })
            .on_touch_end(move |_| *press_gen.write() += 1)
            .on_touch_cancel(move |_| *press_gen.write() += 1)
            .on_press(move |_| {
                if *long_pressed.peek() {
                    long_pressed.set(false);
                    return;
                }
                if *ctx.pinching.peek() {
                    return;
                }
                let mut selection = ctx.selection;
                let selecting = !selection.peek().is_empty();
                let (ctrl, shift) = (*ctx.ctrl.peek(), *ctx.shift.peek());
                if shift {
                    let order = ctx.visible(MediaKind::Image);
                    selection
                        .write()
                        .extend_to(order.iter().map(|e| e.key.as_str()), &press_key);
                } else if selecting || ctrl {
                    selection.write().toggle(&press_key);
                } else {
                    selected_key.set(Some(press_key.clone()));
                }
            })
            .child(MediaThumbnail {
                item_key: self.entry.key.clone(),
                blurhash: blurhash.clone(),
                thumbnail_source: thumbnail_source.clone().map(ViewerSource::Remote),
                fallback_source: Some(ViewerSource::Remote(source.clone())),
                thumb_size: Some((240, 240)),
            })
            .maybe_child((check > 0.).then(|| {
                rect()
                    .position(Position::new_absolute().top(0.).left(0.))
                    .layer(1)
                    .width(Size::fill())
                    .height(Size::fill())
                    .opacity(check)
                    .background((0u8, 0u8, 0u8, 70u8))
                    .interactive(false)
            }))
            .maybe_child((self.selecting || scrim > 0.).then(|| {
                let on = self.selected;
                rect()
                    .position(Position::new_absolute().top(6.).left(6.))
                    .layer(2)
                    .width(Size::px(22.))
                    .height(Size::px(22.))
                    .corner_radius(11.)
                    .center()
                    .border(Border::new().width(2.).fill((255u8, 255u8, 255u8)))
                    .background(if on {
                        Color::from(c.primary)
                    } else {
                        Color::from_argb(60, 0, 0, 0)
                    })
                    .interactive(false)
                    .maybe_child(on.then(|| {
                        SvgViewer::new(freya_icons::lucide::check())
                            .color(c.on_primary)
                            .width(Size::px(14.))
                            .height(Size::px(14.))
                    }))
            }))
            .maybe_child((scrim > 0.).then(|| {
                rect()
                    .position(Position::new_absolute().top(0.).left(0.))
                    .layer(1)
                    .width(Size::fill())
                    .height(Size::fill())
                    .main_align(Alignment::End)
                    .padding(Gaps::new_all(6.))
                    .opacity(scrim)
                    .background((0u8, 0u8, 0u8, 110u8))
                    .interactive(false)
                    .child(
                        label()
                            .text(self.entry.sender_name.clone())
                            .font_size(11.)
                            .font_weight(FontWeight::MEDIUM)
                            .color((255u8, 255u8, 255u8))
                            .max_lines(1),
                    )
                    .child(
                        label()
                            .text(self.entry.timestamp.clone())
                            .font_size(10.)
                            .color((220u8, 220u8, 220u8)),
                    )
            }))
    }
}
