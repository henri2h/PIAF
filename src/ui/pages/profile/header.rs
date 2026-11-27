use freya::prelude::*;

use super::form::{COVER_H, current_cover};
use super::privacy_badge::privacy_badge;
use super::view::Info;
use crate::Route;
use crate::app::navigation::push;
use crate::ui::components::{Avatar, dialog_button};
use crate::utils::avatars::AvatarSource;
use crate::utils::const_values::AppColors;
use crate::utils::id_color;
use crate::utils::social::SocialKind;
use crate::utils::social::profile::Privacy;

/// Avatar, name, owner or "Group", bio, followers, and the main button.
pub(super) fn header(
    room_id: &str,
    name: &str,
    kind: SocialKind,
    info: &Info,
    mut confirm_unfollow: State<bool>,
    c: AppColors,
) -> Element {
    let room = crate::utils::matrix::get_room(room_id);
    let bio = room.as_ref().and_then(|r| r.topic());
    let privacy = room.as_ref().map(Privacy::of);
    // A profile looks like its owner (their colour, as on their posts).
    let color = id_color(info.owner.as_ref().map(|o| o.as_str()).unwrap_or(room_id));
    let cover = info.banner.clone().map(|url| {
        rect()
            .width(Size::fill())
            .height(Size::px(COVER_H))
            .background(c.surface_container)
            .child(current_cover(url))
    });
    let members = room.as_ref().map_or(0, |r| r.joined_members_count());
    let who = match kind {
        SocialKind::Profile => info
            .owner
            .as_ref()
            .map(|o| o.to_string())
            .unwrap_or_default(),
        SocialKind::Group => "Group".to_string(),
    };
    let count = kind.count_label(members);
    let button = if info.mine {
        let (edit_id, settings_id) = (room_id.to_string(), room_id.to_string());
        rect()
            .horizontal()
            .spacing(8.)
            .child(dialog_button(
                "Edit profile",
                Some(c.primary),
                c.on_primary,
                EventHandler::new(move |_| {
                    push(Route::EditProfilePage {
                        room_id: edit_id.clone(),
                    })
                }),
            ))
            .child(dialog_button(
                "Settings",
                None,
                c.primary,
                EventHandler::new(move |_| {
                    push(Route::RoomSettings {
                        room_id: settings_id.clone(),
                    })
                }),
            ))
            .into_element()
    } else {
        dialog_button(
            match kind {
                SocialKind::Profile => "Following",
                SocialKind::Group => "Joined",
            },
            Some(c.primary_container),
            c.on_primary_container,
            EventHandler::new(move |_| confirm_unfollow.set(true)),
        )
    };
    let details = rect()
        .vertical()
        .width(Size::fill())
        .padding(Gaps::new(16., 16., 12., 16.))
        .spacing(10.)
        .child(
            rect()
                .horizontal()
                .width(Size::fill())
                .content(Content::Flex)
                .cross_align(Alignment::Center)
                .spacing(14.)
                .child(Avatar {
                    size: 72.,
                    source: Some(AvatarSource::Room(room_id.to_string())),
                    name: name.to_string(),
                    color,
                })
                .child(
                    rect()
                        .vertical()
                        .width(Size::flex(1.))
                        .spacing(2.)
                        .child(
                            label()
                                .width(Size::fill())
                                .text(name.to_string())
                                .font_size(20.)
                                .font_weight(FontWeight::SEMI_BOLD)
                                .color(c.on_surface),
                        )
                        .child(
                            label()
                                .width(Size::fill())
                                .text(who)
                                .max_lines(1)
                                .text_overflow(TextOverflow::Ellipsis)
                                .font_size(13.)
                                .color(c.on_surface_muted),
                        )
                        .child(
                            label()
                                .text(count)
                                .font_size(13.)
                                .color(c.on_surface_variant),
                        ),
                ),
        )
        .maybe_child(privacy.map(|p| privacy_badge(p, c)))
        .maybe_child(bio.map(|bio| {
            label()
                .width(Size::fill())
                .text(bio)
                .font_size(14.)
                .color(c.on_surface)
        }))
        .child(button);
    rect()
        .vertical()
        .width(Size::fill())
        .maybe_child(cover)
        .child(details)
        .into_element()
}
