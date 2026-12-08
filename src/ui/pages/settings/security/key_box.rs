use freya::prelude::*;
use freya_icons::lucide;

use crate::utils::haptics::{self, Haptic};
use crate::utils::use_app_colors;

/// A recovery key, large, in its groups of 4 (four groups a row), with Copy
/// and (Android) Share.
#[derive(PartialEq)]
pub(super) struct KeyBox {
    pub key: String,
}

impl Component for KeyBox {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let mut copied = use_state(|| false);
        let groups: Vec<String> = self.key.split_whitespace().map(String::from).collect();
        let mut grid = rect()
            .vertical()
            .width(Size::fill())
            .padding(Gaps::new_all(16.))
            .spacing(10.)
            .corner_radius(16.)
            .background(c.surface_container_high);
        for row in groups.chunks(4) {
            let mut line = rect()
                .horizontal()
                .width(Size::fill())
                .content(Content::Flex)
                .main_align(Alignment::SpaceBetween);
            for group in row {
                line = line.child(
                    label()
                        .width(Size::flex(1.))
                        .text(group.clone())
                        .text_align(TextAlign::Center)
                        .font_family("monospace")
                        .font_size(20.)
                        .font_weight(FontWeight::MEDIUM)
                        .color(c.on_surface),
                );
            }
            grid = grid.child(line);
        }

        let key_copy = self.key.clone();
        let copy = Button::new()
            .outline()
            .on_press(move |_| {
                Clipboard::set_text_deferred(key_copy.clone());
                haptics::play(Haptic::Click);
                copied.set(true);
            })
            .child(action_label(
                if *copied.read() {
                    lucide::check()
                } else {
                    lucide::copy()
                },
                if *copied.read() { "Copied" } else { "Copy" },
                c.on_surface,
            ));
        #[cfg(target_os = "android")]
        let share = {
            let key = self.key.clone();
            Some(
                Button::new()
                    .outline()
                    .on_press(move |_| crate::android::share::share_text(&key))
                    .child(action_label(lucide::share_2(), "Share", c.on_surface)),
            )
        };
        #[cfg(not(target_os = "android"))]
        let share: Option<Button> = None;

        rect()
            .vertical()
            .width(Size::fill())
            .spacing(12.)
            .child(grid)
            .child(
                rect()
                    .horizontal()
                    .width(Size::fill())
                    .main_align(Alignment::Center)
                    .spacing(12.)
                    .child(copy)
                    .maybe_child(share),
            )
    }
}

fn action_label(icon: bytes::Bytes, text: &'static str, color: (u8, u8, u8)) -> Rect {
    rect()
        .horizontal()
        .cross_align(Alignment::Center)
        .spacing(8.)
        .child(
            SvgViewer::new(icon)
                .color(color)
                .width(Size::px(18.))
                .height(Size::px(18.)),
        )
        .child(label().text(text).font_size(14.))
}
