use freya::prelude::*;
use freya_icons::lucide;

use crate::ui::components::{ListItem, TopAppBar, confirm_dialog};
use crate::utils::account::{self, ThreePid};
use crate::utils::recovery::Failure;
use crate::utils::{on_tokio, use_app_colors};

mod add_email;
mod change_password;
mod deactivate;

use add_email::AddEmailDialog;
use change_password::ChangePasswordDialog;
use deactivate::DeactivateDialog;

#[derive(Clone, PartialEq)]
enum Open {
    Password,
    AddEmail,
    Remove(ThreePid),
    Deactivate,
}

/// Password, email addresses and phone numbers, deactivation. Name and
/// avatar are on the Profile page.
#[derive(PartialEq)]
pub struct SettingsAccount {}

impl Component for SettingsAccount {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let mut open: State<Option<Open>> = use_state(|| None);
        let mut threepids: State<Option<Result<Vec<ThreePid>, Failure>>> = use_state(|| None);
        let mut notice: State<Option<(String, bool)>> = use_state(|| None);
        crate::app::navigation::use_back_handler(move |back| {
            let mut open = open;
            if open.peek().is_none() {
                return false;
            }
            if back == crate::app::navigation::Back::Handle {
                open.set(None);
            }
            true
        });

        let scope = current_scope_id();
        let load = move || {
            spawn_in_scope(
                async move {
                    if let Some(list) = on_tokio(account::threepids()).await {
                        threepids.set(Some(list));
                    }
                },
                scope,
            );
        };
        use_hook(load);

        let remove = move |threepid: ThreePid| {
            spawn_in_scope(
                async move {
                    match on_tokio(account::remove_threepid(threepid))
                        .await
                        .unwrap_or_else(|| Err(Failure::Other("interrupted".into())))
                    {
                        Ok(()) => notice.set(Some(("Removed.".into(), false))),
                        Err(e) => notice.set(Some((e.message(), true))),
                    }
                    load();
                },
                scope,
            );
        };

        let mut content = rect()
            .vertical()
            .width(Size::fill())
            .padding(Gaps::new(8., 0., 8., 0.))
            .child(super::section_label("Sign-in", c))
            .child(
                ListItem::new("Change password")
                    .icon(lucide::key_round(), c.on_surface_variant)
                    .chevron()
                    .on_press(move |_| open.set(Some(Open::Password))),
            )
            .child(super::section_label("Email addresses & phone numbers", c))
            .child(super::note(
                "Used to reset your password, and to let people who know them find you.",
                c.on_surface_variant,
            ));

        match threepids.read().clone() {
            None => {}
            Some(Err(e)) => content = content.child(super::note(e.message(), c.error)),
            Some(Ok(list)) => {
                content = content.children(list.into_iter().map(|t| {
                    let icon = if t.is_email {
                        lucide::mail()
                    } else {
                        lucide::phone()
                    };
                    let target = t.clone();
                    ListItem::new(t.address.clone())
                        .icon(icon, c.on_surface_variant)
                        .trailing(
                            crate::ui::components::IconButton::new(
                                lucide::trash_2(),
                                c.on_surface_variant,
                                move |_| open.set(Some(Open::Remove(target.clone()))),
                            )
                            .tooltip("Remove"),
                        )
                        .into_element()
                }));
            }
        }
        content = content.child(
            ListItem::new("Add email address")
                .icon(lucide::plus(), c.primary)
                .on_press(move |_| open.set(Some(Open::AddEmail))),
        );
        if let Some((text, is_error)) = notice.read().clone() {
            content = content.child(super::note(
                text,
                if is_error {
                    c.error
                } else {
                    c.on_surface_variant
                },
            ));
        }
        content = content.child(super::section_label("Danger zone", c)).child(
            ListItem::new("Deactivate account")
                .icon(lucide::user_x(), c.error)
                .supporting("Close this account for good")
                .destructive()
                .on_press(move |_| open.set(Some(Open::Deactivate))),
        );

        let close = EventHandler::new(move |_| open.set(None));
        let dialog: Option<Element> = open.read().clone().map(|o| match o {
            Open::Password => ChangePasswordDialog {
                on_close: close.clone(),
                on_done: EventHandler::new(move |_| {
                    open.set(None);
                    notice.set(Some(("Password changed.".into(), false)));
                }),
            }
            .into_element(),
            Open::AddEmail => AddEmailDialog {
                on_close: close.clone(),
                on_done: EventHandler::new(move |_| {
                    open.set(None);
                    notice.set(Some(("Email address added.".into(), false)));
                    load();
                }),
            }
            .into_element(),
            Open::Remove(t) => {
                let remove = remove;
                confirm_dialog(
                    "Remove this address?",
                    format!(
                        "{} will no longer be linked to your account. You won't be able to reset your password with it.",
                        t.address
                    ),
                    "Remove",
                    move || open.set(None),
                    move || {
                        open.set(None);
                        remove(t.clone());
                    },
                )
                .into_element()
            }
            Open::Deactivate => DeactivateDialog {
                on_close: close.clone(),
            }
            .into_element(),
        });

        rect()
            .expanded()
            .vertical()
            .content(Content::Flex)
            .background(c.surface)
            .child(TopAppBar::new("Account"))
            .child(
                ScrollView::new()
                    .width(Size::fill())
                    .height(Size::flex(1.0))
                    .child(content),
            )
            .maybe_child(dialog)
    }
}
