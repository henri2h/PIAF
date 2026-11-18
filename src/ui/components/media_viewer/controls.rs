use std::rc::Rc;

use bytes::Bytes;
use freya::prelude::*;

use super::MediaViewerItem;
use crate::ui::components::IconButton;
use crate::utils::insets::{self, status_bar_inset};
use crate::utils::media::save_to_downloads;

const WHITE: (u8, u8, u8) = (255, 255, 255);
const DISABLED: (u8, u8, u8) = (110, 110, 110);

pub(super) struct Controls<'a> {
    pub item: &'a MediaViewerItem,
    pub idx: usize,
    pub total: usize,
    /// Full-resolution bytes, once loaded (download, share).
    pub bytes: Option<Vec<u8>>,
    pub opacity: f32,
    pub height: f32,
    pub can_load_more: bool,
    pub on_show_in_chat: Option<Rc<dyn Fn(String)>>,
    pub go_prev: Rc<dyn Fn()>,
    pub go_next: Rc<dyn Fn()>,
    pub close: Rc<dyn Fn()>,
}

/// Touches on the controls are theirs, not the image's gestures.
pub(super) fn own_touches(el: Rect) -> Rect {
    el.on_touch_start(|e: Event<TouchEventData>| e.stop_propagation())
        .on_touch_move(|e: Event<TouchEventData>| e.stop_propagation())
        .on_touch_end(|e: Event<TouchEventData>| e.stop_propagation())
}

impl Controls<'_> {
    /// Arrows (desktop), top bar and caption, over the image. Fully faded
    /// controls leave: no invisible buttons to hit.
    pub fn build(self) -> Vec<Element> {
        if self.opacity <= 0. {
            return Vec::new();
        }
        let mut out = Vec::new();
        if !cfg!(target_os = "android") {
            out.push(self.arrows());
        }
        out.push(own_touches(self.top_bar()).into_element());
        out.extend(self.caption());
        out
    }

    fn top_bar(&self) -> Rect {
        let item = self.item;
        let subtitle = {
            let counter = (self.total > 1).then(|| format!("{} of {}", self.idx + 1, self.total));
            match (item.info.as_ref().map(|(_, ts)| ts.clone()), counter) {
                (Some(ts), Some(n)) => format!("{ts} · {n}"),
                (Some(ts), None) => ts,
                (None, Some(n)) => n,
                (None, None) => String::new(),
            }
        };
        let title = item
            .info
            .as_ref()
            .map(|(sender, _)| sender.clone())
            .unwrap_or_else(|| "Image".to_string());
        let share = cfg!(target_os = "android").then(|| {
            let bytes = self.bytes.clone();
            let name = format!("{}.img", item.key.replace(['$', ':', '/'], ""));
            icon(freya_icons::lucide::share_2(), "Share", move || {
                if let Some(b) = bytes.clone() {
                    crate::utils::media::share_image(&name, b);
                }
            })
        });
        let show_in_chat = self.on_show_in_chat.clone().map(|f| {
            let key = item.key.clone();
            icon(
                freya_icons::lucide::message_square(),
                "Show in chat",
                move || f(key.clone()),
            )
        });
        let bytes = self.bytes.clone();
        let download = IconButton::new(
            freya_icons::lucide::download(),
            if bytes.is_some() { WHITE } else { DISABLED },
            move |_| {
                if let Some(b) = bytes.clone() {
                    tokio::task::spawn(async move { save_to_downloads(&b).await });
                }
            },
        )
        .tooltip("Download")
        .size(44., 22.);
        let close = self.close.clone();
        rect()
            .position(Position::new_absolute().top(0.).left(0.))
            .width(Size::fill())
            .opacity(self.opacity)
            .padding(Gaps::new(status_bar_inset(), 4., 24., 4.))
            .background(
                LinearGradient::new()
                    .angle(180.)
                    .stop(((0u8, 0u8, 0u8, 170u8), 0.))
                    .stop(((0u8, 0u8, 0u8, 0u8), 100.)),
            )
            .child(
                rect()
                    .horizontal()
                    .width(Size::fill())
                    .height(Size::px(56.))
                    .content(Content::Flex)
                    .cross_align(Alignment::Center)
                    .spacing(4.)
                    .child(icon(
                        freya_icons::lucide::arrow_left(),
                        "Close",
                        move || close(),
                    ))
                    .child(
                        rect()
                            .vertical()
                            .width(Size::flex(1.))
                            .spacing(2.)
                            .child(
                                label()
                                    .width(Size::fill())
                                    .text(title)
                                    .max_lines(1)
                                    .text_overflow(TextOverflow::Ellipsis)
                                    .font_weight(FontWeight::MEDIUM)
                                    .font_size(16.)
                                    .color(WHITE),
                            )
                            .maybe_child((!subtitle.is_empty()).then(|| {
                                label()
                                    .text(subtitle)
                                    .font_size(12.)
                                    .color((210u8, 210u8, 210u8))
                            })),
                    )
                    .maybe_child(show_in_chat)
                    .maybe_child(share)
                    .child(download),
            )
    }

    fn caption(&self) -> Option<Element> {
        let cap = self.item.caption.clone()?;
        Some(
            own_touches(rect())
                .position(Position::new_absolute().bottom(0.).left(0.))
                .width(Size::fill())
                .opacity(self.opacity)
                .padding(Gaps::new(32., 16., 24. + insets::current().bottom, 16.))
                .background(
                    LinearGradient::new()
                        .angle(180.)
                        .stop(((0u8, 0u8, 0u8, 0u8), 0.))
                        .stop(((0u8, 0u8, 0u8, 170u8), 100.)),
                )
                .child(
                    label()
                        .width(Size::fill())
                        .text(cap)
                        .max_lines(6)
                        .text_overflow(TextOverflow::Ellipsis)
                        .font_size(14.)
                        .color(WHITE),
                )
                .into_element(),
        )
    }

    /// Desktop: round arrows over the image's sides (touch swipes instead).
    fn arrows(&self) -> Element {
        let has_prev = self.idx > 0;
        let has_next = self.idx + 1 < self.total;
        let opacity = self.opacity;
        let arrow = |svg: Bytes,
                     tooltip: &'static str,
                     enabled: bool,
                     side: Position,
                     on_press: Rc<dyn Fn()>| {
            rect()
                .position(side)
                .opacity(opacity)
                .corner_radius(24.)
                .background((0u8, 0u8, 0u8, 120u8))
                .child(
                    IconButton::new(svg, if enabled { WHITE } else { DISABLED }, move |_| {
                        on_press()
                    })
                    .tooltip(tooltip)
                    .size(48., 26.),
                )
        };
        let middle = self.height / 2. - 24.;
        rect()
            .position(Position::new_absolute().top(0.).left(0.))
            .width(Size::percent(100.))
            .height(Size::percent(100.))
            .child(arrow(
                freya_icons::lucide::chevron_left(),
                "Previous",
                has_prev || self.can_load_more,
                Position::new_absolute().top(middle).left(12.),
                self.go_prev.clone(),
            ))
            .child(arrow(
                freya_icons::lucide::chevron_right(),
                "Next",
                has_next || self.can_load_more,
                Position::new_absolute().top(middle).right(12.),
                self.go_next.clone(),
            ))
            .into_element()
    }
}

fn icon(svg: Bytes, tooltip: &'static str, mut on_press: impl FnMut() + 'static) -> Element {
    IconButton::new(svg, WHITE, move |_| on_press())
        .tooltip(tooltip)
        .size(44., 22.)
        .into_element()
}
