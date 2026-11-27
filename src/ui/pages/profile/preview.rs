//! A profile or group I don't follow yet: who it is, its followers, and
//! Follow (or "Ask to follow" when its owner approves followers).

use freya::prelude::*;

use super::privacy_badge::privacy_badge;
use crate::ui::components::{Avatar, TopAppBar, dialog_button, empty_state, loading_state};
use crate::utils::avatars::AvatarSource;
use crate::utils::social::SocialKind;
use crate::utils::social::follow::{self, Found};
use crate::utils::social::profile::Privacy;
use crate::utils::{id_color, on_tokio, use_app_colors};

#[derive(PartialEq)]
pub(super) struct ProfilePreview {
    pub room_id: String,
    /// Set once followed: the page shows the profile itself.
    pub followed: State<bool>,
}

#[derive(Clone, PartialEq)]
enum Step {
    Loading,
    Missing,
    Ready(Found),
}

impl Component for ProfilePreview {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let mut step = use_state(|| Step::Loading);
        let mut working = use_state(|| false);
        let mut requested = use_state(|| false);
        let mut error = use_state(|| None::<String>);
        let room_id = self.room_id.clone();
        use_hook(move || {
            let loaded = on_tokio(async move { follow::preview(&room_id).await });
            spawn(async move {
                step.set(match loaded.await.flatten() {
                    Some(found) => {
                        requested.set(found.requested);
                        Step::Ready(found)
                    }
                    None => Step::Missing,
                });
            });
        });

        let body = match step.read().clone() {
            Step::Loading => loading_state(None, c).into_element(),
            Step::Missing => empty_state(
                freya_icons::lucide::user_x(),
                "This profile isn't available",
                Some("It may be private, or no longer exist"),
                c,
            )
            .into_element(),
            Step::Ready(found) => {
                let mut followed = self.followed;
                let (room_id, knock) = (found.room_id.clone(), found.knock);
                let follow = move |_| {
                    if *working.peek() || (knock && *requested.peek()) {
                        return;
                    }
                    working.set(true);
                    error.set(None);
                    let room_id = room_id.clone();
                    let done = on_tokio(async move {
                        let id = matrix_sdk::ruma::OwnedRoomId::try_from(room_id.as_str())
                            .map_err(|_| "Invalid profile".to_string())?;
                        follow::follow(id, follow::via_for(&room_id), knock).await
                    });
                    spawn(async move {
                        let done = done.await;
                        working.set(false);
                        match done {
                            Some(Ok(())) if knock => requested.set(true),
                            Some(Ok(())) => followed.set(true),
                            Some(Err(message)) => error.set(Some(message)),
                            None => {}
                        }
                    });
                };
                let label_text = match (knock, *requested.read(), *working.read()) {
                    (_, _, true) => "…",
                    (true, true, _) => "Requested",
                    (true, false, _) => "Ask to follow",
                    (false, _, _) => match found.kind {
                        SocialKind::Profile => "Follow",
                        SocialKind::Group => "Join",
                    },
                };
                let count = found.kind.count_label(found.members);
                rect()
                    .vertical()
                    .width(Size::fill())
                    .padding(Gaps::new(24., 16., 16., 16.))
                    .spacing(10.)
                    .cross_align(Alignment::Center)
                    .child(Avatar {
                        size: 88.,
                        source: found
                            .avatar
                            .as_ref()
                            .map(|u| AvatarSource::Mxc(u.to_string())),
                        name: found.name.clone(),
                        color: id_color(&found.room_id),
                    })
                    .child(
                        label()
                            .text(found.name.clone())
                            .font_size(22.)
                            .font_weight(FontWeight::SEMI_BOLD)
                            .color(c.on_surface),
                    )
                    .child(
                        label()
                            .text(count)
                            .font_size(14.)
                            .color(c.on_surface_variant),
                    )
                    .maybe_child(found.topic.clone().map(|topic| {
                        label()
                            .width(Size::fill())
                            .text_align(TextAlign::Center)
                            .text(topic)
                            .font_size(14.)
                            .color(c.on_surface)
                    }))
                    .child(privacy_badge(
                        if found.knock {
                            Privacy::Private
                        } else {
                            Privacy::Public
                        },
                        c,
                    ))
                    .maybe_child(found.knock.then(|| {
                        label()
                            .width(Size::fill())
                            .text_align(TextAlign::Center)
                            .text(if *requested.read() {
                                "You asked to follow: its owner will approve or decline your request"
                            } else {
                                "Its owner approves who follows: ask, and you'll see its posts once accepted"
                            })
                            .font_size(13.)
                            .color(c.on_surface_muted)
                    }))
                    .child(dialog_button(
                        label_text,
                        Some(c.primary),
                        c.on_primary,
                        EventHandler::new(follow),
                    ))
                    .maybe_child(
                        error
                            .read()
                            .clone()
                            .map(|e| label().text(e).font_size(13.).color(c.error)),
                    )
                    .into_element()
            }
        };

        rect()
            .vertical()
            .expanded()
            .content(Content::Flex)
            .background(c.surface)
            .child(TopAppBar::new(""))
            .child(body)
            .into_element()
    }
}
