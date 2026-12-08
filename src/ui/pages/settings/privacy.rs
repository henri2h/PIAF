use freya::prelude::*;

use super::switch_row::SwitchRow;
use crate::ui::components::{PersonRow, TopAppBar, dialog_button};
use crate::utils::avatars::AvatarSource;
use crate::utils::prefs::{SEND_READ_RECEIPTS, SEND_TYPING};
use crate::utils::{account, bridge_watch, on_tokio, use_app_colors};

/// Read receipts, typing notices, ignored users.
#[derive(PartialEq)]
pub struct SettingsPrivacy {}

impl Component for SettingsPrivacy {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let mut ignored: State<Option<Vec<String>>> = use_state(|| None);
        let mut error: State<Option<String>> = use_state(|| None);
        let scope = current_scope_id();
        let load = move || {
            spawn_in_scope(
                async move {
                    if let Some(list) = on_tokio(account::ignored_users()).await {
                        ignored.set(Some(list));
                    }
                },
                scope,
            );
        };
        use_hook(move || {
            load();
            bridge_watch(&account::changes(), move |_| load());
        });

        let unignore = move |user_id: String| {
            error.set(None);
            spawn_in_scope(
                async move {
                    let result = on_tokio(account::set_ignored(user_id, false)).await;
                    if let Some(Err(e)) = result {
                        error.set(Some(e.message()));
                    }
                },
                scope,
            );
        };

        let list = ignored.read().clone();
        let ignored_section: Vec<Element> = match list {
            None => vec![],
            Some(list) if list.is_empty() => vec![
                super::note("You aren't ignoring anyone. To ignore someone, open their profile from a chat.", c.on_surface_variant)
                    .into_element(),
            ],
            Some(list) => list
                .into_iter()
                .map(|user_id| {
                    let name = user_id
                        .trim_start_matches('@')
                        .split(':')
                        .next()
                        .unwrap_or(&user_id)
                        .to_string();
                    let id = user_id.clone();
                    let mut unignore = unignore;
                    PersonRow::new(
                        user_id.clone(),
                        name,
                        Some(AvatarSource::User(user_id.clone())),
                    )
                    .trailing(dialog_button(
                        "Unignore",
                        None,
                        c.primary,
                        EventHandler::new(move |_| unignore(id.clone())),
                    ))
                    .into_element()
                })
                .collect(),
        };

        rect()
            .expanded()
            .vertical()
            .content(Content::Flex)
            .background(c.surface)
            .child(TopAppBar::new("Privacy"))
            .child(
                ScrollView::new()
                    .width(Size::fill())
                    .height(Size::flex(1.0))
                    .child(
                        rect()
                            .vertical()
                            .width(Size::fill())
                            .padding(Gaps::new(8., 0., 8., 0.))
                            .child(super::section_label("Activity", c))
                            .child(
                                SwitchRow::pref("Send read receipts", &SEND_READ_RECEIPTS)
                                    .supporting("Off: others don't see what you've read"),
                            )
                            .child(
                                SwitchRow::pref("Send typing notifications", &SEND_TYPING)
                                    .supporting("Others see when you're typing"),
                            )
                            .child(super::section_label("Ignored users", c))
                            .child(super::note(
                                "You don't see their messages or invites. They aren't told.",
                                c.on_surface_variant,
                            ))
                            .children(ignored_section)
                            .maybe_child(error.read().clone().map(|e| super::note(e, c.error))),
                    ),
            )
    }
}
