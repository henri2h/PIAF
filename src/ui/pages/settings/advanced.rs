use freya::prelude::*;
use freya_icons::lucide;

use super::switch_row::SwitchRow;
use crate::ui::components::{ListItem, TopAppBar};
use crate::utils::prefs::SHOW_HIDDEN_EVENTS;
use crate::utils::use_app_colors;

/// Developer options and identifiers.
#[derive(PartialEq)]
pub struct SettingsAdvanced {}

impl Component for SettingsAdvanced {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        // What was copied last ("Copied" under it).
        let mut copied: State<Option<&'static str>> = use_state(|| None);
        let client = crate::utils::matrix::CLIENT.get();
        let user_id = client
            .and_then(|c| c.user_id())
            .map(|u| u.to_string())
            .unwrap_or_default();
        let device_id = client
            .and_then(|c| c.device_id())
            .map(|d| d.to_string())
            .unwrap_or_default();
        let last_copied = *copied.read();

        let copy_row = |title: &'static str, value: String, icon: bytes::Bytes| {
            let to_copy = value.clone();
            ListItem::new(title)
                .icon(icon, c.on_surface_variant)
                .supporting(if last_copied == Some(title) {
                    "Copied to clipboard".to_string()
                } else {
                    value
                })
                .trailing(
                    SvgViewer::new(lucide::copy())
                        .color(c.on_surface_variant)
                        .width(Size::px(18.))
                        .height(Size::px(18.)),
                )
                .on_press(move |_| {
                    Clipboard::set_text_deferred(to_copy.clone());
                    copied.set(Some(title));
                })
                .into_element()
        };

        rect()
            .expanded()
            .vertical()
            .content(Content::Flex)
            .background(c.surface)
            .child(TopAppBar::new("Advanced"))
            .child(
                ScrollView::new()
                    .width(Size::fill())
                    .height(Size::flex(1.0))
                    .child(
                        rect()
                            .vertical()
                            .width(Size::fill())
                            .padding(Gaps::new(8., 0., 8., 0.))
                            .child(super::section_label("Timeline", c))
                            .child(
                                SwitchRow::pref("Show hidden events", &SHOW_HIDDEN_EVENTS)
                                    .supporting("Name, avatar and room setting changes"),
                            )
                            .child(super::section_label("This session", c))
                            .child(copy_row("User ID", user_id, lucide::at_sign()))
                            .child(copy_row("Device ID", device_id, lucide::smartphone())),
                    ),
            )
    }
}
