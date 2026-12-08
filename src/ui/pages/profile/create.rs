//! Creating my profile, the first step into the feed: what a profile is,
//! a live preview (cover, picture, name), and who can follow: public, or
//! private with approved followers and end-to-end encryption.

use freya::prelude::*;
use freya_router::prelude::RouterContext;

use super::form::{CoverView, field, heading, preview_card};
use crate::Route;
use crate::ui::components::{TextBox, TextKind, TopAppBar, primary_button};
use crate::utils::avatars::AvatarSource;
use crate::utils::const_values::AppColors;
use crate::utils::social::profile::{self, NewProfile, Privacy};
use crate::utils::{on_tokio, use_app_colors};

#[derive(PartialEq)]
pub struct CreateProfilePage;

impl Component for CreateProfilePage {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let name = use_state(String::new);
        let bio = use_state(String::new);
        let mut private = use_state(|| false);
        let cover = use_state(|| CoverView::None);
        let mut working = use_state(|| false);
        let mut error = use_state(|| None::<String>);
        // My display name, as a starting point.
        use_hook(move || {
            let loaded = on_tokio(async {
                let client = crate::utils::matrix::CLIENT.get()?;
                Some(crate::utils::matrix::own_display_name(client).await)
            });
            spawn(async move {
                if let Some(Some(display_name)) = loaded.await {
                    let mut name = name;
                    if name.peek().is_empty() {
                        name.set(display_name);
                    }
                }
            });
        });

        let create = move || {
            if *working.peek() || name.peek().trim().is_empty() {
                if name.peek().trim().is_empty() {
                    error.set(Some("Give your profile a name".to_string()));
                }
                return;
            }
            working.set(true);
            error.set(None);
            let new = NewProfile {
                name: name.peek().clone(),
                bio: bio.peek().clone(),
                avatar: None,
                public: !*private.peek(),
                banner: None,
            };
            let picked = match cover.peek().clone() {
                CoverView::Picked(c) => Some((c.mime, c.bytes.to_vec())),
                _ => None,
            };
            let created = on_tokio(profile::create_profile(new, picked));
            spawn(async move {
                match created.await {
                    Some(Ok((room_id, _linked))) => {
                        // Replaced: back from the new profile returns to the feed.
                        RouterContext::get().replace(Route::ProfilePage {
                            room_id: room_id.to_string(),
                        });
                    }
                    Some(Err(message)) => {
                        working.set(false);
                        error.set(Some(message));
                    }
                    None => working.set(false),
                }
            });
        };

        let is_private = *private.read();

        let body = rect()
            .vertical()
            .width(Size::fill())
            .padding(Gaps::new(8., 16., 24., 16.))
            .spacing(20.)
            // What a profile is.
            .child(
                rect()
                    .vertical()
                    .width(Size::fill())
                    .spacing(8.)
                    .child(
                        label()
                            .text("Share what you're up to")
                            .font_size(24.)
                            .font_weight(FontWeight::SEMI_BOLD)
                            .color(c.on_surface),
                    )
                    .child(
                        label()
                            .width(Size::fill())
                            .text("Your profile is where you post. The people who follow you see your posts in their Feed, and can like and comment on them.")
                            .font_size(15.)
                            .color(c.on_surface_variant),
                    ),
            )
            // How it will look.
            .child(preview_card(
                cover,
                AvatarSource::Me,
                &name.read(),
                Some(if is_private {
                    Privacy::PrivateEncrypted
                } else {
                    Privacy::Public
                }),
                c,
            ))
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
            // Who can follow.
            .child(
                rect()
                    .vertical()
                    .width(Size::fill())
                    .spacing(10.)
                    .child(heading("Who can follow you", c))
                    .child(privacy_option(
                        !is_private,
                        freya_icons::lucide::globe(),
                        "Public",
                        "Anyone can find your profile and follow you.",
                        "Posts aren't encrypted: anyone who follows can read them.",
                        move || private.set(false),
                        c,
                    ))
                    .child(privacy_option(
                        is_private,
                        freya_icons::lucide::lock(),
                        "Private",
                        "People ask to follow you, and you choose who gets in.",
                        "Posts are end-to-end encrypted: only your followers can read them.",
                        move || private.set(true),
                        c,
                    )),
            )
            .maybe_child(error.read().clone().map(|e| {
                label().text(e).font_size(14.).color(c.error)
            }))
            .child(primary_button(
                if *working.read() {
                    "Creating your profile…"
                } else {
                    "Create profile"
                },
                *working.read(),
                create,
                c,
            ));

        rect()
            .vertical()
            .expanded()
            .content(Content::Flex)
            .background(c.surface)
            .child(TopAppBar::new("New profile"))
            .child(
                ScrollView::new()
                    .width(Size::fill())
                    .height(Size::flex(1.))
                    .child(body),
            )
    }
}

/// One of the two choices: icon, title, what it means; selected one outlined.
fn privacy_option(
    selected: bool,
    icon: bytes::Bytes,
    title: &'static str,
    line: &'static str,
    detail: &'static str,
    mut on_select: impl FnMut() + 'static,
    c: AppColors,
) -> Element {
    rect()
        .horizontal()
        .width(Size::fill())
        .content(Content::Flex)
        .spacing(14.)
        .padding(Gaps::new(14., 14., 14., 14.))
        .corner_radius(16.)
        .background(if selected {
            c.primary_container
        } else {
            c.surface_container
        })
        .border(
            Border::new()
                .fill(if selected {
                    c.primary
                } else {
                    c.surface_container
                })
                .width(2.),
        )
        .on_press(move |_| on_select())
        .child(
            rect()
                .width(Size::px(40.))
                .height(Size::px(40.))
                .corner_radius(20.)
                .center()
                .background(if selected {
                    c.primary
                } else {
                    c.surface_container_high
                })
                .child(
                    SvgViewer::new(icon)
                        .width(Size::px(20.))
                        .height(Size::px(20.))
                        .color(if selected {
                            c.on_primary
                        } else {
                            c.on_surface_variant
                        }),
                ),
        )
        .child(
            rect()
                .vertical()
                .width(Size::flex(1.))
                .spacing(4.)
                .child(
                    label()
                        .text(title)
                        .font_size(16.)
                        .font_weight(FontWeight::SEMI_BOLD)
                        .color(if selected {
                            c.on_primary_container
                        } else {
                            c.on_surface
                        }),
                )
                .child(
                    label()
                        .width(Size::fill())
                        .text(line)
                        .font_size(14.)
                        .color(if selected {
                            c.on_primary_container
                        } else {
                            c.on_surface
                        }),
                )
                .child(
                    label()
                        .width(Size::fill())
                        .text(detail)
                        .font_size(13.)
                        .color(c.on_surface_variant),
                ),
        )
        .into_element()
}
