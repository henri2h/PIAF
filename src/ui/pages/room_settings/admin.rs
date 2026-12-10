//! Room info's "Settings" section, for members allowed to change any of it:
//! who can join, who reads the history, encryption, the address (and the
//! directory listing), and the role each action needs. Each row opens a
//! sheet; changes are sent at once and the section reloads.

use freya::prelude::*;

use crate::ui::components::{
    ListItem, TextBox, TextKind, adaptive_sheet, confirm_dialog, primary_button,
};
use crate::ui::pages::settings::SwitchRow;
use crate::utils::const_values::AppColors;
use crate::utils::room_admin::{
    self, ADMIN, Access, Admin, History, MEMBER, MODERATOR, Permission, role_label,
};
use crate::utils::{on_tokio, use_app_colors};

#[derive(Clone, Copy, PartialEq)]
enum Sheet {
    Access,
    History,
    Address,
    Permissions,
    Permission(Permission),
    Encrypt,
}

#[derive(PartialEq)]
pub(super) struct AdminSection {
    pub room_id: String,
    /// As loaded with the page; the section reloads itself after a change.
    pub loaded: Admin,
}

impl Component for AdminSection {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let initial = self.loaded.clone();
        let mut admin = use_state(move || Some(initial));
        let mut sheet = use_state(|| None::<Sheet>);
        let mut busy = use_state(|| false);
        let mut error = use_state(|| None::<String>);
        let alias_input = use_state(String::new);
        // Bumped after each change: reloads the settings.
        let mut reload = use_state(|| 0u32);
        // Tasks outlive the sheet that started them.
        let scope = use_hook(current_scope_id);

        let room_id = self.room_id.clone();
        use_side_effect_with_deps(&*reload.read(), move |&n| {
            // The page loaded the rest; the directory listing asks the server.
            let loaded = (n > 0).then(|| on_tokio(room_admin::load(room_id.clone())));
            let listed = on_tokio(room_admin::in_directory(room_id.clone()));
            spawn(async move {
                if let Some(loaded) = loaded
                    && let Some(Ok(loaded)) = loaded.await
                {
                    admin.set(Some(loaded));
                }
                if let Some(Ok(listed)) = listed.await
                    && let Some(a) = admin.write().as_mut()
                {
                    a.in_directory = Some(listed);
                }
            });
        });

        let Some(a) = admin.read().clone() else {
            return rect().into_element();
        };
        if !a.can_any_setting() {
            return rect().into_element();
        }

        // Runs a change, closes the sheet, reloads; errors show in the section.
        let run = move |change: std::pin::Pin<
            Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send>,
        >| {
            if *busy.peek() {
                return;
            }
            busy.set(true);
            error.set(None);
            let done = on_tokio(change);
            spawn_in_scope(
                async move {
                    let result = done.await;
                    busy.set(false);
                    sheet.set(None);
                    match result {
                        Some(Ok(())) => *reload.write() += 1,
                        Some(Err(e)) => error.set(Some(format!("Couldn't change it: {e}"))),
                        None => {}
                    }
                },
                scope,
            );
        };

