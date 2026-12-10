//! Editing my profile: its cover, name and bio, previewed as they will look.
//! Who can follow stays as chosen (an encrypted profile can't be decrypted).

use freya::prelude::*;

use super::form::{CoverView, field, heading, preview_card};
use crate::ui::components::{TextBox, TextKind, TopAppBar, primary_button};
use crate::utils::avatars::AvatarSource;
use crate::utils::social::profile::{self, CoverEdit, Privacy};
use crate::utils::{on_tokio, use_app_colors};

#[derive(PartialEq)]
pub struct EditProfilePage {
    pub room_id: String,
}

impl Component for EditProfilePage {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let room = crate::utils::matrix::get_room(&self.room_id);
        let name = use_state(|| room.as_ref().and_then(|r| r.name()).unwrap_or_default());
        let bio = use_state(|| room.as_ref().and_then(|r| r.topic()).unwrap_or_default());
        // The current cover, once loaded; then what the user picks.
        let mut cover = use_state(|| CoverView::None);
        let mut original = use_state(|| None::<CoverView>);
        let mut working = use_state(|| false);
        let mut error = use_state(|| None::<String>);
        {
            let room_id = self.room_id.clone();
            use_hook(move || {
                let loaded = on_tokio(async move {
                    let room = crate::utils::matrix::get_room(&room_id)?;
                    profile::banner_of(&room).await
                });
                spawn(async move {
                    let current = match loaded.await.flatten() {
                        Some(url) => CoverView::Current(url),
                        None => CoverView::None,
                    };
                    // Not if a picture was picked while it loaded.
                    if *cover.peek() == CoverView::None {
                        cover.set(current.clone());
                    }
                    original.set(Some(current));
                });
            });
        }

        let room_id = self.room_id.clone();
        let save = move || {
            if *working.peek() {
                return;
            }
            let edit = match (cover.peek().clone(), original.peek().clone()) {
                (CoverView::Picked(c), _) => CoverEdit::Set(c.mime, c.bytes.to_vec()),
                (CoverView::None, Some(CoverView::Current(_))) => CoverEdit::Remove,
                _ => CoverEdit::Keep,
            };
            working.set(true);
            error.set(None);
            let (room_id, name, bio) = (room_id.clone(), name.peek().clone(), bio.peek().clone());
            let saved =
                on_tokio(async move { profile::update_profile(&room_id, &name, &bio, edit).await });
            spawn(async move {
                match saved.await {
                    Some(Ok(())) => crate::app::navigation::go_back_or_home(),
                    Some(Err(message)) => {
                        working.set(false);
                        error.set(Some(message));
                    }
                    None => working.set(false),
                }
            });
        };

        let privacy = room.as_ref().map(Privacy::of);
        let preview = preview_card(
            cover,
            AvatarSource::Room(self.room_id.clone()),
            &name.read(),
            privacy,
            c,
        );

        let privacy_note = privacy.map(|p| {
            let text = match p {
                Privacy::Public => {
                    "Anyone can find and follow this profile. Its posts aren't encrypted."
                }
                Privacy::Private => "People ask to follow, and you approve them.",
                Privacy::PrivateEncrypted => {
                    "People ask to follow, and you approve them. Posts are end-to-end encrypted, and stay so."
                }
            };
            rect()
                .vertical()
                .width(Size::fill())
                .spacing(6.)
                .child(heading("Who can follow you", c))
                .child(
                    label()
                        .width(Size::fill())
                        .text(text)
                        .font_size(14.)
                        .color(c.on_surface_variant),
                )
        });

        let body = rect()
            .vertical()
            .width(Size::fill())
            .padding(Gaps::new(8., 16., 24., 16.))
            .spacing(20.)
            .child(preview)
            .child(field(
                "Name",
                TextBox {
                    value: name,
                    placeholder: "How people know you",
                    kind: TextKind::Plain,
                    auto_focus: false,
                    icon: None,
                    on_submit: None,
                },
                c,
            ))
            .child(field(
                "Bio",
                TextBox {
                    value: bio,
                    placeholder: "A line about you (optional)",
                    kind: TextKind::Plain,
                    auto_focus: false,
                    icon: None,
                    on_submit: None,
                },
                c,
            ))
            .maybe_child(privacy_note)
            .maybe_child(
                error
                    .read()
                    .clone()
                    .map(|e| label().text(e).font_size(14.).color(c.error)),
            )
            .child(primary_button(
                if *working.read() { "Saving…" } else { "Save" },
                *working.read(),
                save,
                c,
            ));

        rect()
            .vertical()
            .expanded()
            .content(Content::Flex)
            .background(c.surface)
            .child(TopAppBar::new("Edit profile"))
            .child(
                ScrollView::new()
                    .width(Size::fill())
                    .height(Size::flex(1.))
                    .child(body),
            )
    }
}
