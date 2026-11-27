use freya::prelude::*;

use crate::ui::components::{Dialog, dialog_button};
use crate::utils::use_app_colors;

/// Asks for the account password when the server wants it confirmed
/// (user-interactive auth). `error`: the last try was refused.
#[derive(PartialEq)]
pub(super) struct PasswordDialog {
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
            .child(
                label()
                    .width(Size::fill())
                    .text(self.message)
                    .font_size(14.)
                    .color(c.on_surface_variant),
            )
            .child(
                rect()
                    .width(Size::fill())
                    .corner_radius(12.)
                    .background(c.surface_container_high)
                    .padding(Gaps::new(0., 4., 0., 12.))
                    .child(
                        Input::new(password)
                            .flat()
                            .width(Size::fill())
                            .placeholder("Password")
                            .mode(InputMode::Hidden('•'))
                            .auto_focus(true)
                            .on_submit(move |_: String| submit_enter()),
                    ),
            )
            .maybe_child(self.error.clone().map(|error| {
                label()
                    .width(Size::fill())
                    .text(error)
                    .font_size(13.)
                    .color(c.error)
            }))
            .child(
                rect()
                    .horizontal()
                    .width(Size::fill())
                    .main_align(Alignment::End)
                    .spacing(8.)
                    .child(dialog_button(
                        "Cancel",
                        None,
                        c.primary,
                        self.on_cancel.clone(),
                    ))
                    .child(dialog_button(
                        "Continue",
                        Some(c.primary),
                        c.on_primary,
                        EventHandler::new(move |_| submit_press()),
                    )),
            )
    }
}