        let room_id = self.room_id.clone();
        let access = a.access.unwrap_or(Access::Invite);
        let history = a.history.unwrap_or(History::Members);
        let mut rows: Vec<Element> = Vec::new();
        rows.push(row(
            freya_icons::lucide::door_open(),
            "Who can join",
            access.label().to_string(),
            a.can_access && access != Access::Space,
            move || sheet.set(Some(Sheet::Access)),
            c,
        ));
        rows.push(row(
            freya_icons::lucide::history(),
            "Who can read the history",
            history.label().to_string(),
            a.can_history,
            move || sheet.set(Some(Sheet::History)),
            c,
        ));
        rows.push(row(
            if a.encrypted {
                freya_icons::lucide::lock()
            } else {
                freya_icons::lucide::lock_open()
            },
            "Encryption",
            if a.encrypted {
                "On: messages are end-to-end encrypted".to_string()
            } else {
                "Off".to_string()
            },
            a.can_encrypt && !a.encrypted,
            move || sheet.set(Some(Sheet::Encrypt)),
            c,
        ));
        let mut alias_text = alias_input;
        let current_alias = a.alias.clone();
        rows.push(row(
            freya_icons::lucide::at_sign(),
            "Address",
            match (&a.alias, a.in_directory == Some(true)) {
                (Some(alias), true) => format!("{alias} · in the room directory"),
                (Some(alias), false) => alias.clone(),
                (None, true) => "None · in the room directory".to_string(),
                (None, false) => "None".to_string(),
            },
            a.can_alias,
            move || {
                alias_text.set(current_alias.clone().unwrap_or_default());
                sheet.set(Some(Sheet::Address));
            },
            c,
        ));
        rows.push(row(
            freya_icons::lucide::shield(),
            "Permissions",
            "Who can invite, remove, change settings…".to_string(),
            true,
            move || sheet.set(Some(Sheet::Permissions)),
            c,
        ));

        let open = *sheet.read();
        let overlay = open.map(|open| {
            let close = move || sheet.set(None);
            match open {
                Sheet::Access => {
                    let room_id = room_id.clone();
                    let mut run = run;
                    options_sheet(
                        "Who can join",
                        Access::OFFERED
                            .iter()
                            .map(|o| (o.label().to_string(), Some(o.hint()), *o == access)),
                        move |i| {
                            run(Box::pin(room_admin::set_access(
                                room_id.clone(),
                                Access::OFFERED[i],
                            )))
                        },
                        close,
                        c,
                    )
                }
                Sheet::History => {
                    let room_id = room_id.clone();
                    let mut run = run;
                    options_sheet(
                        "Who can read the history",
                        History::ALL
                            .iter()
                            .map(|o| (o.label().to_string(), None, *o == history)),
                        move |i| {
                            run(Box::pin(room_admin::set_history(
                                room_id.clone(),
                                History::ALL[i],
                            )))
                        },
                        close,
                        c,
                    )
                }
                Sheet::Encrypt => {
                    let room_id = room_id.clone();
                    let mut run = run;
                    confirm_dialog(
                        "Turn on encryption?",
                        "Only members' devices will be able to read new messages. Encryption can't be turned off afterwards, and bridges or bots may stop working.",
                        "Turn on",
                        close,
                        move || run(Box::pin(room_admin::enable_encryption(room_id.clone()))),
                    )
                    .into_element()
                }
                Sheet::Address => {
                    let room_id = room_id.clone();
                    let mut run = run;
                    let server = crate::utils::matrix::CLIENT
                        .get()
                        .and_then(|cl| cl.user_id())
                        .map(|u| u.server_name().to_string())
                        .unwrap_or_default();
                    let listed = {
                        let room_id = room_id.clone();
                        SwitchRow::new(
                            "Listed in the room directory",
                            a.in_directory == Some(true),
                            move |on| {
                                run(Box::pin(room_admin::set_in_directory(room_id.clone(), on)));
                            },
                        )
                        .supporting("People on the server can find it in the public room list.")
                    };
                    let save = move || {
                        let typed = alias_input.peek().clone();
                        run(Box::pin(room_admin::set_alias(room_id.clone(), typed)))
                    };
                    let body = rect()
                        .vertical()
                        .width(Size::fill())
                        .padding(Gaps::new(0., 16., 16., 16.))
                        .spacing(12.)
                        .child(
                            label()
                                .width(Size::fill())
                                .text(format!(
                                    "People can join with #name:{server}, or share it as a link."
                                ))
                                .font_size(14.)
                                .color(c.on_surface_variant),
                        )
                        .child(TextBox {
                            value: alias_input,
                            placeholder: "#name",
                            kind: TextKind::Plain,
                            auto_focus: true,
                            icon: None,
                            on_submit: None,
                        })
                        .child(primary_button(
                            if *busy.read() { "Saving…" } else { "Save" },
                            *busy.read(),
                            save,
                            c,
                        ));
                    adaptive_sheet(
                        c,
                        Some("Address"),
                        close,
                        [body.into_element(), listed.into_element()],
                    )
                }
                Sheet::Permissions => {
                    let items = a.permissions.iter().map(|(p, level)| {
                        let p = *p;
                        let item = ListItem::new(p.label()).supporting(role_label(*level));
                        if a.can_permissions {
                            item.chevron()
                                .on_press(move |_| sheet.set(Some(Sheet::Permission(p))))
                                .into_element()
                        } else {
                            item.into_element()
                        }
                    });
                    adaptive_sheet(
                        c,
                        Some("Permissions"),
                        close,
                        [rect()
                            .vertical()
                            .width(Size::fill())
                            .padding(Gaps::new(0., 0., 12., 0.))
                            .children(items)
                            .into_element()],
                    )
                }
                Sheet::Permission(p) => {
                    let current = a
                        .permissions
                        .iter()
                        .find(|(q, _)| *q == p)
                        .map(|(_, l)| *l)
                        .unwrap_or(MEMBER);
                    const LEVELS: [i64; 3] = [MEMBER, MODERATOR, ADMIN];
                    let room_id = room_id.clone();
                    let mut run = run;
                    options_sheet(
                        p.label(),
                        LEVELS
                            .iter()
                            .map(|l| (role_label(*l), None, *l == current)),
                        move |i| {
                            run(Box::pin(room_admin::set_permission(
                                room_id.clone(),
                                p,
                                LEVELS[i],
                            )))
                        },
                        move || sheet.set(Some(Sheet::Permissions)),
                        c,
                    )
                }
            }
        });

