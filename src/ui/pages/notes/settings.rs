//! A note's settings: who has it and what each may do (owner, can edit, can
//! view), then facts about its room. Replaces the note page while open
//! (`NotePage`); back closes it.

use std::rc::Rc;
use std::time::Duration;

use freya::prelude::*;

use crate::Route;
use crate::app::navigation::{Back, push, use_back_handler};
use crate::ui::components::{
    ListItem, PersonRow, TopAppBar, adaptive_sheet, confirm_dialog, loading_state, section_label,
    slot,
};
use crate::utils::avatars::AvatarSource;
use crate::utils::const_values::AppColors;
use crate::utils::notes::settings::{self, NoteInfo, Person, Role};
use crate::utils::{format_full_timestamp, on_tokio, use_app_colors};

/// After a change, the server's echo is loaded again.
const RELOAD_AFTER: Duration = Duration::from_secs(2);

#[derive(PartialEq)]
pub(super) struct NoteSettings {
    pub room_id: String,
    /// The note's title (its first line).
    pub title: String,
    pub on_close: EventHandler<()>,
}

/// A change that asks first.
#[derive(Clone)]
enum Confirm {
    /// Can't be taken back: they would be at my level.
    Owner(Person),
    Remove(Person),
}

/// The page's states, `Copy`, for the actions.
#[derive(Clone, Copy)]
struct Page {
    info: State<Option<NoteInfo>>,
    reload: State<u32>,
    error: State<Option<String>>,
    scope: ScopeId,
}

impl Page {
    /// Shown at once, then sent; reloaded from the server's echo.
    fn set_role(mut self, room_id: String, user: String, role: Role) {
        if let Some(info) = self.info.write().as_mut()
            && let Some(person) = info.people.iter_mut().find(|p| p.user_id == user)
        {
            person.role = role;
        }
        let done = on_tokio(async move { settings::set_role(&room_id, &user, role).await });
        self.finish(done, "Couldn't change their access");
    }

    fn remove(mut self, room_id: String, user: String) {
        if let Some(info) = self.info.write().as_mut() {
            info.people.retain(|p| p.user_id != user);
        }
        let done = on_tokio(async move { settings::remove(&room_id, &user).await });
        self.finish(done, "Couldn't remove them");
    }

    fn finish(
        self,
        done: impl Future<Output = Option<anyhow::Result<()>>> + 'static,
        failed: &'static str,
    ) {
        let Page {
            mut reload,
            mut error,
            scope,
            ..
        } = self;
        spawn_in_scope(
            async move {
                match done.await {
                    Some(Ok(())) => error.set(None),
                    Some(Err(e)) => {
                        tracing::warn!("notes: {failed}: {e}");
                        error.set(Some(failed.to_string()));
                    }
                    None => error.set(Some(failed.to_string())),
                }
                timer(RELOAD_AFTER).await;
                *reload.write() += 1;
            },
            scope,
        );
    }
}

impl Component for NoteSettings {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let room_id = self.room_id.clone();
        let page = Page {
            info: use_state(|| None),
            reload: use_state(|| 0),
            error: use_state(|| None),
            scope: current_scope_id(),
        };
        let mut picked: State<Option<Person>> = use_state(|| None);
        let mut confirm: State<Option<Confirm>> = use_state(|| None);
        let mut copied = use_state(|| false);
        {
            let on_close = self.on_close.clone();
            use_back_handler(move |back| {
                if matches!(back, Back::Handle) {
                    // The sheet or dialog on top first.
                    let (mut picked, mut confirm) = (picked, confirm);
                    if picked.peek().is_some() {
                        picked.set(None);
                    } else if confirm.peek().is_some() {
                        confirm.set(None);
                    } else {
                        on_close.call(());
                    }
                }
                true
            });
        }
        {
            let room_id = room_id.clone();
            use_side_effect(move || {
                let _ = page.reload.read();
                let room_id = room_id.clone();
                let Page {
                    mut info,
                    mut error,
                    ..
                } = page;
                spawn(async move {
                    match on_tokio(async move { settings::load(&room_id).await }).await {
                        Some(Ok(loaded)) => info.set(Some(loaded)),
                        Some(Err(e)) => {
                            tracing::warn!("notes: can't load settings: {e}");
                            error.set(Some("Couldn't load the note's details".into()));
                        }
                        None => {}
                    }
                });
            });
        }

