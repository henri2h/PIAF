use freya::prelude::*;

use crate::ui::components::{Dialog, ListItem, dialog_button};
use crate::ui::pages::settings::security::password_dialog::secret_field;
use crate::utils::recovery::Failure;
use crate::utils::{account, on_tokio, use_app_colors};

/// Deactivates the account for good, after the password. The app restarts
/// signed out of it.
#[derive(PartialEq)]
pub(super) struct DeactivateDialog {
    pub on_close: EventHandler<()>,
}

impl Component for DeactivateDialog {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let password = use_state(String::new);
        let erase = use_state(|| false);
        let mut busy = use_state(|| false);
        let mut error: State<Option<String>> = use_state(|| None);

        let submit = move || {
            if *busy.peek() {
                return;
            }
            let pw = password.peek().clone();
            if pw.is_empty() {
                error.set(Some("Enter your password".into()));
                return;
            }
            let erase = *erase.peek();
            busy.set(true);
            error.set(None);
            spawn(async move {
                // Restarts from tokio: nothing here depends on the dialog.
                let result: Result<(), Failure> = on_tokio(async move {
                    account::deactivate(pw, erase).await?;
                    crate::app::restart::restart()
                })
                .await
                .unwrap_or_else(|| Err(Failure::Other("interrupted".into())));
                busy.set(false);
                if let Err(e) = result {
                    error.set(Some(e.message()));
                }
            });
        };
        let (s1, mut s2) = (submit.clone(), submit);
        let on_close = self.on_close.clone();
        let is_busy = *busy.read();

        Dialog::new(move |_| on_close.call(()))
            .title("Deactivate account?")
            .child(
                label()
                    .width(Size::fill())
                    .text(
                        "This can't be undone. You won't be able to sign in again, \
                         your user ID can't be reused, and you'll leave every room. \
                         Encrypted messages you can't read elsewhere are lost.",
                    )
                    .font_size(14.)
                    .color(c.on_surface_variant),
            )
            .child(
                ListItem::new("Erase my messages")
                    .supporting("Ask the server to hide them from people who join later")
                    .trailing(Switch::new(erase)),
            )
            .child(secret_field(password, "Password", false, s1, c))
            .maybe_child(error.read().clone().map(|e| {
                label()
                    .width(Size::fill())
                    .text(e)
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
                        self.on_close.clone(),
                    ))
                    .child(dialog_button(
                        if is_busy {
                            "Deactivating…"
                        } else {
                            "Deactivate"
                        },
                        Some(c.error),
                        c.on_primary,
                        EventHandler::new(move |_| s2()),
                    )),
            )
    }
}