        rect()
            .vertical()
            .width(Size::fill())
            .child(
                rect()
                    .width(Size::fill())
                    .padding(Gaps::new(16., 16., 4., 16.))
                    .child(crate::ui::components::section_label("Settings", c)),
            )
            .children(rows)
            .maybe_child(error.read().clone().map(|e| {
                rect()
                    .width(Size::fill())
                    .padding(Gaps::new(4., 16., 8., 16.))
                    .child(
                        label()
                            .width(Size::fill())
                            .text(e)
                            .font_size(14.)
                            .color(c.error),
                    )
            }))
            .maybe_child(overlay)
            .into_element()
    }
}

/// A setting: its title, current value, and a chevron when it can change.
fn row(
    icon: bytes::Bytes,
    title: &'static str,
    value: String,
    editable: bool,
    mut open: impl FnMut() + 'static,
    c: AppColors,
) -> Element {
    let item = ListItem::new(title)
        .supporting(value)
        .icon(icon, c.on_surface_variant);
    if editable {
        item.chevron().on_press(move |_| open()).into_element()
    } else {
        item.into_element()
    }
}

/// One option per row, the current one checked; a tap picks it.
fn options_sheet<'a>(
    title: &str,
    options: impl Iterator<Item = (String, Option<&'a str>, bool)>,
    pick: impl FnMut(usize) + Clone + 'static,
    close: impl FnMut() + 'static,
    c: AppColors,
) -> Element {
    let items: Vec<Element> = options
        .enumerate()
        .map(|(i, (text, hint, selected))| {
            let mut pick = pick.clone();
            let check = SvgViewer::new(freya_icons::lucide::check())
                .color(c.primary)
                .width(Size::px(20.))
                .height(Size::px(20.));
            let mut item = ListItem::new(text);
            if let Some(hint) = hint {
                item = item.supporting(hint);
            }
            if selected {
                item = item.trailing(check);
            }
            item.on_press(move |_| {
                if !selected {
                    pick(i)
                }
            })
            .into_element()
        })
        .collect();
    adaptive_sheet(
        c,
        Some(title),
        close,
        [rect()
            .vertical()
            .width(Size::fill())
            .padding(Gaps::new(0., 0., 12., 0.))
            .children(items)
            .into_element()],
    )
}