        let mut app_bar = TopAppBar::new("Note settings");
        let on_close = self.on_close.clone();
        app_bar.on_back = Some(Rc::new(move || on_close.call(())));

        let loaded = page.info.read().clone();
        let body = match loaded {
            None => loading_state(None, c).into_element(),
            Some(info) => {
                let people = info.people.iter().map(|person| {
                    let actionable = !person.roles.is_empty() || person.removable;
                    let mut subtitle = person.role.label().to_string();
                    if person.invited {
                        subtitle.push_str(" · Invited");
                    }
                    let name = if person.is_me {
                        format!("{} (you)", person.name)
                    } else {
                        person.name.clone()
                    };
                    let mut row = PersonRow::new(
                        &person.user_id,
                        name,
                        Some(AvatarSource::member(&room_id, &person.user_id)),
                    )
                    .subtitle(subtitle);
                    if actionable {
                        let person = person.clone();
                        row = row
                            .trailing(icon(freya_icons::lucide::chevron_right(), c))
                            .on_press(move |_| picked.set(Some(person.clone())));
                    }
                    rect()
                        .key(&person.user_id)
                        .width(Size::fill())
                        .child(row)
                        .into_element()
                });
                let invite = info.can_invite.then(|| {
                    let room_id = room_id.clone();
                    ListItem::new("Add people")
                        .icon(freya_icons::lucide::user_plus(), c.primary)
                        .on_press(move |_| {
                            push(Route::RoomInvite {
                                room_id: room_id.clone(),
                            })
                        })
                        .into_element()
                });
                let room_id_copy = room_id.clone();
                ScrollView::new()
                    .width(Size::fill())
                    .height(Size::fill())
                    .child(
                        rect()
                            .vertical()
                            .width(Size::fill())
                            .padding(Gaps::new(0., 0., 24., 0.))
                            .child(header(&self.title, &info, c))
                            .maybe_child(page.error.read().clone().map(|error| {
                                label()
                                    .margin(Gaps::new(0., 16., 8., 16.))
                                    .text(error)
                                    .font_size(14.)
                                    .color(c.error)
                            }))
                            .child(section("People", c))
                            .children(people)
                            .maybe_child(invite)
                            .maybe_child(
                                (info.my_role() == Some(Role::Viewer))
                                    .then(|| note("You can read this note but not change it.", c)),
                            )
                            .child(section("About", c))
                            .maybe_child(info.created.clone().map(|(ts, by)| {
                                ListItem::new("Created")
                                    .supporting(format!(
                                        "{} by {by}",
                                        format_full_timestamp(settings::created_at(ts))
                                    ))
                                    .icon(freya_icons::lucide::calendar(), c.on_surface_variant)
                            }))
                            .child(
                                ListItem::new("Encryption")
                                    .supporting(if info.encrypted {
                                        "End-to-end encrypted: only the people here can read it"
                                    } else {
                                        "Not encrypted"
                                    })
                                    .icon(
                                        if info.encrypted {
                                            freya_icons::lucide::lock()
                                        } else {
                                            freya_icons::lucide::lock_open()
                                        },
                                        c.on_surface_variant,
                                    ),
                            )
                            .maybe_child(info.version.clone().map(|version| {
                                ListItem::new("Room version")
                                    .supporting(version)
                                    .icon(freya_icons::lucide::info(), c.on_surface_variant)
                            }))
                            .child(
                                ListItem::new("Room ID")
                                    .supporting(if *copied.read() {
                                        "Copied to clipboard".to_string()
                                    } else {
                                        room_id.clone()
                                    })
                                    .icon(freya_icons::lucide::hash(), c.on_surface_variant)
                                    .on_press(move |_| {
                                        Clipboard::set_text_deferred(room_id_copy.clone());
                                        copied.set(true);
                                    }),
                            ),
                    )
                    .into_element()
            }
        };

