use freya::prelude::*;

use crate::ui::components::{Dialog, TextBox, dialog_button};
use crate::ui::pages::settings::security::password_dialog::secret_field;
use crate::utils::account::{self, PendingEmail};
use crate::utils::recovery::Failure;
use crate::utils::{on_tokio, use_app_colors};

#[derive(Clone, PartialEq)]
enum Step {
    Address,
    /// The link was sent; Continue once it's opened.
    Sent(PendingEmail),
    /// The server wants the password to add it.
    Password(PendingEmail),
}

/// Adds an email address: the server mails a link, the user opens it, then
/// continues here. `on_done` once it's on the account.
#[derive(PartialEq)]
pub(super) struct AddEmailDialog {
    pub on_close: EventHandler<()>,
    pub on_done: EventHandler<()>,
}

impl Component for AddEmailDialog {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let email = use_state(String::new);
        let password = use_state(String::new);
        let mut step = use_state(|| Step::Address);
        let mut busy = use_state(|| false);
        let mut error: State<Option<String>> = use_state(|| None);

        let on_done = self.on_done.clone();
        let next = move || {
            if *busy.peek() {
                return;
            }
            let current = step.peek().clone();
            busy.set(true);
            error.set(None);
            let on_done = on_done.clone();
            spawn(async move {
                let interrupted = || Failure::Other("interrupted".into());
                match current {
                    Step::Address => {
                        let address = email.peek().clone();
                        match on_tokio(account::request_email(address))
                            .await
                            .unwrap_or_else(|| Err(interrupted()))
                        {
                            Ok(pending) => step.set(Step::Sent(pending)),
                            Err(e) => error.set(Some(e.message())),
                        }
                    }
                    Step::Sent(pending) | Step::Password(pending) => {
                        let pw = Some(password.peek().clone()).filter(|p| !p.is_empty());
                        match on_tokio(account::finish_email(pending.clone(), pw))
                            .await
                            .unwrap_or_else(|| Err(interrupted()))
                        {
                            Ok(()) => on_done.call(()),
                            Err(Failure::NeedsPassword) => step.set(Step::Password(pending)),
                            Err(e) => error.set(Some(e.message())),
                        }
                    }
                }
                busy.set(false);
            });
        };
        let (mut n1, mut n2) = (next.clone(), next);
        let on_close = self.on_close.clone();
        let is_busy = *busy.read();
        let current = step.read().clone();

        let (message, field, action) = match &current {
            Step::Address => (
                "We'll send a link to this address. Open it to confirm the address is yours."
                    .to_string(),
                Some(
                    TextBox {
                        value: email,
                        placeholder: "Email address",
                        kind: Default::default(),
                        auto_focus: true,
                        icon: None,
                        on_submit: Some(EventHandler::new(move |_: String| n1())),
                    }
                    .into_element(),
                ),
                if is_busy { "Sending…" } else { "Send link" },
            ),
            Step::Sent(p) => (
                format!(
                    "We sent a link to {}. Open it, then come back and continue.",
                    p.email
                ),
                None,
                if is_busy { "Checking…" } else { "Continue" },
            ),
            Step::Password(_) => (
                "Enter your account password to add the address.".to_string(),
                Some(secret_field(password, "Password", true, n1, c)),
                if is_busy { "Adding…" } else { "Add" },
            ),
        };

        Dialog::new(move |_| on_close.call(()))
            .title("Add email address")
            .child(
                label()
                    .width(Size::fill())
                    .text(message)
                    .font_size(14.)
                    .color(c.on_surface_variant),
            )
            .maybe_child(field)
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
                        action,
                        Some(c.primary),
                        c.on_primary,
                        EventHandler::new(move |_| n2()),
                    )),
            )
    }
}
