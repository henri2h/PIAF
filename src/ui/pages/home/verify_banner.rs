use freya::prelude::*;

use crate::ui::components::{HoverableExt, IconButton};
use crate::utils::verification::{self, SessionPrompt};
use crate::utils::{use_app_colors, use_watch};

/// Over the room list while this session isn't verified: verify it with
/// another session, or set encryption up when there is none. Dismissible.
#[derive(PartialEq)]
pub struct VerifyBanner;

impl Component for VerifyBanner {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let prompt = use_watch(&verification::session_prompt());
        let current = *prompt.read();
        let shown = crate::ui::components::use_fading(
            (current != SessionPrompt::None).then_some(current),
            200,
        );
        let Some((prompt, opacity)) = shown else {
            return rect().into_element();
        };
        let (text, action) = match prompt {
            SessionPrompt::SetUp => ("Set up encryption to keep your message history", "Set up"),
            _ => (
                "Verify this session to read your encrypted history",
                "Verify",
            ),
        };
        rect()
            .horizontal()
            .content(Content::Flex)
            .width(Size::fill())
            .opacity(opacity)
            .margin(Gaps::new(4., 12., 4., 12.))
            .padding(Gaps::new(8., 4., 8., 16.))
            .spacing(8.)
            .corner_radius(16.)
            .cross_align(Alignment::Center)
            .background(c.primary_container)
            .child(
                SvgViewer::new(freya_icons::lucide::shield())
                    .color(c.on_primary_container)
                    .width(Size::px(20.))
                    .height(Size::px(20.)),
            )
            .child(
                label()
                    .width(Size::flex(1.))
                    .text(text)
                    .font_size(13.)
                    .color(c.on_primary_container),
            )
            .child(
                rect()
                    .padding(Gaps::new(8., 14., 8., 14.))
                    .corner_radius(16.)
                    .background(c.primary)
                    .on_press(move |_| match prompt {
                        SessionPrompt::SetUp => {
                            crate::app::navigation::push(crate::Route::SettingsSecurity)
                        }
                        _ => verification::verify_this_session(),
                    })
                    .child(
                        label()
                            .text(action)
                            .font_size(13.)
                            .font_weight(FontWeight::MEDIUM)
                            .color(c.on_primary),
                    )
                    .hoverable(Size::auto(), Size::auto(), 16.),
            )
            .child(
                IconButton::new(freya_icons::lucide::x(), c.on_primary_container, |_| {
                    verification::dismiss_prompt()
                })
                .size(36., 18.)
                .tooltip("Dismiss"),
            )
            .into_element()
    }
}
