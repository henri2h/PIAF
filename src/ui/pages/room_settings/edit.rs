//! Editing a room's name, topic and picture (Room info's pencil), for members
//! allowed to change them. Only what changed is sent.

use freya::prelude::*;

use crate::ui::components::{
    Avatar, TextBox, TextKind, TopAppBar, dialog_button, primary_button, section_label,
};
use crate::utils::avatars::AvatarSource;
use crate::utils::const_values::AppColors;
use crate::utils::media::{self, AttachSource};
use crate::utils::room_admin::{self, Admin};
use crate::utils::{id_color, on_tokio, use_app_colors};

/// The picture as edited.
#[derive(Clone, PartialEq)]
enum Picture {
    /// The room's own (or none): unchanged.
    Current,
    Picked {
        key: String,
        mime: mime::Mime,
        bytes: bytes::Bytes,
    },
    Removed,
}

#[derive(PartialEq)]
pub struct RoomEditPage {
    pub room_id: String,
}

impl Component for RoomEditPage {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let mut admin = use_state(|| None::<Admin>);
        let mut name = use_state(String::new);
        let mut topic = use_state(String::new);
        let picture = use_state(|| Picture::Current);
        let mut working = use_state(|| false);
        let mut error = use_state(|| None::<String>);
        {
            let room_id = self.room_id.clone();
            use_hook(move || {
                let loaded = on_tokio(room_admin::load(room_id));
                spawn(async move {
                    if let Some(Ok(loaded)) = loaded.await {
                        name.set(loaded.name.clone());
                        topic.set(loaded.topic.clone());
                        admin.set(Some(loaded));
                    }
                });
            });
        }

        let Some(current) = admin.read().clone() else {
            return rect()
                .vertical()
                .expanded()
                .background(c.surface)
                .child(TopAppBar::new("Edit room"))
                .into_element();
        };

        let room_id = self.room_id.clone();
        let original = current.clone();
        let save = move || {
            if *working.peek() {
                return;
            }
            let new_name = name.peek().trim().to_string();
            let new_topic = topic.peek().trim().to_string();
            let name_change =
                (original.can_name && new_name != original.name.trim()).then_some(new_name);
            let topic_change =
                (original.can_topic && new_topic != original.topic.trim()).then_some(new_topic);
            let picture_change = match picture.peek().clone() {
                Picture::Current => None,
                Picture::Picked { mime, bytes, .. } => Some(Some((mime, bytes.to_vec()))),
                Picture::Removed => Some(None),
            };
            if name_change.is_none() && topic_change.is_none() && picture_change.is_none() {
                crate::app::navigation::go_back_or_home();
                return;
            }
            working.set(true);
            error.set(None);
            let saved = on_tokio(room_admin::save_profile(
                room_id.clone(),
                name_change,
                topic_change,
                picture_change,
            ));
            spawn(async move {
                match saved.await {
                    Some(Ok(())) => crate::app::navigation::go_back_or_home(),
                    Some(Err(e)) => {
                        working.set(false);
                        error.set(Some(format!("Couldn't save: {e}")));
                    }
                    None => working.set(false),
                }
            });
        };

        let shown_name = name.read().clone();
        let body = rect()
            .vertical()
            .width(Size::fill())
            .padding(Gaps::new(16., 16., 24., 16.))
            .spacing(20.)
            .child(picture_editor(
                &self.room_id,
                &current,
                &shown_name,
                picture,
                c,
            ))
            .maybe_child(current.can_name.then(|| {
                field(
                    "Name",
                    TextBox {
                        value: name,
                        placeholder: "Room name",
                        kind: TextKind::Plain,
                        auto_focus: false,
                        icon: None,
                        on_submit: None,
                    },
                    c,
                )
            }))
            .maybe_child(current.can_topic.then(|| {
                field(
                    "Topic",
                    TextBox {
                        value: topic,
                        placeholder: "What the room is about (optional)",
                        kind: TextKind::Plain,
                        auto_focus: false,
                        icon: None,
                        on_submit: None,
                    },
                    c,
                )
            }))
            .maybe_child(error.read().clone().map(|e| {
                label()
                    .width(Size::fill())
                    .text(e)
                    .font_size(14.)
                    .color(c.error)
            }))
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
            .child(TopAppBar::new("Edit room"))
            .child(
                ScrollView::new()
                    .width(Size::fill())
                    .height(Size::flex(1.))
                    .child(body),
            )
            .into_element()
    }
}

fn field(title: &str, input: TextBox, c: AppColors) -> Element {
    rect()
        .vertical()
        .width(Size::fill())
        .spacing(6.)
        .child(section_label(title, c))
        .child(input)
        .into_element()
}

/// The picture as it will be, with Change / Remove under it.
fn picture_editor(
    room_id: &str,
    admin: &Admin,
    name: &str,
    mut picture: State<Picture>,
    c: AppColors,
) -> Element {
    let edited = picture.read().clone();
    let source = match &edited {
        Picture::Picked { bytes, .. } => Some(AvatarSource::Bytes(bytes.clone())),
        Picture::Removed => None,
        Picture::Current => Some(AvatarSource::Room(room_id.to_string())),
    };
    let has_picture = match &edited {
        Picture::Picked { .. } => true,
        Picture::Removed => false,
        Picture::Current => admin.avatar_url.is_some(),
    };
    let avatar = Avatar {
        size: 96.,
        source,
        name: name.to_string(),
        color: id_color(room_id),
    };
    let key = match &edited {
        Picture::Picked { key, .. } => key.clone(),
        _ => "current".to_string(),
    };
    let buttons = admin.can_avatar.then(|| {
        rect()
            .horizontal()
            .spacing(8.)
            .child(dialog_button(
                if has_picture {
                    "Change picture"
                } else {
                    "Add a picture"
                },
                Some(c.primary_container),
                c.on_primary_container,
                EventHandler::new(move |_| {
                    let picked = on_tokio(media::pick_attachment(AttachSource::Gallery));
                    spawn(async move {
                        if let Some(Some(file)) = picked.await
                            && file.mime.type_() == mime::IMAGE
                        {
                            picture.set(Picture::Picked {
                                key: crate::utils::unique_key("room-picture"),
                                mime: file.mime,
                                bytes: file.bytes.into(),
                            });
                        }
                    });
                }),
            ))
            .maybe_child(has_picture.then(|| {
                dialog_button(
                    "Remove",
                    None,
                    c.error,
                    EventHandler::new(move |_| picture.set(Picture::Removed)),
                )
            }))
    });
    rect()
        .vertical()
        .width(Size::fill())
        .cross_align(Alignment::Center)
        .spacing(12.)
        .child(rect().key(&key).child(avatar))
        .maybe_child(buttons)
        .into_element()
}
