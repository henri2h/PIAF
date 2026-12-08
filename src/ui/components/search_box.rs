use freya::prelude::*;

use super::{TextBox, TextKind};

/// A search box inside a page (filtering a list): a `TextBox` with the
/// search icon (on Android typed through the IME bridge).
#[derive(PartialEq)]
pub struct SearchBox {
    pub value: State<String>,
    pub placeholder: &'static str,
    pub auto_focus: bool,
}

impl Component for SearchBox {
    fn render(&self) -> impl IntoElement {
        TextBox {
            value: self.value,
            placeholder: self.placeholder,
            kind: TextKind::Plain,
            auto_focus: self.auto_focus,
            icon: Some(freya_icons::lucide::search()),
            on_submit: None,
        }
    }
}
