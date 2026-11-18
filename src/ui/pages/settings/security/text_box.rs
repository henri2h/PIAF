use freya::prelude::*;

use crate::ui::components::SearchField;
use crate::utils::use_app_colors;

/// A filled one-line text field. On Android the keyboard types through the
/// IME bridge ([`SearchField`]: suggestions, swipe typing, paste); desktop
/// uses an `Input`.
#[derive(PartialEq)]
pub(super) struct TextBox {
    pub value: State<String>,
    pub placeholder: &'static str,
    pub auto_focus: bool,
    /// Enter / the keyboard's action key.
    pub on_submit: EventHandler<String>,
}

impl Component for TextBox {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let dismiss = use_state(|| false);
        let field = if cfg!(target_os = "android") {
            rect()
                .horizontal()
                .width(Size::fill())
                .height(Size::px(48.))
                .content(Content::Flex)
                .cross_align(Alignment::Center)
                .child(SearchField {
                    value: self.value,
                    placeholder: self.placeholder,
                    on_submit: self.on_submit.clone(),
                    dismiss,
                    auto_focus: self.auto_focus,
                    font_size: 16.,
                })
                .into_element()
        } else {
            let on_submit = self.on_submit.clone();
            Input::new(self.value)
                .flat()
                .width(Size::fill())
                .placeholder(self.placeholder)
                .auto_focus(self.auto_focus)
                .on_submit(move |text: String| on_submit.call(text))
                .into_element()
        };
        rect()
            .width(Size::fill())
            .corner_radius(12.)
            .background(c.surface_container_high)
            .padding(Gaps::new(0., 4., 0., 12.))
            .child(field)
    }
}