        let sheet = picked.read().clone().map(|person| {
            let current = person.role;
            let roles = person.roles.iter().map(|&role| {
                let room_id = room_id.clone();
                let person = person.clone();
                let mut item = ListItem::new(role.label())
                    .supporting(role.description())
                    .on_press(move |_| {
                        picked.set(None);
                        if role == current {
                        } else if role == Role::Owner {
                            confirm.set(Some(Confirm::Owner(person.clone())));
                        } else {
                            page.set_role(room_id.clone(), person.user_id.clone(), role);
                        }
                    });
                if role == current {
                    item = item.trailing(
                        SvgViewer::new(freya_icons::lucide::check())
                            .color(c.primary)
                            .width(Size::px(20.))
                            .height(Size::px(20.)),
                    );
                }
                item.into_element()
            });
            let remove = person.removable.then(|| {
                let person = person.clone();
                ListItem::new(if person.invited {
                    "Cancel invite"
                } else {
                    "Remove from note"
                })
                .icon(freya_icons::lucide::user_minus(), c.error)
                .destructive()
                .on_press(move |_| {
                    picked.set(None);
                    confirm.set(Some(Confirm::Remove(person.clone())));
                })
                .into_element()
            });
            adaptive_sheet(
                c,
                Some(&person.name),
                move || picked.set(None),
                roles.chain(remove),
            )
        });

        let dialog = confirm.read().clone().map(|asked| {
            let room_id = room_id.clone();
            let cancel = move || confirm.set(None);
            match asked {
                Confirm::Owner(person) => confirm_dialog(
                    format!("Make {} an owner?", person.name),
                    "They can then manage who has access. You can't take it back.",
                    "Make owner",
                    cancel,
                    move || {
                        confirm.set(None);
                        page.set_role(room_id.clone(), person.user_id.clone(), Role::Owner);
                    },
                ),
                Confirm::Remove(person) => confirm_dialog(
                    if person.invited {
                        "Cancel the invite?".to_string()
                    } else {
                        format!("Remove {}?", person.name)
                    },
                    if person.invited {
                        "They won't be able to join the note."
                    } else {
                        "They lose access to the note. What they wrote stays."
                    },
                    if person.invited {
                        "Cancel invite"
                    } else {
                        "Remove"
                    },
                    cancel,
                    move || {
                        confirm.set(None);
                        page.remove(room_id.clone(), person.user_id.clone());
                    },
                ),
            }
            .into_element()
        });

        rect()
            .vertical()
            .expanded()
            .content(Content::Flex)
            .background(c.surface)
            .child(app_bar)
            .child(
                rect()
                    .width(Size::fill())
                    .height(Size::flex(1.))
                    .child(body),
            )
            .child(slot(sheet))
            .child(slot(dialog))
    }
}

/// The note's title, then how private it is and how many people have it.
fn header(title: &str, info: &NoteInfo, c: AppColors) -> Element {
    let count = info.people.len();
    let people = if count == 1 {
        "Only you".to_string()
    } else {
        format!("{count} people")
    };
    rect()
        .vertical()
        .width(Size::fill())
        .spacing(4.)
        .padding(Gaps::new(16., 16., 8., 16.))
        .child(
            label()
                .width(Size::fill())
                .max_lines(2)
                .text_overflow(TextOverflow::Ellipsis)
                .text(if title.is_empty() { "Untitled" } else { title }.to_string())
                .font_size(22.)
                .font_weight(FontWeight::MEDIUM)
                .color(c.on_surface),
        )
        .child(
            label()
                .text(if info.encrypted {
                    format!("Encrypted note · {people}")
                } else {
                    people
                })
                .font_size(14.)
                .color(c.on_surface_variant),
        )
        .into_element()
}

fn section(text: &str, c: AppColors) -> Element {
    rect()
        .width(Size::fill())
        .padding(Gaps::new(16., 16., 4., 16.))
        .child(section_label(text, c))
        .into_element()
}

fn note(text: &str, c: AppColors) -> Element {
    rect()
        .width(Size::fill())
        .padding(Gaps::new(4., 16., 4., 16.))
        .child(
            label()
                .width(Size::fill())
                .text(text.to_string())
                .font_size(13.)
                .color(c.on_surface_muted),
        )
        .into_element()
}

fn icon(svg: bytes::Bytes, c: AppColors) -> Element {
    SvgViewer::new(svg)
        .color(c.on_surface_variant)
        .width(Size::px(20.))
        .height(Size::px(20.))
        .into_element()
}
