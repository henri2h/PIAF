use freya::prelude::*;

use crate::ui::components::{Dialog, dialog_button};
use crate::ui::pages::settings::security::password_dialog::secret_field;
use crate::utils::recovery::Failure;
use crate::utils::{account, on_tokio, use_app_colors};

/// Current password, new one twice. `on_done` after a change.
#[derive(PartialEq)]
pub(super) struct ChangePasswordDialog {
    pub on_close: EventHandler<()>,
    pub on_done: EventHandler<()>,
}

impl Component for ChangePasswordDialog {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let current = use_state(String::new);
        let new = use_state(String::new);
        let confirm = use_state(String::new);
        let mut busy = use_state(|| false);
        let mut error: State<Option<String>> = use_state(|| None);

        let on_done = self.on_done.clone();
        let submit = move || {
            if *busy.peek() {
                return;
            }
            let (cur, n, conf) = (
                current.peek().clone(),
                new.peek().clone(),
                confirm.peek().clone(),
            );
            if cur.is_empty() {
                error.set(Some("Enter your current password".into()));
                return;
            }
            if let Err(e) = account::check_new_password(&n, &conf) {
                error.set(Some(e));
                return;
            }
            busy.set(true);
            error.set(None);
            let on_done = on_done.clone();
            spawn(async move {
                let result = on_tokio(account::change_password(cur, n))
                    .await
                    .unwrap_or_else(|| Err(Failure::Other("interrupted".into())));
                busy.set(false);
                match result {
                    Ok(()) => on_done.call(()),
                    Err(e) => error.set(Some(e.message())),
                }
            });
        };
        let (s1, s2, s3, mut s4) = (submit.clone(), submit.clone(), submit.clone(), submit);
        let on_close = self.on_close.clone();
        let is_busy = *busy.read();

        Dialog::new(move |_| on_close.call(()))
            .title("Change password")
            .child(secret_field(current, "Current password", true, s1, c))
            .child(secret_field(new, "New password", false, s2, c))
            .child(secret_field(confirm, "Confirm new password", false, s3, c))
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
                        if is_busy { "Changing…" } else { "Change" },
                        Some(c.primary),
                        c.on_primary,
                        EventHandler::new(move |_| s4()),
                    )),
            )
    }
}
