use freya::prelude::*;

use crate::ui::components::{Dialog, ListItem, dialog_actions, dialog_error, dialog_text};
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
        let (s1, mut s2) = (submit, submit);
        let on_close = self.on_close.clone();
        let is_busy = *busy.read();

        Dialog::new(move |_| on_close.call(()))
            .title("Deactivate account?")
            .child(dialog_text(
                "This can't be undone. You won't be able to sign in again, \
                         your user ID can't be reused, and you'll leave every room. \
                         Encrypted messages you can't read elsewhere are lost.",
                c,
            ))
            .child(
                ListItem::new("Erase my messages")
                    .supporting("Ask the server to hide them from people who join later")
                    .trailing(Switch::new(erase)),
            )
            .child(secret_field(password, "Password", false, s1, c))
            .maybe_child(error.read().clone().map(|e| dialog_error(e, c)))
            .child(dialog_actions(
                self.on_close.clone(),
                if is_busy {
                    "Deactivating…"
                } else {
                    "Deactivate"
                },
                c.error,
                EventHandler::new(move |_| s2()),
                c,
            ))
    }
}
