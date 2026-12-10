use freya::prelude::*;

use crate::ui::components::{Dialog, TextBox, TextKind, dialog_actions, dialog_error, dialog_text};
use crate::utils::const_values::AppColors;
use crate::utils::use_app_colors;

/// A filled field whose text shows as dots (passwords).
pub(in crate::ui::pages::settings) fn secret_field(
    value: State<String>,
    placeholder: &'static str,
    auto_focus: bool,
    mut on_submit: impl FnMut() + 'static,
    _c: AppColors,
) -> Element {
    TextBox {
        value,
        placeholder,
        kind: TextKind::Secret,
        auto_focus,
        icon: None,
        on_submit: Some(EventHandler::new(move |_: String| on_submit())),
    }
    .into_element()
}

/// Asks for the account password when the server wants it confirmed
/// (user-interactive auth). `error`: the last try was refused.
#[derive(PartialEq)]
pub(in crate::ui::pages::settings) struct PasswordDialog {
    pub message: &'static str,
    pub error: Option<String>,
    pub on_cancel: EventHandler<()>,
    pub on_submit: EventHandler<String>,
}

impl Component for PasswordDialog {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let password = use_state(String::new);
        let on_cancel = self.on_cancel.clone();
        let submit = {
            let on_submit = self.on_submit.clone();
            move || {
                let value = password.read().clone();
                if !value.is_empty() {
                    on_submit.call(value);
                }
            }
        };
        let submit_enter = submit.clone();
        let submit_press = submit;
        Dialog::new(move |_| on_cancel.call(()))
            .title("Confirm it's you")
            .child(dialog_text(self.message, c))
            .child(secret_field(password, "Password", true, submit_enter, c))
            .maybe_child(self.error.clone().map(|e| dialog_error(e, c)))
            .child(dialog_actions(
                self.on_cancel.clone(),
                "Continue",
                c.primary,
                EventHandler::new(move |_| submit_press()),
                c,
            ))
    }
}
