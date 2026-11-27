use freya::prelude::*;

use super::SearchField;
use crate::utils::use_app_colors;

/// A filled one-line text field (forms; with the search icon, `SearchBox`).
/// On Android the keyboard types through the IME bridge (suggestions,
/// accents, swipe typing), which a plain `Input` doesn't get; its action key
/// closes the keyboard.
#[derive(PartialEq)]
pub struct TextBox {
    pub value: State<String>,
    pub placeholder: &'static str,
    pub auto_focus: bool,
    /// Before the text.
    pub icon: Option<Bytes>,
    /// Enter / the keyboard's action key; without it the key closes the keyboard.
    pub on_submit: Option<EventHandler<String>>,
}

impl Component for TextBox {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let dismiss = use_state(|| false);
        let icon = self.icon.clone().map(|icon| {
            SvgViewer::new(icon)
                .color(c.on_surface_variant)
                .width(Size::px(15.))
                .height(Size::px(15.))
        });
        if !cfg!(target_os = "android") {
            let mut input = Input::new(self.value)
                .placeholder(self.placeholder)
                .width(Size::fill())
                .auto_focus(self.auto_focus)
                .theme_colors(InputColorsThemePartial {
                    background: Some(Preference::Specific(Color::from(c.surface_container))),
                    focus_background: Some(Preference::Specific(Color::from(c.surface_container))),
                    border_fill: Some(Preference::Specific(Color::TRANSPARENT)),
                    focus_border_fill: Some(Preference::Specific(Color::from(c.primary))),
                    ..Default::default()
                })
                .theme_layout(InputLayoutThemePartial {
                    corner_radius: Some(Preference::Specific(CornerRadius::new_all(8.))),
                    padding: Some(Preference::Specific(Gaps::new(10., 12., 10., 12.))),
                });
            if let Some(icon) = icon {
                input = input.leading(icon);
            }
            if let Some(on_submit) = self.on_submit.clone() {
                input = input.on_submit(move |text: String| on_submit.call(text));
            }
            return input.into_element();
        }
        rect()
            .horizontal()
            .width(Size::fill())
            .height(Size::px(44.))
            .content(Content::Flex)
            .cross_align(Alignment::Center)
            .corner_radius(8.)
            .background(c.surface_container)
            .padding(Gaps::new(0., 2., 0., 12.))
            .spacing(10.)
            .maybe_child(icon)
            .child(SearchField {
                value: self.value,
                placeholder: self.placeholder,
                on_submit: self
                    .on_submit
                    .clone()
                    .unwrap_or_else(|| EventHandler::new(|_: String| {})),
                dismiss,
                auto_focus: self.auto_focus,
                font_size: 16.,
            })
            .into_element()
    }
}
