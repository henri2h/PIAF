use freya::prelude::*;

use super::switch_row::SwitchRow;
use crate::ui::components::{Chip, IconButton, ListItem, TextBox, loading_state};
use crate::utils::const_values::AppColors;
use crate::utils::on_tokio;
use crate::utils::push_rules::{self, Change, DefaultMode, PushSettings};
use crate::utils::use_app_colors;

/// The account's notification rules (on the server: every device follows
/// them): on / off, what chats notify for, mentions, keywords.
#[derive(PartialEq)]
pub(super) struct NotificationRules {}

impl Component for NotificationRules {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let mut settings: State<Option<Option<PushSettings>>> = use_state(|| None);
        let mut error: State<Option<String>> = use_state(|| None);
        let keyword = use_state(String::new);

        let scope = current_scope_id();
        let load = move || {
            spawn_in_scope(
                async move {
                    let loaded = on_tokio(push_rules::load()).await.flatten();
                    settings.set(Some(loaded));
                },
                scope,
            );
        };
        use_hook(load);

        // Shown at once, saved on the server; a failure reloads what it has.
        let mut apply = move |change: Change| {
            error.set(None);
            {
                let mut s = settings.write();
                if let Some(Some(s)) = s.as_mut() {
                    match &change {
                        Change::Enabled(on) => s.enabled = *on,
                        Change::Direct(m) => s.direct = *m,
                        Change::Groups(m) => s.groups = *m,
                        Change::Mentions(on) => s.mentions = *on,
                        Change::RoomMentions(on) => s.room_mentions = *on,
                        Change::Invites(on) => s.invites = *on,
                        Change::AddKeyword(k) => {
                            let k = k.trim().to_string();
                            if !k.is_empty() && !s.keywords.contains(&k) {
                                s.keywords.push(k);
                            }
                        }
                        Change::RemoveKeyword(k) => s.keywords.retain(|x| x != k),
                    }
                }
            }
            spawn_in_scope(
                async move {
                    let result = on_tokio(push_rules::apply(change))
                        .await
                        .unwrap_or_else(|| Err("Couldn't save the notification setting".into()));
                    if let Err(e) = result {
                        error.set(Some(e));
                        load();
                    }
                },
                scope,
            );
        };

        let current = settings.read().clone();
        let Some(loaded) = current else {
            return rect()
                .width(Size::fill())
                .height(Size::px(120.))
                .child(loading_state(None, c))
                .into_element();
        };
        let Some(s) = loaded else {
            return super::note("Couldn't load your notification settings.", c.error)
                .into_element();
        };

        let mut col = rect().vertical().width(Size::fill()).child(
            SwitchRow::new("Enable notifications", s.enabled, move |on| {
                apply(Change::Enabled(on))
            })
            .supporting("For this account, on every device"),
        );
        if let Some(e) = error.read().clone() {
            col = col.child(super::note(e, c.error));
        }
        if !s.enabled {
            return col.into_element();
        }

        let mut add_keyword = move || {
            let text = keyword.read().trim().to_string();
            if !text.is_empty() {
                let mut keyword = keyword;
                keyword.set(String::new());
                apply(Change::AddKeyword(text));
            }
        };

        col.child(super::section_label("Notify me for", c))
            .child(mode_row(
                "Direct chats",
                s.direct,
                move |m| apply(Change::Direct(m)),
                c,
            ))
            .child(mode_row(
                "Group chats",
                s.groups,
                move |m| apply(Change::Groups(m)),
                c,
            ))
            .child(super::section_label("Mentions", c))
            .child(
                SwitchRow::new("Mentions of me", s.mentions, move |on| {
                    apply(Change::Mentions(on))
                })
                .supporting("My name or @mention, in any chat"),
            )
            .child(
                SwitchRow::new("@room", s.room_mentions, move |on| {
                    apply(Change::RoomMentions(on))
                })
                .supporting("Mentions of everyone in a room"),
            )
            .child(SwitchRow::new("Invitations", s.invites, move |on| {
                apply(Change::Invites(on))
            }))
            .child(super::section_label("Keywords", c))
            .child(super::note(
                "Notify me when a message contains one of these words, in any chat.",
                c.on_surface_variant,
            ))
            .children(s.keywords.iter().map(|k| {
                let k = k.clone();
                ListItem::new(k.clone())
                    .icon(freya_icons::lucide::tag(), c.on_surface_variant)
                    .trailing(
                        IconButton::new(
                            freya_icons::lucide::x(),
                            c.on_surface_variant,
                            move |_| apply(Change::RemoveKeyword(k.clone())),
                        )
                        .tooltip("Remove"),
                    )
                    .into_element()
            }))
            .child(
                rect()
                    .horizontal()
                    .width(Size::fill())
                    .content(Content::Flex)
                    .cross_align(Alignment::Center)
                    .padding(Gaps::new(4., 16., 8., 16.))
                    .spacing(8.)
                    .child(rect().width(Size::flex(1.)).child(TextBox {
                        value: keyword,
                        placeholder: "Add a keyword",
                        kind: Default::default(),
                        auto_focus: false,
                        icon: None,
                        on_submit: Some(EventHandler::new(move |_: String| add_keyword())),
                    }))
                    .child(
                        IconButton::new(freya_icons::lucide::plus(), c.primary, move |_| {
                            add_keyword()
                        })
                        .tooltip("Add"),
                    ),
            )
            .into_element()
    }
}

/// A kind of chat and what it notifies for, as two chips.
fn mode_row(
    title: &'static str,
    current: DefaultMode,
    on_pick: impl FnMut(DefaultMode) + Clone + 'static,
    c: AppColors,
) -> Element {
    let chip = |text: &'static str, mode: DefaultMode| {
        let mut on_pick = on_pick.clone();
        Chip::new(text, current == mode, move |_| {
            if current != mode {
                on_pick(mode)
            }
        })
        .width(Size::flex(1.))
        .height(32.)
        .into_element()
    };
    rect()
        .vertical()
        .width(Size::fill())
        .padding(Gaps::new(8., 16., 8., 16.))
        .spacing(8.)
        .child(label().text(title).font_size(15.).color(c.on_surface))
        .child(
            rect()
                .horizontal()
                .width(Size::fill())
                .content(Content::flex())
                .spacing(8.)
                .child(chip("All messages", DefaultMode::All))
                .child(chip("Mentions & keywords", DefaultMode::Mentions)),
        )
        .into_element()
}
